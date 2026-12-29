import com.sun.source.tree.AnnotationTree;
import com.sun.source.tree.ArrayAccessTree;
import com.sun.source.tree.AssertTree;
import com.sun.source.tree.AssignmentTree;
import com.sun.source.tree.BinaryTree;
import com.sun.source.tree.BlockTree;
import com.sun.source.tree.CatchTree;
import com.sun.source.tree.ClassTree;
import com.sun.source.tree.CompoundAssignmentTree;
import com.sun.source.tree.EnhancedForLoopTree;
import com.sun.source.tree.ExpressionTree;
import com.sun.source.tree.IdentifierTree;
import com.sun.source.tree.ImportTree;
import com.sun.source.tree.LambdaExpressionTree;
import com.sun.source.tree.MemberReferenceTree;
import com.sun.source.tree.MemberSelectTree;
import com.sun.source.tree.MethodInvocationTree;
import com.sun.source.tree.MethodTree;
import com.sun.source.tree.NewArrayTree;
import com.sun.source.tree.NewClassTree;
import com.sun.source.tree.ParenthesizedTree;
import com.sun.source.tree.ThrowTree;
import com.sun.source.tree.Tree;
import com.sun.source.tree.TryTree;
import com.sun.source.tree.TypeCastTree;
import com.sun.source.tree.UnionTypeTree;
import com.sun.source.tree.VariableTree;
import com.sun.source.util.TreePath;
import com.sun.source.util.TreePathScanner;
import java.util.ArrayDeque;
import java.util.ArrayList;
import java.util.Deque;
import java.util.HashMap;
import java.util.HashSet;
import java.util.IdentityHashMap;
import java.util.LinkedHashSet;
import java.util.List;
import java.util.Map;
import java.util.Set;
import java.util.function.Consumer;
import javax.lang.model.element.Element;
import javax.lang.model.element.ElementKind;
import javax.lang.model.element.ExecutableElement;
import javax.lang.model.element.Modifier;
import javax.lang.model.element.TypeElement;
import javax.lang.model.element.VariableElement;
import javax.lang.model.type.ArrayType;
import javax.lang.model.type.DeclaredType;
import javax.lang.model.type.ExecutableType;
import javax.lang.model.type.TypeKind;
import javax.lang.model.type.TypeMirror;
import javax.lang.model.type.TypeVariable;
import javax.lang.model.type.WildcardType;
import javax.lang.model.util.ElementFilter;

/** Fills the {@link CallGraph}: what each piece of code calls and where it can fail. */
final class Calls extends TreePathScanner<Void, Void> {
    private static final String LANG = "java.lang.";
    /** What gives another look at a collection: a change of the one is a change of the other. */
    private static final Set<String> VIEWS = Set.of("keySet", "values", "entrySet", "stream", "iterator", "descendingIterator", "subList",
            "reversed", "headSet", "tailSet", "subSet", "descendingSet", "headMap", "tailMap", "subMap", "descendingMap", "descendingKeySet",
            "navigableKeySet");

    private final Project project;
    private final Shapes shapes;
    private final Flow flow;
    private final Statics statics;
    private final Callbacks callbacks;
    private final CallGraph graph;

    private final List<CallGraph.Unit> units = new ArrayList<>();
    private final Map<ExecutableElement, CallGraph.Unit> bodies = new HashMap<>();
    private final Map<TypeElement, CallGraph.Unit> starts = new HashMap<>();
    private final Map<TypeElement, CallGraph.Unit> instances = new HashMap<>();
    private final Map<ExecutableElement, CallGraph.Unit> choices = new HashMap<>();
    private final Map<Tree, CallGraph.Unit> functions = new IdentityHashMap<>();
    /** The interfaces of the program that they are objects of. */
    private final Set<Project.TypeInfo> lambdas = new HashSet<>();
    /** By a type of the program and a method of the JDK: what the objects of the type have for it. */
    private final Map<TypeElement, Map<ExecutableElement, CallGraph.Unit>> versions = new HashMap<>();
    /** Runs the functions that streams hold. */
    private final CallGraph.Unit streams = unit(null);
    private final CallGraph.Unit collectors = unit(null);

    private Source.Unit file;
    private CallGraph.Unit current;
    private CallGraph.Handler handler;
    private Project.TypeInfo type;
    /** The name that gets a value where the scan is: it is not read. */
    private ExpressionTree target;
    /** The collections that a loop or a call around goes over, and those the method has an iterator of. */
    private final Deque<String> walked = new ArrayDeque<>();
    private Set<String> iterated = new HashSet<>();
    /** What {@link #whole} found, so that a chain of n calls is not walked n times. */
    private final Map<ExpressionTree, String> wholes = new HashMap<>();

    Calls(Project project, Shapes shapes, Flow flow, Statics statics, Callbacks callbacks) {
        this.project = project;
        this.shapes = shapes;
        this.flow = flow;
        this.statics = statics;
        this.callbacks = callbacks;
        this.graph = new CallGraph(project::isSubtype, named("Throwable"), named("ExceptionInInitializerError"), shapes.graph);
    }

