import com.sun.source.tree.AnnotationTree;
import com.sun.source.tree.ArrayAccessTree;
import com.sun.source.tree.AssertTree;
import com.sun.source.tree.BinaryTree;
import com.sun.source.tree.BlockTree;
import com.sun.source.tree.CatchTree;
import com.sun.source.tree.ClassTree;
import com.sun.source.tree.CompoundAssignmentTree;
import com.sun.source.tree.EnhancedForLoopTree;
import com.sun.source.tree.ExpressionStatementTree;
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
import com.sun.source.tree.StatementTree;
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

    private final Project project;
    private final Shapes shapes;
    private final Flow flow;
    private final Statics statics;
    private final CallGraph graph;

    private final List<CallGraph.Unit> units = new ArrayList<>();
    private final Map<ExecutableElement, CallGraph.Unit> bodies = new HashMap<>();
    private final Map<TypeElement, CallGraph.Unit> starts = new HashMap<>();
    private final Map<TypeElement, CallGraph.Unit> instances = new HashMap<>();
    private final Map<ExecutableElement, CallGraph.Unit> choices = new HashMap<>();
    private final Map<Tree, CallGraph.Unit> functions = new IdentityHashMap<>();
    private final Map<TypeElement, Map<String, CallGraph.Unit>> callbacks = new HashMap<>();
    private final Map<String, ExecutableElement> named = new HashMap<>();
    /** Runs the functions that streams hold. */
    private final CallGraph.Unit streams = unit();
    private final CallGraph.Unit collectors = unit();

    private Source.Unit file;
    private CallGraph.Unit current;
    private CallGraph.Handler handler;
    private Project.TypeInfo type;
    /** The collections that a loop around goes over. */
    private final Deque<String> walked = new ArrayDeque<>();

    Calls(Project project, Shapes shapes, Flow flow, Statics statics) {
        this.project = project;
        this.shapes = shapes;
        this.flow = flow;
        this.statics = statics;
        this.graph = new CallGraph(project::isSubtype, named("Throwable"), named("ExceptionInInitializerError"));
    }

    void run() {
        for (Source.Unit each : project.source.units) {
            file = each;
            scan(each.tree(), null);
        }
        graph.solve(units);
    }

    /** What a call of exactly this method does. */
    CallGraph.Unit of(Project.MethodInfo method) {
        return body(method.element);
    }

    /** What a call can do that runs this method or one that overrides it. */
    CallGraph.Unit anyOf(Project.MethodInfo method) {
        return isOpen(method) ? choice(method.element) : body(method.element);
    }

    private static boolean isOpen(Project.MethodInfo method) {
        return method.tree.getBody() == null || !method.overriddenBy.isEmpty();
    }

    /** The static initialisation of a class. */
    CallGraph.Unit startOf(Project.TypeInfo of) {
        return starts.computeIfAbsent(of.element, t -> unit());
    }

    private CallGraph.Unit unit() {
        CallGraph.Unit unit = new CallGraph.Unit();
        units.add(unit);
        return unit;
    }

    private CallGraph.Unit body(ExecutableElement method) {
        return bodies.computeIfAbsent(method, m -> unit());
    }

    private CallGraph.Unit instance(TypeElement of) {
        return instances.computeIfAbsent(of, t -> unit());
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
            known = unit();
            choices.put(method, known);
            Project.MethodInfo info = project.method(method);
            List<Project.MethodInfo> others = info == null ? project.libraryOverrides.getOrDefault(method, List.of()) : info.overriddenBy;
            if (info != null && info.tree.getBody() != null) {
                known.calls(null, body(method), "calls " + info.path());
            }
            for (Project.MethodInfo other : others) {
                known.calls(null, body(other.element), "calls " + other.path());
            }
        }
        return known;
    }

    private void calls(Tree at, Project.MethodInfo method, boolean exact) {
        boolean one = exact || !isOpen(method);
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
                    current.calls(handler, callback(info, method), calling(method, at));
                    return;
                }
                boolean open = element.getQualifiedName().contentEquals("java.lang.Object")
                        || project.library.is(element, "implement") || project.library.is(element, "extend");
                if (open) {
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
    private CallGraph.Unit callback(Project.TypeInfo of, ExecutableElement method) {
        Map<String, CallGraph.Unit> known = callbacks.computeIfAbsent(of.element, t -> new HashMap<>());
        String name = method.getSimpleName().toString();
        if (known.containsKey(name)) {
            return known.get(name);
        }
        CallGraph.Unit unit = unit();
        known.put(name, unit);
        Set<Project.TypeInfo> related = new HashSet<>();
        above(of, related);
        below(of, related);
        for (Project.TypeInfo each : related) {
            boolean own = false;
            for (Project.MethodInfo info : each.methods) {
                if (info.element.getSimpleName().contentEquals(name) && info.overrides.contains(method)) {
                    unit.calls(null, body(info.element), "calls " + info.path());
                    own = true;
                }
            }
            if (!own && each.isRecord()) {
                CallGraph.Unit before = current;
                CallGraph.Handler outer = handler;
                current = unit;
                handler = null;
                each.components().forEach(c -> callsBack(each.tree, c.asType(), method, 0));
                current = before;
                handler = outer;
            }
        }
        return unit;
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

    private ExecutableElement method(String owner, String name) {
        return named.computeIfAbsent(owner + "." + name, n -> ElementFilter.methodsIn(
                project.named(owner).getEnclosedElements()).stream()
                .filter(m -> m.getSimpleName().contentEquals(name)).findFirst().orElseThrow());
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
        super.scan(tree, null);
        if (current != null && !(tree instanceof LambdaExpressionTree)) {
            meetsNull(tree);
        }
        return null;
    }

    private void meetsNull(Tree tree) {
        Integer node = flow.nullAt.get(tree);
        if (node != null && shapes.graph.has(node, Graph.NULL)) {
            fails(tree, "NullPointerException", "a null");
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
        if (info != null && isOpen(info)) {
            choice(info.element);
        }
        if (info == null || tree.getBody() == null) {
            return null;
        }
        in(body(info.element), () -> {
            if (info.isConstructor()) {
                String first = firstCall(tree.getBody());
                if (first.isEmpty() && project.type(Project.element(type.element.getSuperclass())) != null) {
                    project.type(Project.element(type.element.getSuperclass())).methods.stream()
                            .filter(m -> m.isConstructor() && m.element.getParameters().isEmpty()).forEach(m -> calls(tree, m, true));
                }
                if (!first.equals("this")) {
                    current.calls(null, instance(type.element), "sets the fields of " + type.name + line(tree));
                }
            }
            scan(tree.getBody(), null);
        });
        return null;
    }

    /** {@code super} or {@code this} where the constructor calls another one. */
    private static String firstCall(BlockTree body) {
        for (StatementTree statement : body.getStatements()) {
            if (statement instanceof ExpressionStatementTree expression && expression.getExpression() instanceof MethodInvocationTree call
                    && call.getMethodSelect() instanceof IdentifierTree name
                    && (name.getName().contentEquals("super") || name.getName().contentEquals("this"))) {
                return name.getName().toString();
            }
        }
        return "";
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
            callsBack(tree, typeOf(tree.getLeftOperand()), method("java.lang.Object", "toString"), 0);
            callsBack(tree, typeOf(tree.getRightOperand()), method("java.lang.Object", "toString"), 0);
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
            callsBack(tree, typeOf(tree.getExpression()), method("java.lang.Object", "toString"), 0);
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
        TypeElement over = Project.element(typeOf(tree.getExpression()));
        if (over != null && (project.type(over) != null || over.getQualifiedName().contentEquals("java.lang.Iterable"))) {
            iterates(tree, over);
        }
        walked.push(tree.getExpression().toString().replaceAll("\\.(keySet|values|entrySet)\\(\\)$", ""));
        scan(tree.getVariable(), null);
        scan(tree.getStatement(), null);
        walked.pop();
        return null;
    }

    /** The loop calls the iterator of a class of the program. */
    private void iterates(Tree at, TypeElement over) {
        for (Project.MethodInfo info : project.libraryOverrides.getOrDefault(method("java.lang.Iterable", "iterator"), List.of())) {
            if (project.isSubtype(info.owner.element, over) || project.isSubtype(over, info.owner.element)) {
                calls(at, info, false);
            }
        }
        for (String step : List.of("hasNext", "next")) {
            ExecutableElement method = method("java.util.Iterator", step);
            current.calls(handler, choice(method), calling(method, at));
        }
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

    private void field(Tree tree) {
        Element element = element(tree);
        if (current != null && element instanceof VariableElement variable && variable.getKind().isField()
                && variable.getModifiers().contains(Modifier.STATIC) && variable.getConstantValue() == null) {
            uses(tree, (TypeElement) variable.getEnclosingElement());
        }
    }

    // Functions as values.

    @Override
    public Void visitLambdaExpression(LambdaExpressionTree tree, Void unused) {
        CallGraph.Unit unit = unit();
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
        CallGraph.Unit unit = unit();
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

    /** A call of the interface's method may run the function, unless only the JDK gets it. */
    private void function(Tree tree, CallGraph.Unit unit) {
        TypeElement asked = Project.element(typeOf(tree));
        ExecutableElement method = asked == null ? null : project.functionalMethod(asked);
        if (method == null || isRunByLibrary(tree)) {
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
        super.visitMethodInvocation(tree, null);
        ExecutableElement called = (ExecutableElement) element(tree);
        ExpressionTree select = tree.getMethodSelect();
        ExpressionTree on = select instanceof MemberSelectTree member ? member.getExpression() : null;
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
            boolean exact = isStatic || called.getModifiers().contains(Modifier.PRIVATE)
                    || on instanceof IdentifierTree name && name.getName().contentEquals("super");
            calls(at, info, exact);
        } else if (project.isProject(called)) {
            added(at, called);
        } else if (onType == null || onType.getKind() != TypeKind.ARRAY) {
            library(at, called, on, onType, args, thrown);
        }
    }

    /** A method the compiler adds to a record or an enum. */
    private void added(Tree at, ExecutableElement called) {
        String name = called.getSimpleName().toString();
        Project.TypeInfo owner = project.type(called.getEnclosingElement());
        if (owner.is(ElementKind.ENUM)) {
            if (name.equals("valueOf")) {
                fails(at, "IllegalArgumentException", owner.name + ".valueOf");
            }
        } else if (name.equals("toString") || name.equals("hashCode") || name.equals("equals")) {
            callsBack(at, owner.element.asType(), method("java.lang.Object", name), 0);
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
        if (asked == called || project.libraryOverrides.containsKey(called)) {
            current.calls(handler, choice(called), calling(called, at));
        }
        if (member == null) {
            return;
        }
        raises(at, member, shown, args);
        if (member.is("changes")) {
            Integer changed = flow.changedCollection.get(at);
            if (changed != null && shapes.graph.has(changed, Graph.FIXED)) {
                fails(at, "UnsupportedOperationException", shown);
            }
            if (on != null && walked.contains(on.toString())) {
                fails(at, "java.util.ConcurrentModificationException", "a change in a loop over it");
            }
        }
        callbacks(at, member, name, onType, args);
        if (isStream(start) && !isChain(on)) {
            current.calls(handler, streams, "runs a stream" + line(at));
        }
        given(at, called, args, onType);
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
        List<TypeMirror> values = new ArrayList<>();
        args.forEach(a -> values.add(typeOf(a)));
        List<TypeMirror> compared = project.compared(name, on, values);
        Consumer<ExecutableElement> all = method -> compared.forEach(v -> callsBack(at, v, method, 0));
        if (member.is("text")) {
            values.forEach(v -> callsBack(at, v, method("java.lang.Object", "toString"), 0));
            callsBack(at, on, method("java.lang.Object", "toString"), 0);
        }
        if (member.is("equals")) {
            all.accept(method("java.lang.Object", "equals"));
        }
        if (member.is("hash")) {
            all.accept(method("java.lang.Object", "hashCode"));
            all.accept(method("java.lang.Object", "equals"));
        }
        if (member.is("order")) {
            all.accept(method("java.lang.Comparable", "compareTo"));
            ExecutableElement compare = method("java.util.Comparator", "compare");
            current.calls(handler, choice(compare), calling(compare, at));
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
        // A sorted collection keeps the comparator it gets.
        given(at, constructor, args, null);
    }
}