    /** Reads the code; what a call can end in is known after {@link #solve}. */
    void run() {
        project.declared.forEach(this::added);
        for (Source.Unit each : project.source.units) {
            file = each;
            scan(each.tree(), null);
        }
    }

    /** The static fields that code can read before their class has set them. */
    Set<VariableElement> readEarly() {
        Set<VariableElement> early = new HashSet<>();
        for (Project.TypeInfo each : project.declared) {
            Map<VariableElement, Long> setAt = statics.setAt(each);
            if (!setAt.isEmpty()) {
                early.addAll(graph.readBefore(startOf(each), setAt));
            }
        }
        return early;
    }

    void solve() {
        graph.solve(units);
    }

    /** What a call of exactly this method does. */
    CallGraph.Unit of(Project.MethodInfo method) {
        return body(method.element);
    }

    /** What a call can do that runs this method or one that overrides it. */
    CallGraph.Unit anyOf(Project.MethodInfo method) {
        return method.isOpen() ? choice(method.element) : body(method.element);
    }

    /** The static initialisation of a class. */
    CallGraph.Unit startOf(Project.TypeInfo of) {
        return starts.computeIfAbsent(of.element, t -> {
            CallGraph.Unit unit = unit(null);
            unit.isStart = true;
            return unit;
        });
    }

    private CallGraph.Unit unit(CallGraph.Unit around) {
        CallGraph.Unit unit = new CallGraph.Unit(around);
        units.add(unit);
        return unit;
    }

    private CallGraph.Unit body(ExecutableElement method) {
        return bodies.computeIfAbsent(method, m -> unit(null));
    }

    private CallGraph.Unit instance(TypeElement of) {
        return instances.computeIfAbsent(of, t -> unit(null));
    }

    private TypeElement named(String simpleName) {
        return project.named(LANG + simpleName);
    }

    private String line(Tree at) {
        return " (line " + file.line(at) + ")";
    }

    private void fails(Tree at, String exception, String why) {
        TypeElement known = project.named(exception.indexOf('.') < 0 ? LANG + exception : exception);
        current.makes(handler, known, false, why + " raises " + known.getQualifiedName() + line(at));
    }

    // Which code a call runs.

    /** One of the methods that a call of {@code method} can reach. */
    private CallGraph.Unit choice(ExecutableElement method) {
        CallGraph.Unit known = choices.get(method);
        if (known == null) {
            known = unit(null);
            choices.put(method, known);
            Project.MethodInfo info = project.method(method);
            List<Project.MethodInfo> others = info == null ? project.libraryOverrides.getOrDefault(method, List.of()) : info.overriddenBy;
            if (info != null && info.hasBody()) {
                known.calls(null, body(method), "calls " + info.path());
            }
            for (Project.MethodInfo other : others) {
                known.calls(null, body(other.element), "calls " + other.path());
            }
            for (ExecutableElement given : info == null ? List.<ExecutableElement>of() : info.givenByLibrary) {
                known.calls(null, choice(given), "calls " + pathOf(given));
            }
            if (info == null) {
                for (ExecutableElement run : callbacks.runBy(method)) {
                    known.calls(null, choice(run), "calls " + pathOf(run));
                }
            }
        }
        return known;
    }

    private String pathOf(ExecutableElement method) {
        return Project.owner(method).getQualifiedName() + "." + project.library.signature(method);
    }

    private void calls(Tree at, Project.MethodInfo method, boolean exact) {
        boolean one = exact || !method.isOpen();
        current.calls(handler, one ? body(method.element) : choice(method.element),
                "calls " + method.place() + line(at));
    }

    /** A class is used: its static initialisation runs if it has not. */
    private void uses(Tree at, TypeElement used) {
        Project.TypeInfo info = project.type(used);
        if (info != null && type != null && !project.isSubtype(type.element, used) && !statics.isPlain(info)) {
            current.starts(handler, startOf(info), "initialises " + info.name + line(at));
        }
    }

    /** The method {@code name} that the JDK calls on values of a type. */
    private void callsBack(Tree at, TypeMirror on, ExecutableElement method, int depth) {
        if (on == null || depth > 8) {
            return;
        }
        switch (on.getKind()) {
            case ARRAY -> callsBack(at, ((ArrayType) on).getComponentType(), method, depth + 1);
            case TYPEVAR -> callsBack(at, ((TypeVariable) on).getUpperBound(), method, depth + 1);
            case WILDCARD -> {
                TypeMirror bound = ((WildcardType) on).getExtendsBound();
                callsBack(at, bound != null ? bound : named("Object").asType(), method, depth + 1);
            }
            case INTERSECTION -> current.calls(handler, choice(method), calling(method, at));
            case DECLARED -> {
                TypeElement element = Project.element(on);
                Project.TypeInfo info = project.type(element);
                if (info != null) {
                    current.calls(handler, version(info, method), calling(method, at));
                    return;
                }
                if (project.isOpen(element)) {
                    current.calls(handler, choice(method), calling(method, at));
                }
                ((DeclaredType) on).getTypeArguments().forEach(a -> callsBack(at, a, method, depth + 1));
            }
            default -> { }
        }
    }

    private String calling(ExecutableElement method, Tree at) {
        return "calls " + method.getSimpleName() + line(at);
    }

    /** The versions of a method of the JDK that objects of a project type may have. */
    private CallGraph.Unit version(Project.TypeInfo of, ExecutableElement method) {
        Map<ExecutableElement, CallGraph.Unit> known = versions.computeIfAbsent(of.element, t -> new HashMap<>());
        if (known.containsKey(method)) {
            return known.get(method);
        }
        CallGraph.Unit unit = unit(null);
        known.put(method, unit);
        Set<Project.TypeInfo> related = new LinkedHashSet<>();
        above(of, related);
        below(of, related);
        versions(unit, related, method);
        for (ExecutableElement run : callbacks.runBy(method)) {
            // An iterator is an object of its own, which may be any of the program.
            if (Project.owner(run).getQualifiedName().contentEquals("java.util.Iterator")) {
                unit.calls(null, choice(run), "calls " + pathOf(run));
            } else {
                versions(unit, related, run);
            }
        }
        return unit;
    }

    private void versions(CallGraph.Unit unit, Set<Project.TypeInfo> types, ExecutableElement method) {
        String name = method.getSimpleName().toString();
        for (Project.TypeInfo each : types) {
            for (Project.MethodInfo info : each.allMethods()) {
                if (info.element.getSimpleName().contentEquals(name) && info.overrides.contains(method)) {
                    unit.calls(null, body(info.element), "calls " + info.path());
                }
            }
            // A lambda may stand for it.
            ExecutableElement asked = each.isInterface() ? project.functionalMethod(each.element) : null;
            if (asked == method || asked != null && project.method(asked) != null && project.method(asked).overrides.contains(method)) {
                unit.calls(null, choice(method), "calls " + pathOf(method));
            }
        }
    }

    /** A method that the JDK, a loop or a try statement calls on a value of the type. */
    private void runs(Tree at, TypeMirror on, ExecutableElement method) {
        TypeMirror held = on;
        while (held instanceof TypeVariable variable) {
            held = variable.getUpperBound();
        }
        TypeElement element = Project.element(held);
        Project.TypeInfo info = project.type(element);
        if (info != null && project.isSubtype(element, Project.owner(method))) {
            current.calls(handler, version(info, method), calling(method, at));
        } else if (element == null ? held.getKind() == TypeKind.INTERSECTION : project.isOpen(element)) {
            current.calls(handler, choice(method), calling(method, at));
        }
    }

    /** What the methods do that Java adds to a record: they ask the fields. */
    private void added(Project.TypeInfo of) {
        file = of.unit;
        for (Project.MethodInfo method : of.isRecord() ? of.added : List.<Project.MethodInfo>of()) {
            String name = method.element.getSimpleName().toString();
            if (of.component(method) == null && (name.equals("toString") || name.equals("hashCode") || name.equals("equals"))) {
                in(body(method.element), () -> of.components().forEach(c ->
                        callsBack(of.tree, c.asType(), callbacks.method("java.lang.Object." + name), 0)));
            }
        }
    }

    private static void above(Project.TypeInfo of, Set<Project.TypeInfo> all) {
        if (all.add(of)) {
            of.above.forEach(a -> above(a, all));
        }
    }

    private static void below(Project.TypeInfo of, Set<Project.TypeInfo> all) {
        all.add(of);
        for (Project.TypeInfo each : of.below) {
            if (!all.contains(each)) {
                below(each, all);
            }
        }
    }

    // Trees.

    private TypeMirror typeOf(Tree tree) {
        return project.source.trees.getTypeMirror(new TreePath(getCurrentPath(), tree));
    }

    private Element element(Tree tree) {
        return project.element(file, tree);
    }

    private static ExpressionTree bare(ExpressionTree tree) {
        ExpressionTree at = tree;
        while (at instanceof ParenthesizedTree || at instanceof TypeCastTree) {
            at = at instanceof ParenthesizedTree inner ? inner.getExpression() : ((TypeCastTree) at).getExpression();
        }
        return at;
    }

    @Override
    public Void scan(Tree tree, Void unused) {
        CallGraph.Unit unit = current;
        long around = unit == null ? 0 : unit.at;
        if (unit != null && unit.isStart && tree != null) {
            unit.at = file.start(tree);
        }
        super.scan(tree, null);
        if (unit != null) {
            if (!(tree instanceof LambdaExpressionTree)) {
                meetsNull(tree);
            }
            unit.at = around;
        }
        return null;
    }

    private void meetsNull(Tree tree) {
        Integer node = flow.nullAt.get(tree);
        if (node != null) {
            current.needs(handler, named("NullPointerException"), node, Graph.NONE, line(tree));
        }
    }

    @Override
    public Void visitImport(ImportTree tree, Void unused) {
        return null;
    }

    @Override
    public Void visitAnnotation(AnnotationTree tree, Void unused) {
        return null;
    }

    @Override
    public Void visitAssert(AssertTree tree, Void unused) {
        return null;
    }

    /** Runs {@code code} as another piece of code. */
    private void in(CallGraph.Unit unit, Runnable code) {
        CallGraph.Unit outer = current;
        CallGraph.Handler around = handler;
        current = unit;
        handler = null;
        code.run();
        current = outer;
        handler = around;
    }

    @Override
    public Void visitClass(ClassTree tree, Void unused) {
        Project.TypeInfo info = project.type(element(tree));
        if (info == null) {
            return null;
        }
        Project.TypeInfo outer = type;
        type = info;
        Project.TypeInfo above = project.type(Project.element(info.element.getSuperclass()));
        if (above != null && !statics.isPlain(above)) {
            // Before every step of the class itself.
            startOf(info).at = -1;
            startOf(info).starts(null, startOf(above), "initialises " + above.name + line(tree));
        }
        for (Tree member : tree.getMembers()) {
            if (member instanceof VariableTree field) {
                boolean isStatic = element(field).getModifiers().contains(Modifier.STATIC);
                in(isStatic ? startOf(info) : instance(info.element), () -> scan(field, null));
            } else if (member instanceof BlockTree block) {
                in(block.isStatic() ? startOf(info) : instance(info.element), () -> scan(block, null));
            } else {
                in(null, () -> scan(member, null));
            }
        }
        type = outer;
        return null;
    }

    @Override
    public Void visitMethod(MethodTree tree, Void unused) {
        Project.MethodInfo info = project.method(element(tree));
        if (info != null && info.isOpen()) {
            choice(info.element);
        }
        if (info == null || tree.getBody() == null) {
            return null;
        }
        in(body(info.element), () -> {
            if (info.isConstructor()) {
                MethodInvocationTree first = Construction.constructorCall(tree.getBody());
                if (first == null && project.type(Project.element(type.element.getSuperclass())) != null) {
                    project.type(Project.element(type.element.getSuperclass())).methods.stream()
                            .filter(m -> m.isConstructor() && m.element.getParameters().isEmpty()).forEach(m -> calls(tree, m, true));
                }
                if (first == null || Construction.constructor(first).equals("super")) {
                    current.calls(null, instance(type.element), "sets the fields of " + type.name + line(tree));
                }
            }
            Set<String> outer = iterated;
            iterated = new HashSet<>();
            scan(tree.getBody(), null);
            iterated = outer;
        });
        return null;
    }

    // Exceptions.

    @Override
    public Void visitThrow(ThrowTree tree, Void unused) {
        scan(tree.getExpression(), null);
        TypeMirror thrown = typeOf(tree.getExpression());
        while (thrown.getKind() == TypeKind.TYPEVAR) {
            thrown = ((TypeVariable) thrown).getUpperBound();
        }
        TypeElement named = Project.element(thrown);
        if (named != null) {
            current.makes(handler, named, true, "throw " + nameOf(named) + line(tree));
        }
        return null;
    }

    private String nameOf(TypeElement exception) {
        Project.TypeInfo info = project.type(exception);
        return info != null ? info.name : exception.getQualifiedName().toString();
    }

    @Override
    public Void visitTry(TryTree tree, Void unused) {
        CallGraph.Handler outer = handler;
        boolean ends = tree.getFinallyBlock() != null;
        CallGraph.Handler last = ends ? new CallGraph.Handler(outer, List.of(), true) : outer;
        List<TypeElement> caught = new ArrayList<>();
        for (CatchTree clause : tree.getCatches()) {
            Tree named = clause.getParameter().getType();
            List<? extends Tree> all = named instanceof UnionTypeTree union ? union.getTypeAlternatives() : List.of(named);
            all.forEach(t -> caught.add(Project.element(typeOf(t))));
        }
        CallGraph.Handler catches = caught.isEmpty() ? last : new CallGraph.Handler(last, caught, false);
        handler = catches;
        scan(tree.getResources(), null);
        for (Tree resource : tree.getResources()) {
            closes(resource);
        }
        handler = tree.getResources().isEmpty() ? catches : new CallGraph.Handler(catches, List.of(), true);
        scan(tree.getBlock(), null);
        handler = last;
        scan(tree.getCatches(), null);
        handler = outer;
        scan(tree.getFinallyBlock(), null);
        return null;
    }

    private void closes(Tree resource) {
        TypeElement held = Project.element(resource instanceof VariableTree variable ? element(variable).asType() : typeOf(resource));
        if (held == null) {
            return;
        }
        for (ExecutableElement method : ElementFilter.methodsIn(project.elements.getAllMembers(held))) {
            if (method.getSimpleName().contentEquals("close") && method.getParameters().isEmpty()) {
                Project.MethodInfo info = project.method(method);
                if (info != null) {
                    calls(resource, info, false);
                } else {
                    declared(resource, method, method.getThrownTypes(), held.getSimpleName() + ".close");
                    if (project.isOpen(held)) {
                        current.calls(handler, choice(method), calling(method, resource));
                    }
                }
            }
        }
    }

    /**
     * What the {@code throws} clause of a JDK method says of a call:
     * {@code thrown} is the clause with its type variables filled in. The
     * unchecked exceptions some clauses name are in the table.
     */
    private void declared(Tree at, ExecutableElement method, List<? extends TypeMirror> thrown, String name) {
        List<TypeElement> own = method.getThrownTypes().stream().map(Project::element).toList();
        for (TypeMirror each : thrown) {
            TypeMirror type = each;
            while (type.getKind() == TypeKind.TYPEVAR) {
                type = ((TypeVariable) type).getUpperBound();
            }
            TypeElement known = Project.element(type);
            if (known != null && !(own.contains(known) && project.isUnchecked(known))) {
                current.makes(handler, known, true, name + " raises " + nameOf(known) + line(at));
            }
        }
    }

    private static boolean isWhole(TypeMirror type) {
        return type != null && switch (type.getKind()) {
            case BYTE, SHORT, CHAR, INT, LONG -> true;
            default -> false;
        };
    }

    @Override
    public Void visitBinary(BinaryTree tree, Void unused) {
        super.visitBinary(tree, null);
        divides(tree, tree.getRightOperand());
        TypeElement result = Project.element(typeOf(tree));
        if (result != null) {
            callsBack(tree, typeOf(tree.getLeftOperand()), callbacks.method("java.lang.Object.toString"), 0);
            callsBack(tree, typeOf(tree.getRightOperand()), callbacks.method("java.lang.Object.toString"), 0);
        }
        return null;
    }

    private void divides(Tree tree, ExpressionTree by) {
        boolean divides = switch (tree.getKind()) {
            case DIVIDE, REMAINDER, DIVIDE_ASSIGNMENT, REMAINDER_ASSIGNMENT -> isWhole(typeOf(tree)) && isWhole(unboxed(typeOf(by)));
            default -> false;
        };
        Object divisor = divides ? Formats.constant(project, file, by) : null;
        if (divides && (divisor == null || divisor instanceof Number number && number.longValue() == 0
                || divisor instanceof Character c && c == 0)) {
            fails(tree, "ArithmeticException", "a division");
        }
    }

    private TypeMirror unboxed(TypeMirror type) {
        TypeMirror primitive = type.getKind().isPrimitive() ? null : shapes.unboxed(type);
        return primitive != null ? primitive : type;
    }

    @Override
    public Void visitCompoundAssignment(CompoundAssignmentTree tree, Void unused) {
        super.visitCompoundAssignment(tree, null);
        divides(tree, tree.getExpression());
        if (Project.element(typeOf(tree)) != null) {
            callsBack(tree, typeOf(tree.getExpression()), callbacks.method("java.lang.Object.toString"), 0);
        }
        return null;
    }

    @Override
    public Void visitArrayAccess(ArrayAccessTree tree, Void unused) {
        super.visitArrayAccess(tree, null);
        fails(tree, "ArrayIndexOutOfBoundsException", "an index");
        return null;
    }

    @Override
    public Void visitNewArray(NewArrayTree tree, Void unused) {
        super.visitNewArray(tree, null);
        for (ExpressionTree length : tree.getDimensions()) {
            if (!(Formats.constant(project, file, length) instanceof Integer known) || known < 0) {
                fails(tree, "NegativeArraySizeException", "an array length");
                break;
            }
        }
        return null;
    }

    @Override
    public Void visitTypeCast(TypeCastTree tree, Void unused) {
        super.visitTypeCast(tree, null);
        if (flow.castMayFail.contains(tree)) {
            fails(tree, "ClassCastException", "a cast");
        }
        return null;
    }

    @Override
    public Void visitEnhancedForLoop(EnhancedForLoopTree tree, Void unused) {
        scan(tree.getExpression(), null);
        callbacks.runOf(project.named("java.lang.Iterable")).forEach(m -> runs(tree, typeOf(tree.getExpression()), m));
        walked.push(whole(tree.getExpression()));
        scan(tree.getVariable(), null);
        scan(tree.getStatement(), null);
        walked.pop();
        return null;
    }

    /** The name of the collection that an expression looks at: {@code all} of {@code this.all.keySet()}. */
    private String whole(ExpressionTree tree) {
        List<ExpressionTree> above = new ArrayList<>();
        ExpressionTree at = bare(tree);
        while (!wholes.containsKey(at) && at instanceof MethodInvocationTree call && call.getMethodSelect() instanceof MemberSelectTree select
                && !project.isProject(element(call))
                && (VIEWS.contains(select.getIdentifier().toString()) || isStream(Project.element(typeOf(select.getExpression()))))) {
            above.add(at);
            at = bare(select.getExpression());
        }
        String name = wholes.get(at);
        if (name == null) {
            name = at.toString();
            name = name.startsWith("this.") ? name.substring(5) : name;
            wholes.put(at, name);
        }
        for (ExpressionTree each : above) {
            wholes.put(each, name);
        }
        return name;
    }

    // Names.

    @Override
    public Void visitIdentifier(IdentifierTree tree, Void unused) {
        field(tree);
        return null;
    }

    @Override
    public Void visitMemberSelect(MemberSelectTree tree, Void unused) {
        field(tree);
        return super.visitMemberSelect(tree, null);
    }

    private void field(ExpressionTree tree) {
        Element element = element(tree);
        if (current != null && element instanceof VariableElement variable && variable.getKind().isField()
                && variable.getModifiers().contains(Modifier.STATIC) && variable.getConstantValue() == null) {
            uses(tree, Project.owner(variable));
            if (tree != target && project.isProject(variable)) {
                current.reads(variable);
            }
        }
    }

    @Override
    public Void visitAssignment(AssignmentTree tree, Void unused) {
        target = bare(tree.getVariable());
        return super.visitAssignment(tree, null);
    }

    // Functions as values.

    @Override
    public Void visitLambdaExpression(LambdaExpressionTree tree, Void unused) {
        CallGraph.Unit unit = unit(current);
        functions.put(tree, unit);
        in(unit, () -> {
            scan(tree.getBody(), null);
            meetsNull(tree);
        });
        function(tree, unit);
        return null;
    }

    @Override
    public Void visitMemberReference(MemberReferenceTree tree, Void unused) {
        scan(tree.getQualifierExpression(), null);
        CallGraph.Unit unit = unit(current);
        functions.put(tree, unit);
        if (element(tree) instanceof ExecutableElement called) {
            TypeMirror on = typeOf(tree.getQualifierExpression());
            in(unit, () -> {
                if (called.getKind() == ElementKind.CONSTRUCTOR) {
                    constructs(tree, called, List.of());
                } else {
                    invokes(tree, called, null, on, List.of(), called.getThrownTypes());
                }
                meetsNull(tree);
            });
        }
        function(tree, unit);
        return null;
    }

    /** Whether a lambda or a method reference is an object of the interface. */
    boolean isLambda(Project.TypeInfo type) {
        return lambdas.contains(type);
    }

    /** A call of the interface's method may run the function, unless only the JDK gets it. */
    private void function(Tree tree, CallGraph.Unit unit) {
        TypeElement asked = Project.element(typeOf(tree));
        ExecutableElement method = asked == null ? null : project.functionalMethod(asked);
        if (method == null) {
            return;
        }
        if (project.type(asked) != null) {
            lambdas.add(project.type(asked));
        }
        if (isRunByLibrary(tree)) {
            return;
        }
        String because = "calls the function" + line(tree);
        choice(method).calls(null, unit, because);
        Project.MethodInfo info = project.method(method);
        if (info != null) {
            info.overrides.forEach(o -> choice(o).calls(null, unit, because));
        }
    }

    /** Whether the function is an argument of a JDK method that asks for one: {@code list.forEach(x -> ..)}. */
    private boolean isRunByLibrary(Tree tree) {
        TreePath path = getCurrentPath().getParentPath();
        Tree arg = tree;
        while (path.getLeaf() instanceof ParenthesizedTree || path.getLeaf() instanceof TypeCastTree) {
            arg = path.getLeaf();
            path = path.getParentPath();
        }
        if (!(path.getLeaf() instanceof MethodInvocationTree call) || !(element(call) instanceof ExecutableElement called)
                || project.isProject(called)) {
            return false;
        }
        int i = call.getArguments().indexOf(arg);
        return i >= 0 && isRun(called, i);
    }

    /** Whether a parameter of a JDK method is a function, a stream or a collector, not any value. */
    private boolean isRun(ExecutableElement called, int i) {
        List<? extends VariableElement> params = called.getParameters();
        TypeElement type = Project.element(params.get(Math.min(i, params.size() - 1)).asType());
        return type != null && (project.functionalMethod(type) != null || isStream(type) || isCollector(type));
    }

    // Calls.

    @Override
    public Void visitMethodInvocation(MethodInvocationTree tree, Void unused) {
        ExecutableElement called = (ExecutableElement) element(tree);
        ExpressionTree select = tree.getMethodSelect();
        ExpressionTree on = select instanceof MemberSelectTree member ? member.getExpression() : null;
        boolean goes = on != null && !project.isProject(called) && !called.getModifiers().contains(Modifier.STATIC)
                && !called.getEnclosingElement().toString().startsWith("java.util.Optional");
        scan(select, null);
        for (ExpressionTree arg : tree.getArguments()) {
            if (goes && (bare(arg) instanceof LambdaExpressionTree || bare(arg) instanceof MemberReferenceTree)) {
                // all.forEach(x -> ..) and all.stream().filter(x -> ..): it runs while they go over all.
                walked.push(whole(on));
                scan(arg, null);
                walked.pop();
            } else {
                scan(arg, null);
            }
        }
        if (goes && called.getParameters().isEmpty() && called.getSimpleName().toString().endsWith("terator")) {
            iterated.add(whole(on));
        }
        if (called.getKind() == ElementKind.CONSTRUCTOR) {
            constructor(tree, called, new ArrayList<>(tree.getArguments()));
            return null;
        }
        List<? extends TypeMirror> thrown = typeOf(select) instanceof ExecutableType used ? used.getThrownTypes() : called.getThrownTypes();
        invokes(tree, called, on, on == null ? null : typeOf(on), new ArrayList<>(tree.getArguments()), thrown);
        return null;
    }

    private void invokes(Tree at, ExecutableElement called, ExpressionTree on, TypeMirror onType, List<? extends ExpressionTree> args,
            List<? extends TypeMirror> thrown) {
        boolean isStatic = called.getModifiers().contains(Modifier.STATIC);
        if (isStatic) {
            uses(at, (TypeElement) called.getEnclosingElement());
        }
        Project.MethodInfo info = project.method(called);
        if (info != null) {
            if (info.isAdded() && called.getSimpleName().contentEquals("valueOf")) {
                fails(at, "IllegalArgumentException", info.owner.name + ".valueOf");
                return;
            }
            boolean exact = isStatic || called.getModifiers().contains(Modifier.PRIVATE)
                    || on instanceof IdentifierTree name && name.getName().contentEquals("super");
            calls(at, info, exact);
        } else if (onType == null || onType.getKind() != TypeKind.ARRAY) {
            library(at, called, on, onType, args, thrown);
        }
    }

    private void library(Tree at, ExecutableElement called, ExpressionTree on, TypeMirror onType, List<? extends ExpressionTree> args,
            List<? extends TypeMirror> thrown) {
        String name = called.getSimpleName().toString();
        TypeElement owner = (TypeElement) called.getEnclosingElement();
        TypeElement start = Project.element(onType);
        Library.Member member = project.library.method(start != null ? start : owner, called);
        String shown = owner.getSimpleName() + "." + name;
        declared(at, called, thrown, shown);
        ExecutableElement asked = project.functionalMethod(owner);
        if (asked == called) {
            current.calls(handler, choice(called), calling(called, at));
        } else {
            TypeMirror object = onType != null ? onType : type.element.asType();
            if (project.libraryOverrides.containsKey(called)) {
                runs(at, object, called);
            }
            callbacks.runBy(called).forEach(m -> runs(at, object, m));
        }
        gets(at, called, args);
        if (member == null) {
            return;
        }
        raises(at, member, shown, args);
        if (member.is("changes")) {
            Integer changed = flow.changedCollection.get(at);
            if (changed != null && shapes.graph.has(changed, Graph.FIXED)) {
                fails(at, "UnsupportedOperationException", shown);
            }
            ExpressionTree named = at instanceof MemberReferenceTree reference ? reference.getQualifierExpression() : on;
            String whole = named == null ? "" : whole(named);
            if (walked.contains(whole) || iterated.contains(whole)) {
                fails(at, "java.util.ConcurrentModificationException", "a change in a loop over it");
            }
        }
        callbacks(at, member, name, onType, args);
        if (isStream(start) && !isChain(on)) {
            current.calls(handler, streams, "runs a stream" + line(at));
        }
        given(at, called, args, onType);
        refused(at);
        if (name.equals("sorted")) {
            // It is sorted where the stream ends, which may be in other code.
            later(streams, at, flow.nullAt.get(at));
            Flow.Refused refused = flow.refusedAt.get(at);
            if (refused != null) {
                streams.needs(null, named("NullPointerException"), refused.value(), refused.collection(), line(at));
            }
        }
    }

    /** A null for a collection that fails on one. */
    private void refused(Tree at) {
        Flow.Refused refused = flow.refusedAt.get(at);
        if (refused != null) {
            current.needs(handler, named("NullPointerException"), refused.value(), refused.collection(), line(at));
        }
    }

    private void later(CallGraph.Unit unit, Tree at, Integer node) {
        if (node != null) {
            unit.needs(null, named("NullPointerException"), node, Graph.NONE, line(at));
        }
    }

    private void raises(Tree at, Library.Member member, String shown, List<? extends ExpressionTree> args) {
        member.raises().forEach(e -> fails(at, e, shown));
        boolean replaces = member.text().startsWith("replaceAll(String") || member.text().startsWith("replaceFirst(String");
        if (replaces && args.size() == 2 && Formats.constant(project, file, args.get(1)) == null) {
            fails(at, "IllegalArgumentException", shown);
            fails(at, "IndexOutOfBoundsException", shown);
        }
    }

    /** The program's toString, equals, hashCode and compareTo that the call runs. */
    private void callbacks(Tree at, Library.Member member, String name, TypeMirror on, List<? extends ExpressionTree> args) {
        List<TypeMirror> values = new ArrayList<>(at instanceof MemberReferenceTree ? project.exchanged(typeOf(at)) : List.of());
        args.forEach(a -> values.add(typeOf(a)));
        List<TypeMirror> compared = project.compared(name, on, values, at instanceof MethodInvocationTree ? typeOf(at) : null);
        Consumer<ExecutableElement> all = method -> compared.forEach(v -> callsBack(at, v, method, 0));
        if (member.is("text")) {
            values.forEach(v -> callsBack(at, v, callbacks.method("java.lang.Object.toString"), 0));
            callsBack(at, on, callbacks.method("java.lang.Object.toString"), 0);
        }
        if (member.is("equals")) {
            all.accept(callbacks.method("java.lang.Object.equals"));
        }
        if (member.is("hash")) {
            all.accept(callbacks.method("java.lang.Object.hashCode"));
            all.accept(callbacks.method("java.lang.Object.equals"));
        }
        if (member.is("order")) {
            all.accept(callbacks.method("java.lang.Comparable.compareTo"));
            ExecutableElement compare = callbacks.method("java.util.Comparator.compare");
            current.calls(handler, choice(compare), calling(compare, at));
        }
    }

    /** What a method of the JDK runs of the objects it gets. */
    private void gets(Tree at, ExecutableElement called, List<? extends ExpressionTree> args) {
        List<? extends VariableElement> params = called.getParameters();
        for (int i = 0; i < args.size(); i++) {
            TypeElement asked = Project.element(params.get(Math.min(i, params.size() - 1)).asType());
            TypeMirror given = asked == null ? null : typeOf(args.get(i));
            if (given != null) {
                callbacks.runOf(asked).forEach(m -> runs(at, given, m));
            }
        }
    }

    private boolean isStream(TypeElement type) {
        return type != null && project.isSubtype(type, "java.util.stream.BaseStream");
    }

    private boolean isCollector(TypeElement type) {
        return type != null && type.getQualifiedName().contentEquals("java.util.stream.Collector");
    }

    /** Whether the steps of the stream are in the expression itself, so that their functions are known. */
    private boolean isChain(ExpressionTree on) {
        return on != null && bare(on) instanceof MethodInvocationTree call && element(call) instanceof ExecutableElement called
                && !project.isProject(called);
    }

    /** The functions a call of the JDK gets: it runs them, or something it gives holds them. */
    private void given(Tree at, ExecutableElement called, List<? extends ExpressionTree> args, TypeMirror on) {
        for (int i = 0; i < args.size(); i++) {
            if (!isRun(called, i)) {
                continue;
            }
            ExpressionTree arg = bare(args.get(i));
            TypeElement type = Project.element(typeOf(args.get(i)));
            CallGraph.Unit function = functions.get(arg);
            ExecutableElement asked = type == null ? null : project.functionalMethod(type);
            if (function == null && isStream(type)) {
                function = isChain(arg) ? null : streams;
            } else if (function == null && isCollector(type)) {
                function = isChain(arg) ? null : collectors;
            } else if (function == null && asked != null) {
                function = choice(asked);
            } else if (function == null && project.type(type) != null) {
                // A class of the program that is a function: new ByName().
                List<? extends VariableElement> params = called.getParameters();
                function = version(project.type(type), project.functionalMethod(
                        Project.element(params.get(Math.min(i, params.size() - 1)).asType())));
            }
            if (function == null) {
                continue;
            }
            String because = "runs a function given to it" + line(at);
            current.calls(handler, function, because);
            holds(called.getReturnType(), function, because);
            holds(on, function, because);
        }
    }

    private void holds(TypeMirror holder, CallGraph.Unit function, String because) {
        TypeElement type = Project.element(holder);
        ExecutableElement asked = type == null ? null : project.functionalMethod(type);
        if (isStream(type)) {
            streams.calls(null, function, because);
        } else if (isCollector(type)) {
            collectors.calls(null, function, because);
        } else if (asked != null && project.type(type) == null) {
            choice(asked).calls(null, function, because);
        }
    }

    @Override
    public Void visitNewClass(NewClassTree tree, Void unused) {
        super.visitNewClass(tree, null);
        constructs(tree, (ExecutableElement) element(tree), new ArrayList<>(tree.getArguments()));
        return null;
    }

    private void constructs(Tree at, ExecutableElement constructor, List<? extends ExpressionTree> args) {
        uses(at, (TypeElement) constructor.getEnclosingElement());
        constructor(at, constructor, args);
    }

    private void constructor(Tree at, ExecutableElement constructor, List<? extends ExpressionTree> args) {
        Project.MethodInfo info = project.method(constructor);
        TypeElement made = (TypeElement) constructor.getEnclosingElement();
        if (info != null) {
            calls(at, info, true);
            return;
        }
        if (project.type(made) != null) {
            current.calls(handler, instance(made), "makes " + nameOf(made) + line(at));
            return;
        }
        Library.Member member = project.library.method(made, constructor);
        String shown = "new " + made.getSimpleName();
        declared(at, constructor, constructor.getThrownTypes(), shown);
        if (member != null) {
            raises(at, member, shown, args);
            callbacks(at, member, "new", at instanceof NewClassTree ? typeOf(at) : made.asType(), args);
        }
        gets(at, constructor, args);
        // A sorted collection keeps the comparator it gets.
        given(at, constructor, args, null);
        refused(at);
        Integer kept = flow.keptOrder.get(at);
        if (kept != null) {
            // It fails where the collection uses it, which may be in other code.
            current.needs(handler, named("NullPointerException"), kept, Graph.NONE, line(at));
            later(choice(callbacks.method("java.util.Comparator.compare")), at, kept);
        }
    }
}
