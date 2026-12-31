import com.sun.source.tree.AnnotatedTypeTree;
import com.sun.source.tree.AnnotationTree;
import com.sun.source.tree.ArrayAccessTree;
import com.sun.source.tree.ArrayTypeTree;
import com.sun.source.tree.AssertTree;
import com.sun.source.tree.AssignmentTree;
import com.sun.source.tree.BinaryTree;
import com.sun.source.tree.BindingPatternTree;
import com.sun.source.tree.BlockTree;
import com.sun.source.tree.BreakTree;
import com.sun.source.tree.CaseTree;
import com.sun.source.tree.CatchTree;
import com.sun.source.tree.ClassTree;
import com.sun.source.tree.CompoundAssignmentTree;
import com.sun.source.tree.ConditionalExpressionTree;
import com.sun.source.tree.ContinueTree;
import com.sun.source.tree.DoWhileLoopTree;
import com.sun.source.tree.EnhancedForLoopTree;
import com.sun.source.tree.ExpressionTree;
import com.sun.source.tree.ForLoopTree;
import com.sun.source.tree.IdentifierTree;
import com.sun.source.tree.IfTree;
import com.sun.source.tree.ImportTree;
import com.sun.source.tree.InstanceOfTree;
import com.sun.source.tree.LabeledStatementTree;
import com.sun.source.tree.LambdaExpressionTree;
import com.sun.source.tree.LiteralTree;
import com.sun.source.tree.MemberReferenceTree;
import com.sun.source.tree.MemberSelectTree;
import com.sun.source.tree.MethodInvocationTree;
import com.sun.source.tree.MethodTree;
import com.sun.source.tree.NewArrayTree;
import com.sun.source.tree.NewClassTree;
import com.sun.source.tree.ParameterizedTypeTree;
import com.sun.source.tree.ParenthesizedTree;
import com.sun.source.tree.ReturnTree;
import com.sun.source.tree.StatementTree;
import com.sun.source.tree.SwitchExpressionTree;
import com.sun.source.tree.SwitchTree;
import com.sun.source.tree.ThrowTree;
import com.sun.source.tree.Tree;
import com.sun.source.tree.TryTree;
import com.sun.source.tree.TypeCastTree;
import com.sun.source.tree.UnaryTree;
import com.sun.source.tree.VariableTree;
import com.sun.source.tree.WhileLoopTree;
import com.sun.source.tree.YieldTree;
import com.sun.source.util.TreePath;
import com.sun.source.util.TreePathScanner;
import com.sun.source.util.TreeScanner;
import java.util.ArrayDeque;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.Collections;
import java.util.Deque;
import java.util.HashMap;
import java.util.HashSet;
import java.util.IdentityHashMap;
import java.util.List;
import java.util.Map;
import java.util.Set;
import java.util.function.Function;
import javax.lang.model.element.Element;
import javax.lang.model.element.ElementKind;
import javax.lang.model.element.ExecutableElement;
import javax.lang.model.element.Modifier;
import javax.lang.model.element.TypeElement;
import javax.lang.model.element.TypeParameterElement;
import javax.lang.model.element.VariableElement;
import javax.lang.model.type.ArrayType;
import javax.lang.model.type.DeclaredType;
import javax.lang.model.type.ExecutableType;
import javax.lang.model.type.PrimitiveType;
import javax.lang.model.type.TypeKind;
import javax.lang.model.type.TypeMirror;
import javax.lang.model.type.TypeVariable;

/**
 * Follows every value of the program once, from where it is made to every
 * place it can be: where null can be, where a collection with an order of its
 * own is read in order, and where the text or the hash code of an object that
 * has none of its own is used.
 */
final class Flow extends TreePathScanner<Shapes.Shape, Void> {
    /** A use that must not get a mark: it is reported when it does. */
    record Sink(int mark, int node, Source.Unit unit, Tree at) {}

    /** A value given to a collection. */
    record Refused(int value, int collection) {}

    /** A loop or switch that a {@code break} may leave. */
    private static final class Jump {
        final String label;
        boolean left;

        Jump(String label) {
            this.label = label;
        }
    }

    private final Project project;
    private final Shapes shapes;
    private final Graph graph;
    private final Construction construction;
    private final Statics statics;
    private final Callbacks callbacks;
    private final LibraryUse uses;
    private final Known known;

    /** Where a null would end in a NullPointerException, with the node of what must not be null. */
    final Map<Tree, Integer> nullAt = new IdentityHashMap<>();
    /** Where a value goes to a collection that may refuse null, with the nodes of both. */
    final Map<Tree, Refused> refusedAt = new IdentityHashMap<>();
    /** The node of the collection a call would change. */
    final Map<Tree, Integer> changedCollection = new IdentityHashMap<>();
    /** Where a comparator that may fail goes to a collection, with a node that has NULL when it does: it is used later. */
    final Map<Tree, Integer> keptOrder = new IdentityHashMap<>();
    /** Casts that may fail. */
    final Set<Tree> castMayFail = Collections.newSetFromMap(new IdentityHashMap<>());
    final List<Sink> sinks = new ArrayList<>();

    private final Map<Element, Shapes.Shape> declared = new HashMap<>();
    private final Map<Element, Shapes.Shape> results = new HashMap<>();
    private final Map<TypeElement, Shapes.Shape> selves = new HashMap<>();
    private final Map<Element, Integer> ids = new HashMap<>();
    /** The hash code of a class that computes its own. */
    private final Map<TypeElement, Integer> ownHash = new HashMap<>();

    private Source.Unit unit;
    private final Deque<Project.TypeInfo> open = new ArrayDeque<>();
    private final Set<Element> scopes = new HashSet<>();
    private final Deque<Jump> jumps = new ArrayDeque<>();
    /** The label of the next loop or switch. */
    private String label;
    private Shapes.Shape returned;
    private Shapes.Shape yielded;
    private ExecutableElement method;

    Flow(Project project, Shapes shapes, Construction construction, Statics statics, Callbacks callbacks) {
        this.project = project;
        this.shapes = shapes;
        this.graph = shapes.graph;
        this.construction = construction;
        this.statics = statics;
        this.callbacks = callbacks;
        this.known = new Known(graph::either);
        this.uses = new LibraryUse(project, shapes, this, callbacks);
        shapes.inScope = param -> scopes.contains(((TypeParameterElement) param).getGenericElement());
    }

    void run() {
        project.declared.forEach(this::unifyOverrides);
        for (Source.Unit each : project.source.units) {
            unit = each;
            scan(each.tree(), null);
        }
        if (!shapes.places.close(project.types.getNullType())) {
            project.source.report.unsupported(project.source.units.get(0).file(), "too many values in containers that have several types");
        }
        uses.finish();
    }

    /** The uses that show an order, a text or a hash code that differs from run to run. */
    void report() {
        for (Sink sink : sinks) {
            if (graph.has(sink.node(), sink.mark())) {
                String what = switch (sink.mark()) {
                    case Graph.ORDER -> "order";
                    case Graph.TEXT -> "text";
                    default -> "hash code";
                };
                project.source.report.unsupported(sink.unit(), sink.at(),
                        what + " that differs from run to run (" + graph.why(sink.node(), sink.mark()) + ")");
            }
        }
    }

    // What declarations hold.

    Shapes.Shape declared(VariableElement variable) {
        Shapes.Shape shape = declared.get(variable);
        if (shape == null) {
            shape = shapes.fresh(variable.asType());
            declared.put(variable, shape);
            if (variable.getKind() == ElementKind.ENUM_CONSTANT) {
                graph.mark(shape.node(), Graph.HASH, "enum " + project.erasedName(variable.asType()));
            }
        }
        return shape;
    }

    Shapes.Shape result(ExecutableElement of) {
        Shapes.Shape shape = results.get(of);
        if (shape == null) {
            shape = shapes.fresh(of.getReturnType());
            results.put(of, shape);
        }
        return shape;
    }

    private Shapes.Shape self(TypeElement type) {
        Shapes.Shape shape = selves.get(type);
        if (shape == null) {
            shape = shapes.itself(shapes.fresh(type.asType()).at(Graph.NONE));
            if (project.type(type) != null) {
                shape = shape.at(graph.node());
                made(shape, project.type(type));
            }
            selves.put(type, shape);
        }
        return shape;
    }

    /** A method and what it overrides have one signature. */
    private void unifyOverrides(Project.TypeInfo type) {
        for (Project.TypeInfo at = type; at != null; at = at.outer) {
            scopes.add(at.element);
            if (at.method != null) {
                scopes.add(at.method.element);
            }
        }
        for (Project.MethodInfo info : type.allMethods()) {
            VariableElement component = info.isAdded() ? type.component(info) : null;
            if (component != null && !info.overrides.isEmpty()) {
                shapes.flow(declared(component), result(info.element));
            }
            info.givenByLibrary.forEach(given -> shapes.flow(uses.given(given), result(info.element)));
            for (ExecutableElement over : info.overrides) {
                TypeElement owner = Project.owner(over);
                // The type parameters of the two methods are the same ones.
                scopes.add(over);
                List<? extends TypeParameterElement> own = info.element.getTypeParameters();
                for (int i = 0; i < Math.min(own.size(), over.getTypeParameters().size()); i++) {
                    graph.edge(shapes.instance(over.getTypeParameters().get(i)), shapes.instance(own.get(i)));
                }
                scopes.add(info.element);
                Shapes.Shape above = shapes.asSuper(self(type.element), owner);
                Shapes.Env env = above == null ? null : shapes.env(owner, above);
                boolean ours = project.isProject(over);
                for (int i = 0; i < over.getParameters().size(); i++) {
                    VariableElement theirs = over.getParameters().get(i);
                    Shapes.Shape param = declared(info.element.getParameters().get(i));
                    shapes.unify(param, ours ? shapes.inside(declared(theirs), env) : shapes.substitute(theirs.asType(), env));
                }
                shapes.unify(result(info.element), ours ? shapes.inside(result(over), env) : shapes.substitute(over.getReturnType(), env));
                if (over.getSimpleName().contentEquals("equals")) {
                    graph.mark(declared(info.element.getParameters().get(0)).node(), Graph.NULL);
                }
            }
        }
        scopes.clear();
    }

    // Trees.

    TypeMirror type(Tree tree) {
        return project.source.trees.getTypeMirror(new TreePath(getCurrentPath(), tree));
    }

    Element element(Tree tree) {
        return project.source.trees.getElement(new TreePath(getCurrentPath(), tree));
    }

    private static boolean isString(TypeMirror type) {
        TypeElement element = Project.element(type);
        return element != null && element.getQualifiedName().contentEquals("java.lang.String");
    }

    private static ExpressionTree bare(ExpressionTree tree) {
        ExpressionTree at = tree;
        while (at instanceof ParenthesizedTree inner) {
            at = inner.getExpression();
        }
        return at;
    }

    // Names whose value is known better than their declaration.

    private int id(Element element) {
        return ids.computeIfAbsent(element, e -> ids.size());
    }

    /** The key of a local, or of a field reached from one or from this object; null for anything else. */
    private String key(ExpressionTree tree) {
        ExpressionTree at = bare(tree);
        if (at instanceof MethodInvocationTree call) {
            VariableElement read = accessed(call);
            at = call.getMethodSelect();
            ExpressionTree on = at instanceof MemberSelectTree select ? select.getExpression() : null;
            String base = read == null ? null : on == null ? "this" : on instanceof IdentifierTree name && isSelf(name) ? "this" : key(on);
            return base == null ? null : base + "." + id(read);
        }
        if (at instanceof IdentifierTree || at instanceof MemberSelectTree) {
            Element element = element(at);
            if (element == null || !(element instanceof VariableElement) || at instanceof IdentifierTree name && isSelf(name)) {
                return null;
            }
            if (element.getKind() != ElementKind.FIELD) {
                return element.getKind() == ElementKind.ENUM_CONSTANT ? null : "v" + id(element);
            }
            String field = id(element) + (element.getModifiers().contains(Modifier.FINAL) ? "" : "!");
            if (element.getModifiers().contains(Modifier.STATIC)) {
                return "s" + field;
            }
            if (at instanceof IdentifierTree) {
                return "this." + field;
            }
            ExpressionTree on = bare(((MemberSelectTree) at).getExpression());
            String base = on instanceof IdentifierTree name && isSelf(name) ? "this" : key(on);
            return base == null ? null : base + "." + field;
        }
        return null;
    }

    /** The field of a record that {@code point.x()} gives; null for any other call. */
    private VariableElement accessed(MethodInvocationTree call) {
        if (!call.getArguments().isEmpty() || !(element(call) instanceof ExecutableElement called)) {
            return null;
        }
        Project.TypeInfo owner = project.type(called.getEnclosingElement());
        Project.MethodInfo info = project.method(called);
        return owner == null || !info.isAdded() ? null : owner.component(info);
    }

    private static boolean isSelf(IdentifierTree name) {
        return name.getName().contentEquals("this") || name.getName().contentEquals("super");
    }

    private Shapes.Shape known(ExpressionTree tree, Shapes.Shape shape) {
        Integer node = shape.node() == Graph.NONE ? null : known.get(key(tree));
        return node == null ? shape : shape.at(node);
    }

    /** The program goes on only when the value was not null. */
    private void notNull(ExpressionTree tree) {
        String key = key(tree);
        ExpressionTree at = bare(tree);
        VariableElement variable = key == null ? null
                : at instanceof MethodInvocationTree call ? accessed(call) : (VariableElement) element(at);
        if (variable != null && !variable.asType().getKind().isPrimitive()) {
            Integer now = known.get(key);
            known.put(key, graph.withoutNull(now != null ? now : declared(variable).node()));
        }
    }

    private void isType(ExpressionTree tree, TypeMirror type) {
        String key = key(tree);
        if (key != null && type != null) {
            known.put(key + "@" + project.types.erasure(type), 0);
        }
    }

    /** What is known where the condition came out as {@code truth}. */
    private void narrow(ExpressionTree condition, boolean truth) {
        ExpressionTree at = bare(condition);
        if (at instanceof UnaryTree not && at.getKind() == Tree.Kind.LOGICAL_COMPLEMENT) {
            narrow(not.getExpression(), !truth);
        } else if (at instanceof BinaryTree both && at.getKind() == (truth ? Tree.Kind.CONDITIONAL_AND : Tree.Kind.CONDITIONAL_OR)) {
            narrow(both.getLeftOperand(), truth);
            if (runsCode(both.getRightOperand())) {
                known.forgetFields();
            }
            narrow(both.getRightOperand(), truth);
        } else if (at instanceof BinaryTree compared && at.getKind() == (truth ? Tree.Kind.NOT_EQUAL_TO : Tree.Kind.EQUAL_TO)) {
            if (isNull(compared.getRightOperand())) {
                notNull(assigned(compared.getLeftOperand()));
            } else if (isNull(compared.getLeftOperand())) {
                notNull(assigned(compared.getRightOperand()));
            }
        } else if (at instanceof BinaryTree compared && at.getKind() == (truth ? Tree.Kind.EQUAL_TO : Tree.Kind.NOT_EQUAL_TO)) {
            // if (getClass() != o.getClass()) return false;
            ExpressionTree other = classOf(compared.getLeftOperand());
            ExpressionTree own = classOf(compared.getRightOperand());
            if (other != null && own != null && !open.isEmpty()) {
                isType(other, open.peek().element.asType());
                isType(own, open.peek().element.asType());
            }
        } else if (at instanceof InstanceOfTree test && truth) {
            notNull(assigned(test.getExpression()));
            isType(test.getExpression(), testedType(test));
        } else if (at instanceof MethodInvocationTree call && call.getArguments().size() == 1) {
            Element called = element(call);
            boolean objects = called != null && called.getEnclosingElement().toString().equals("java.util.Objects");
            if (objects && called.getSimpleName().contentEquals(truth ? "nonNull" : "isNull")) {
                notNull(call.getArguments().get(0));
            }
        }
    }

    private TypeMirror testedType(InstanceOfTree test) {
        Tree pattern = test.getPattern();
        if (pattern == null) {
            return type(test.getType());
        }
        return Modern.isRecordPattern(pattern) ? type(Modern.recordType(pattern))
                : pattern instanceof BindingPatternTree binding ? type(binding.getVariable()) : null;
    }

    /** {@code x} of {@code x.getClass()} and of {@code getClass()}, where it is this object. */
    private static ExpressionTree classOf(ExpressionTree tree) {
        if (bare(tree) instanceof MethodInvocationTree call && call.getArguments().isEmpty()) {
            ExpressionTree select = call.getMethodSelect();
            if (select instanceof IdentifierTree name && name.getName().contentEquals("getClass")) {
                return select;
            }
            if (select instanceof MemberSelectTree member && member.getIdentifier().contentEquals("getClass")) {
                return member.getExpression();
            }
        }
        return null;
    }

    private static boolean isNull(ExpressionTree tree) {
        return bare(tree).getKind() == Tree.Kind.NULL_LITERAL;
    }

    /** {@code line} of {@code (line = in.readLine())}. */
    private static ExpressionTree assigned(ExpressionTree tree) {
        ExpressionTree at = bare(tree);
        return at instanceof AssignmentTree assignment ? assignment.getVariable() : at;
    }

    private static boolean runsCode(Tree tree) {
        return Boolean.TRUE.equals(new TreeScanner<Boolean, Void>() {
            @Override
            public Boolean reduce(Boolean a, Boolean b) {
                return Boolean.TRUE.equals(a) || Boolean.TRUE.equals(b);
            }

            @Override
            public Boolean visitMethodInvocation(MethodInvocationTree call, Void unused) {
                return true;
            }

            @Override
            public Boolean visitNewClass(NewClassTree call, Void unused) {
                return true;
            }

            @Override
            public Boolean visitAssignment(AssignmentTree assignment, Void unused) {
                return true;
            }
        }.scan(tree, null));
    }

    // Uses.

    /** The code at {@code site} fails when the value is null; after it, it was not. */
    void needs(Tree site, ExpressionTree tree, Shapes.Shape shape) {
        if (shape == null || shape.node() == Graph.NONE) {
            return;
        }
        int node = nullAt.computeIfAbsent(site, s -> graph.node());
        graph.edge(shapes.wholeNode(shape), node, Graph.NULL);
        if (tree != null) {
            notNull(tree);
        }
    }

    /** Null is no use there, if the collection it goes to refuses it. */
    void refuses(Tree site, Shapes.Shape shape, Shapes.Shape collection) {
        if (shape.node() == Graph.NONE || collection.node() == Graph.NONE) {
            return;
        }
        Refused refused = refusedAt.computeIfAbsent(site, s -> new Refused(graph.node(), graph.node()));
        graph.edge(shapes.wholeNode(shape), refused.value(), Graph.NULL);
        graph.edge(shapes.wholeNode(collection), refused.collection(), Graph.REFUSES);
    }

    /** A boxed value goes where a primitive one is expected. */
    private void unbox(Tree site, ExpressionTree tree, Shapes.Shape shape) {
        if (shape != null && !shape.type().getKind().isPrimitive()) {
            needs(site, tree, shape);
        }
    }

    private void convert(Tree site, ExpressionTree tree, Shapes.Shape shape, TypeMirror wanted) {
        if (wanted != null && wanted.getKind().isPrimitive()) {
            unbox(site, tree, shape);
        }
    }

    /** The text of the value is used, with the texts of what it holds. */
    void text(Tree at, Shapes.Shape shape) {
        if (shape != null && !shape.type().getKind().isPrimitive() && !isString(shape.type())) {
            int node = graph.node();
            graph.edge(shapes.wholeNode(shape), node, Graph.SHOWN);
            showWhole(shape, node);
            sinks.add(new Sink(Graph.TEXT, node, unit, at));
            sinks.add(new Sink(Graph.ORDER, node, unit, at));
        }
    }

    /** The hash code itself is used, or becomes part of the one of the class around. */
    void hash(Tree at, Shapes.Shape shape) {
        if (shape == null || shape.type().getKind().isPrimitive()) {
            return;
        }
        int node = graph.node();
        graph.edge(shapes.wholeNode(shape), node, Graph.HASH);
        showWhole(shape, node);
        if (method != null && method.getSimpleName().contentEquals("hashCode") && method.getParameters().isEmpty()) {
            graph.edge(node, ownHash(open.peek().element), Graph.HASH);
        } else {
            sinks.add(new Sink(Graph.HASH, node, unit, at));
        }
    }

    private void showWhole(Shapes.Shape shape, int node) {
        for (Shapes.Shape arg : shape.args()) {
            graph.edge(shapes.wholeNode(arg), node, Graph.SHOWN);
            showWhole(arg, node);
        }
    }

    /** The order of the collection is used. */
    void order(Tree at, Shapes.Shape shape) {
        if (shape != null && shape.node() != Graph.NONE) {
            sinks.add(new Sink(Graph.ORDER, shape.node(), unit, at));
        }
    }

    /** The code of the program may have run. */
    void ranCode() {
        known.forgetFields();
    }

    /** The text of the value is made: that may run code of the program. */
    private boolean runsForText(Shapes.Shape shape) {
        if (shape == null || shape.type().getKind().isPrimitive() || isString(shape.type())) {
            return false;
        }
        ExecutableElement text = callbacks.method("java.lang.Object.toString");
        boolean own = project.isReplaced(text) || callbacks.runBy(text).stream().anyMatch(project::isReplaced);
        return own && (uses.isOpen(shape) || Arrays.stream(shape.args()).anyMatch(this::runsForText));
    }

    private int ownHash(TypeElement type) {
        return ownHash.computeIfAbsent(type, t -> graph.node());
    }

    // What is made.

    /** An object of a project type: whether its text and hash code are its own. */
    private void made(Shapes.Shape shape, Project.TypeInfo type) {
        String name = type.element.getSimpleName().isEmpty() ? type.name : project.erasedName(type.element.asType());
        TypeElement text = declares(type.element, "toString");
        if (text == null && type.isRecord()) {
            holds(type, shape.node(), Graph.TEXT | Graph.ORDER);
        } else if (text == null && !type.is(ElementKind.ENUM) && isPlain(type.element)) {
            graph.mark(shape.node(), Graph.TEXT, "toString of " + name);
        }
        TypeElement hash = declares(type.element, "hashCode");
        if (hash != null) {
            graph.edge(ownHash(hash), shape.node(), Graph.HASH);
        } else if (type.isRecord()) {
            holds(type, shape.node(), Graph.HASH);
        } else {
            graph.mark(shape.node(), Graph.HASH, (type.is(ElementKind.ENUM) ? "enum " : "hashCode of ") + name);
        }
    }

    private void holds(Project.TypeInfo record, int node, int marks) {
        for (VariableElement field : record.components()) {
            Shapes.Shape shape = declared(field);
            graph.shows(node, shapes.wholeNode(shape), marks);
            int inside = graph.node();
            showWhole(shape, inside);
            graph.shows(node, inside, marks);
        }
    }

    /** The project class that gives objects of {@code type} this method; null when none does. */
    private TypeElement declares(TypeElement type, String name) {
        for (Project.TypeInfo at = project.type(type); at != null; at = project.type(Project.element(at.element.getSuperclass()))) {
            for (Project.MethodInfo info : at.methods) {
                if (info.element.getSimpleName().contentEquals(name) && info.element.getParameters().isEmpty()) {
                    return at.element;
                }
            }
        }
        return null;
    }

    /** No class above it but Object: the text is the one of Object. */
    private boolean isPlain(TypeElement type) {
        TypeElement at = type;
        while (project.type(at) != null && at.getSuperclass().getKind() == TypeKind.DECLARED) {
            at = Project.element(at.getSuperclass());
        }
        return project.type(at) != null || at.getQualifiedName().contentEquals("java.lang.Object");
    }

    Shapes.Shape array(Shapes.Shape shape) {
        graph.mark(shape.node(), Graph.TEXT, "toString of an array");
        graph.mark(shape.node(), Graph.HASH, "hashCode of an array");
        return shape;
    }

    // Declarations.

    @Override
    public Shapes.Shape visitImport(ImportTree tree, Void unused) {
        return null;
    }

    @Override
    public Shapes.Shape visitAnnotation(AnnotationTree tree, Void unused) {
        return null;
    }

    @Override
    public Shapes.Shape visitClass(ClassTree tree, Void unused) {
        Project.TypeInfo type = project.type(element(tree));
        if (type == null) {
            return null;
        }
        Shapes.Shape outerReturned = returned;
        ExecutableElement outerMethod = method;
        open.push(type);
        scopes.add(type.element);
        startNull(type);
        for (Tree member : tree.getMembers()) {
            known.branch(() -> {
                known.forgetFields();
                scan(member, null);
            });
        }
        scopes.remove(type.element);
        open.pop();
        method = outerMethod;
        returned = outerReturned;
        return null;
    }

    /** These fields can be read before their class has set them. */
    void readEarly(Set<VariableElement> fields) {
        fields.stream().filter(f -> !f.asType().getKind().isPrimitive()).forEach(f -> graph.mark(declared(f).node(), Graph.NULL));
    }

    /** Fields are null until they are set. */
    private void startNull(Project.TypeInfo type) {
        Set<VariableElement> set = type.isInterface() ? Set.of() : construction.setFirst(type);
        for (Tree member : type.tree.getMembers()) {
            if (member instanceof VariableTree field) {
                VariableElement element = (VariableElement) element(field);
                boolean isStatic = element.getModifiers().contains(Modifier.STATIC);
                boolean never = isStatic ? field.getInitializer() == null && !element.getModifiers().contains(Modifier.FINAL)
                        : !set.contains(element);
                if (never) {
                    graph.mark(declared(element).node(), Graph.NULL);
                }
            }
        }
    }

    @Override
    public Shapes.Shape visitMethod(MethodTree tree, Void unused) {
        Project.MethodInfo info = project.method(element(tree));
        if (info == null || tree.getBody() == null) {
            return null;
        }
        method = info.element;
        scopes.add(info.element);
        returned = result(info.element);
        scan(tree.getBody(), null);
        if (info.owner.isRecord() && (project.isImplicit(info) || project.isCompact(info)) && info.isConstructor()) {
            List<VariableElement> fields = info.owner.components();
            for (int i = 0; i < fields.size(); i++) {
                shapes.flow(declared(info.element.getParameters().get(i)), declared(fields.get(i)));
            }
        }
        scopes.remove(info.element);
        method = null;
        returned = null;
        return null;
    }

    @Override
    public Shapes.Shape visitVariable(VariableTree tree, Void unused) {
        VariableElement variable = (VariableElement) element(tree);
        if (tree.getInitializer() != null) {
            Shapes.Shape value = scan(tree.getInitializer(), null);
            convert(tree, tree.getInitializer(), value, variable.asType());
            shapes.flow(value, declared(variable));
            if (!variable.getKind().isField()) {
                remember("v" + id(variable), variable, value);
            }
        }
        return null;
    }

    private void remember(String key, VariableElement variable, Shapes.Shape value) {
        known.forget(key);
        if (value != null && !variable.asType().getKind().isPrimitive()) {
            known.put(key, shapes.seenAs(value, declared(variable)));
        }
    }

    // Statements.

    @Override
    public Shapes.Shape visitIf(IfTree tree, Void unused) {
        scan(tree.getCondition(), null);
        unboxCondition(tree.getCondition());
        Known.End then = known.branch(() -> {
            narrow(tree.getCondition(), true);
            scan(tree.getThenStatement(), null);
        });
        Known.End otherwise = known.branch(() -> {
            narrow(tree.getCondition(), false);
            scan(tree.getElseStatement(), null);
        });
        known.join(then, otherwise);
        return null;
    }

    /** {@code if (done)} of a Boolean. */
    private void unboxCondition(ExpressionTree condition) {
        ExpressionTree at = bare(condition);
        TypeMirror type = type(at);
        if (type != null && !type.getKind().isPrimitive() && at instanceof IdentifierTree) {
            unbox(at, at, scan(at, null));
        }
    }

    @Override
    public Shapes.Shape visitWhileLoop(WhileLoopTree tree, Void unused) {
        Jump jump = enter(tree);
        scan(tree.getCondition(), null);
        Known.End body = known.branch(() -> {
            narrow(tree.getCondition(), true);
            scan(tree.getStatement(), null);
        });
        leave(jump, body, tree.getCondition());
        return null;
    }

    @Override
    public Shapes.Shape visitDoWhileLoop(DoWhileLoopTree tree, Void unused) {
        Jump jump = enter(tree);
        Known.End body = known.branch(() -> {
            scan(tree.getStatement(), null);
            scan(tree.getCondition(), null);
        });
        leave(jump, body, tree.getCondition());
        return null;
    }

    @Override
    public Shapes.Shape visitForLoop(ForLoopTree tree, Void unused) {
        scan(tree.getInitializer(), null);
        Jump jump = enter(tree);
        scan(tree.getCondition(), null);
        Known.End body = known.branch(() -> {
            if (tree.getCondition() != null) {
                narrow(tree.getCondition(), true);
            }
            scan(tree.getStatement(), null);
            scan(tree.getUpdate(), null);
        });
        leave(jump, body, tree.getCondition());
        return null;
    }

    @Override
    public Shapes.Shape visitEnhancedForLoop(EnhancedForLoopTree tree, Void unused) {
        Shapes.Shape over = scan(tree.getExpression(), null);
        needs(tree, tree.getExpression(), over);
        VariableElement variable = (VariableElement) element(tree.getVariable());
        Shapes.Shape item = uses.item(over);
        if (over.type().getKind() != TypeKind.ARRAY) {
            order(tree.getExpression(), over);
        }
        Jump jump = enter(tree);
        convert(tree, null, item, variable.asType());
        shapes.flow(item, declared(variable));
        Known.End body = known.branch(() -> {
            remember("v" + id(variable), variable, item);
            scan(tree.getStatement(), null);
        });
        leave(jump, body, null);
        return null;
    }

    /** What the loop sets is not known in it: it may come around. */
    private Jump enter(StatementTree loop) {
        Jump jump = new Jump(label);
        label = null;
        jumps.push(jump);
        for (Element variable : setIn(loop)) {
            known.forget("v" + id(variable));
        }
        known.forgetFields();
        return jump;
    }

    private void leave(Jump jump, Known.End body, ExpressionTree condition) {
        jumps.pop();
        known.forget(body);
        known.dead = false;
        if (!jump.left && condition != null) {
            if (bare(condition) instanceof LiteralTree literal && Boolean.TRUE.equals(literal.getValue())) {
                known.dead = true;
            } else {
                narrow(condition, false);
            }
        }
    }

    private Set<Element> setIn(Tree loop) {
        Set<Element> set = new HashSet<>();
        new TreeScanner<Void, Void>() {
            private void add(ExpressionTree target) {
                Element element = target instanceof IdentifierTree ? element(target) : null;
                if (element != null && !element.asType().getKind().isPrimitive()) {
                    set.add(element);
                }
            }

            @Override
            public Void visitAssignment(AssignmentTree tree, Void unused) {
                add(tree.getVariable());
                return super.visitAssignment(tree, null);
            }

            @Override
            public Void visitCompoundAssignment(CompoundAssignmentTree tree, Void unused) {
                add(tree.getVariable());
                return super.visitCompoundAssignment(tree, null);
            }
        }.scan(loop, null);
        return set;
    }

    @Override
    public Shapes.Shape visitLabeledStatement(LabeledStatementTree tree, Void unused) {
        label = tree.getLabel().toString();
        if (tree.getStatement() instanceof BlockTree) {
            Jump jump = new Jump(label);
            label = null;
            jumps.push(jump);
            Known.End body = known.branch(() -> scan(tree.getStatement(), null));
            leave(jump, body, null);
            known.dead = body.dead() && !jump.left;
        } else {
            scan(tree.getStatement(), null);
        }
        label = null;
        return null;
    }

    @Override
    public Shapes.Shape visitBreak(BreakTree tree, Void unused) {
        for (Jump jump : jumps) {
            if (tree.getLabel() == null || tree.getLabel().contentEquals(jump.label == null ? "" : jump.label)) {
                jump.left = true;
                break;
            }
        }
        known.dead = true;
        return null;
    }

    @Override
    public Shapes.Shape visitContinue(ContinueTree tree, Void unused) {
        known.dead = true;
        return null;
    }

    @Override
    public Shapes.Shape visitReturn(ReturnTree tree, Void unused) {
        if (tree.getExpression() != null) {
            gives(tree, tree.getExpression(), scan(tree.getExpression(), null), returned);
        }
        known.dead = true;
        return null;
    }

    private void gives(Tree site, ExpressionTree tree, Shapes.Shape value, Shapes.Shape target) {
        if (target != null) {
            convert(site, tree, value, target.type());
            shapes.flow(value, target);
        }
    }

    @Override
    public Shapes.Shape visitThrow(ThrowTree tree, Void unused) {
        needs(tree, tree.getExpression(), scan(tree.getExpression(), null));
        known.dead = true;
        return null;
    }

    @Override
    public Shapes.Shape visitAssert(AssertTree tree, Void unused) {
        return null;
    }

    @Override
    public Shapes.Shape visitTry(TryTree tree, Void unused) {
        List<Known.End> ends = new ArrayList<>();
        ends.add(known.branch(() -> {
            scan(tree.getResources(), null);
            scan(tree.getBlock(), null);
            for (Tree resource : tree.getResources()) {
                TypeElement closed = Project.element(resource instanceof VariableTree variable ? element(variable).asType() : type(resource));
                if (closed == null || project.isOpen(closed)) {
                    ranCode();
                }
            }
        }));
        for (CatchTree clause : tree.getCatches()) {
            ends.add(known.branch(() -> {
                known.forget(ends.get(0));
                scan(clause.getBlock(), null);
            }));
        }
        boolean dead = ends.stream().allMatch(Known.End::dead);
        known.join(ends.toArray(Known.End[]::new));
        if (tree.getFinallyBlock() != null) {
            known.dead = false;
            ends.forEach(known::forget);
            scan(tree.getFinallyBlock(), null);
            known.dead |= dead;
        }
        return null;
    }

    @Override
    public Shapes.Shape visitSwitch(SwitchTree tree, Void unused) {
        cases(tree, tree.getExpression(), tree.getCases());
        return null;
    }

    @Override
    public Shapes.Shape visitSwitchExpression(SwitchExpressionTree tree, Void unused) {
        Shapes.Shape outer = yielded;
        Shapes.Shape mine = shapes.fresh(type(tree));
        yielded = mine;
        cases(tree, tree.getExpression(), tree.getCases());
        yielded = outer;
        known.dead = false;
        return mine;
    }

    private void cases(Tree tree, ExpressionTree selector, List<? extends CaseTree> cases) {
        Shapes.Shape value = scan(selector, null);
        boolean takesNull = cases.stream().anyMatch(c -> c.getExpressions().stream().anyMatch(Flow::isNull));
        if (!takesNull) {
            needs(tree, selector, value);
        }
        Shapes.Shape matched = value.at(graph.withoutNull(value.node()));
        Jump jump = new Jump(label);
        label = null;
        jumps.push(jump);
        Set<String> before = new HashSet<>();
        for (CaseTree each : cases) {
            Known.End end = known.branch(() -> {
                // The case before may run on into this one.
                before.forEach(known::forget);
                Modern.patterns(each).forEach(p -> matches(p, matched));
                ExpressionTree guard = Modern.guard(each);
                if (guard != null) {
                    scan(guard, null);
                    narrow(guard, true);
                }
                if (each.getBody() instanceof ExpressionTree result) {
                    gives(each, result, scan(result, null), yielded);
                } else if (each.getBody() != null) {
                    scan(each.getBody(), null);
                } else {
                    scan(each.getStatements(), null);
                }
            });
            before.addAll(end.touched().keySet());
        }
        jumps.pop();
        before.forEach(known::forget);
    }

    @Override
    public Shapes.Shape visitYield(YieldTree tree, Void unused) {
        gives(tree, tree.getValue(), scan(tree.getValue(), null), yielded);
        known.dead = true;
        return null;
    }

    /** Binds the names of a pattern to the parts of the value it matched. */
    private void matches(Tree pattern, Shapes.Shape value) {
        if (pattern instanceof BindingPatternTree binding) {
            VariableElement variable = (VariableElement) element(binding.getVariable());
            shapes.flow(value, declared(variable));
        } else if (Modern.isRecordPattern(pattern)) {
            Project.TypeInfo record = project.type(Project.element(type(Modern.recordType(pattern))));
            List<Tree> parts = Modern.components(pattern);
            Shapes.Shape whole = record == null ? null : shapes.asSuper(value, record.element);
            if (record != null && whole == null) {
                whole = shapes.fresh(type(Modern.recordType(pattern)));
                shapes.flow(value, whole);
            }
            for (int i = 0; i < parts.size() && record != null; i++) {
                matches(parts.get(i), shapes.read(declared(record.components().get(i)), shapes.env(record.element, whole)));
            }
        } else {
            new TreeScanner<Void, Void>() {
                @Override
                public Void visitVariable(VariableTree tree, Void unused) {
                    shapes.unsure(declared((VariableElement) element(tree)));
                    return null;
                }
            }.scan(pattern, null);
        }
    }

    // Expressions.

    @Override
    public Shapes.Shape visitParenthesized(ParenthesizedTree tree, Void unused) {
        return scan(tree.getExpression(), null);
    }

    @Override
    public Shapes.Shape visitLiteral(LiteralTree tree, Void unused) {
        return tree.getKind() == Tree.Kind.NULL_LITERAL ? shapes.none(type(tree)) : shapes.fresh(type(tree)).at(Graph.NONE);
    }

    @Override
    public Shapes.Shape visitIdentifier(IdentifierTree tree, Void unused) {
        if (isSelf(tree)) {
            return open.isEmpty() ? null : self(open.peek().element);
        }
        return element(tree) instanceof VariableElement variable ? shapes.retype(variable(tree, variable, null), type(tree)) : null;
    }

    private Shapes.Shape variable(ExpressionTree tree, VariableElement variable, Shapes.Env env) {
        if (!project.isProject(variable)) {
            Shapes.Shape shape = variable.getKind() == ElementKind.ENUM_CONSTANT ? declared(variable) : shapes.fresh(type(tree));
            if (variable.getSimpleName().contentEquals("CASE_INSENSITIVE_ORDER")) {
                graph.mark(shape.node(), Graph.REFUSES);
            }
            return shape;
        }
        if (variable.getKind().isField() && variable.getModifiers().contains(Modifier.STATIC)) {
            starts(Project.owner(variable));
        }
        Shapes.Env used = env != null || !variable.getKind().isField() ? env : inherited(Project.owner(variable));
        return known(tree, shapes.read(declared(variable), used));
    }

    /** The first use of a class runs its static initialisation. */
    private void starts(TypeElement used) {
        if (open.stream().noneMatch(t -> t.element == used) && !statics.isPlain(project.type(used))) {
            ranCode();
        }
    }

    /** What the type parameters of a class above stand for in the code of this one. */
    private Shapes.Env inherited(TypeElement owner) {
        if (shapes.parameters(owner).isEmpty() || scopes.contains(owner)) {
            return null;
        }
        for (Project.TypeInfo type : open) {
            Shapes.Shape above = shapes.asSuper(self(type.element), owner);
            if (above != null) {
                return shapes.env(owner, above);
            }
        }
        return null;
    }

    @Override
    public Shapes.Shape visitMemberSelect(MemberSelectTree tree, Void unused) {
        if (!(element(tree) instanceof VariableElement variable)) {
            return null;
        }
        if (tree.getIdentifier().contentEquals("this")) {
            return self(Project.element(type(tree)));
        }
        if (isTypeName(tree.getExpression())) {
            return tree.getIdentifier().contentEquals("class") ? null : variable(tree, variable, null);
        }
        Shapes.Shape on = scan(tree.getExpression(), null);
        if (variable.getModifiers().contains(Modifier.STATIC)) {
            return variable(tree, variable, null);
        }
        needs(tree, tree.getExpression(), on);
        if (type(tree.getExpression()).getKind() == TypeKind.ARRAY) {
            return shapes.fresh(type(tree));
        }
        // Of a Top<?> the next.next is a T too: by its bound that is a Top, which the first ? does not say.
        return shapes.retype(variable(tree, variable, envOf(on, (TypeElement) variable.getEnclosingElement())), type(tree));
    }

    private boolean isTypeName(ExpressionTree tree) {
        Element named = tree instanceof IdentifierTree || tree instanceof MemberSelectTree ? element(tree) : null;
        return named != null && !(named instanceof VariableElement);
    }

    Shapes.Env envOf(Shapes.Shape on, TypeElement owner) {
        Shapes.Shape above = on == null || shapes.parameters(owner).isEmpty() ? null : shapes.asSuper(on, owner);
        return above == null ? null : shapes.env(owner, above);
    }

    @Override
    public Shapes.Shape visitAssignment(AssignmentTree tree, Void unused) {
        ExpressionTree target = bare(tree.getVariable());
        Shapes.Shape place = place(target);
        Shapes.Shape value = scan(tree.getExpression(), null);
        convert(tree, tree.getExpression(), value, type(target));
        shapes.flow(value, place);
        remember(target, value, place);
        return value == null ? place : value;
    }

    /** Where a value assigned to {@code target} goes. */
    private Shapes.Shape place(ExpressionTree target) {
        if (target instanceof ArrayAccessTree access) {
            return element(access);
        }
        if (!(element(target) instanceof VariableElement variable)) {
            return null;
        }
        Shapes.Env env = null;
        if (target instanceof MemberSelectTree select && !isTypeName(select.getExpression())) {
            Shapes.Shape on = scan(select.getExpression(), null);
            needs(target, select.getExpression(), on);
            env = envOf(on, (TypeElement) variable.getEnclosingElement());
        } else if (variable.getKind().isField()) {
            env = inherited((TypeElement) variable.getEnclosingElement());
        }
        return shapes.write(declared(variable), env);
    }

    private void remember(ExpressionTree target, Shapes.Shape value, Shapes.Shape place) {
        String key = key(target);
        if (element(target) instanceof VariableElement variable && variable.getKind().isField()) {
            known.forgetFields();
        } else if (key != null) {
            known.forget(key);
        }
        if (key != null && value != null && !value.type().getKind().isPrimitive()) {
            known.put(key, shapes.seenAs(value, place));
        }
    }

    @Override
    public Shapes.Shape visitCompoundAssignment(CompoundAssignmentTree tree, Void unused) {
        ExpressionTree target = bare(tree.getVariable());
        Shapes.Shape now = scan(target, null);
        Shapes.Shape value = scan(tree.getExpression(), null);
        if (isString(type(target))) {
            text(tree.getExpression(), value);
            if (runsForText(value)) {
                ranCode();
            }
            Shapes.Shape made = shapes.fresh(type(target)).at(Graph.NONE);
            remember(target, made, now);
            return made;
        }
        unbox(tree, target, now);
        unbox(tree, tree.getExpression(), value);
        return shapes.fresh(type(tree)).at(Graph.NONE);
    }

    @Override
    public Shapes.Shape visitUnary(UnaryTree tree, Void unused) {
        unbox(tree, tree.getExpression(), scan(tree.getExpression(), null));
        return shapes.fresh(type(tree)).at(Graph.NONE);
    }

    @Override
    public Shapes.Shape visitBinary(BinaryTree tree, Void unused) {
        Shapes.Shape left = scan(tree.getLeftOperand(), null);
        if (tree.getKind() == Tree.Kind.CONDITIONAL_AND || tree.getKind() == Tree.Kind.CONDITIONAL_OR) {
            Known.End right = known.branch(() -> {
                narrow(tree.getLeftOperand(), tree.getKind() == Tree.Kind.CONDITIONAL_AND);
                scan(tree.getRightOperand(), null);
            });
            known.join(right, new Known.End(Map.of(), false));
            return shapes.fresh(type(tree));
        }
        Shapes.Shape right = scan(tree.getRightOperand(), null);
        if (isString(type(tree))) {
            text(tree.getLeftOperand(), left);
            text(tree.getRightOperand(), right);
            if (runsForText(left) || runsForText(right)) {
                ranCode();
            }
        } else if (type(tree.getLeftOperand()).getKind().isPrimitive() || type(tree.getRightOperand()).getKind().isPrimitive()
                || tree.getKind() != Tree.Kind.EQUAL_TO && tree.getKind() != Tree.Kind.NOT_EQUAL_TO) {
            unbox(tree, tree.getLeftOperand(), left);
            unbox(tree, tree.getRightOperand(), right);
        }
        return shapes.fresh(type(tree)).at(Graph.NONE);
    }

    @Override
    public Shapes.Shape visitConditionalExpression(ConditionalExpressionTree tree, Void unused) {
        scan(tree.getCondition(), null);
        Shapes.Shape both = shapes.fresh(type(tree));
        Known.End yes = known.branch(() -> {
            narrow(tree.getCondition(), true);
            gives(tree, tree.getTrueExpression(), scan(tree.getTrueExpression(), null), both);
        });
        Known.End no = known.branch(() -> {
            narrow(tree.getCondition(), false);
            gives(tree, tree.getFalseExpression(), scan(tree.getFalseExpression(), null), both);
        });
        known.join(yes, no);
        return both;
    }

    @Override
    public Shapes.Shape visitInstanceOf(InstanceOfTree tree, Void unused) {
        Shapes.Shape value = scan(tree.getExpression(), null);
        if (tree.getPattern() != null) {
            matches(tree.getPattern(), value.at(graph.withoutNull(value.node())));
        }
        return shapes.fresh(type(tree));
    }

    @Override
    public Shapes.Shape visitTypeCast(TypeCastTree tree, Void unused) {
        Shapes.Shape value = scan(tree.getExpression(), null);
        TypeMirror wanted = type(tree);
        convert(tree, tree.getExpression(), value, wanted);
        if (wanted.getKind().isPrimitive()) {
            return shapes.fresh(wanted);
        }
        TypeMirror erased = project.types.erasure(wanted);
        String key = key(tree.getExpression());
        boolean safe = value.type().getKind().isPrimitive() || value.type().getKind() == TypeKind.NULL
                || project.types.isSubtype(project.types.erasure(shapes.core(value.type())), erased)
                || key != null && known.get(key + "@" + erased) != null;
        if (!safe) {
            castMayFail.add(tree);
        }
        Shapes.Shape cast = shapes.fresh(wanted);
        shapes.flow(value, cast);
        return cast;
    }

    @Override
    public Shapes.Shape visitArrayAccess(ArrayAccessTree tree, Void unused) {
        return shapes.retype(element(tree), type(tree));
    }

    private Shapes.Shape element(ArrayAccessTree tree) {
        Shapes.Shape array = scan(tree.getExpression(), null);
        needs(tree, tree.getExpression(), array);
        unbox(tree, tree.getIndex(), scan(tree.getIndex(), null));
        return array.element();
    }

    @Override
    public Shapes.Shape visitNewArray(NewArrayTree tree, Void unused) {
        Shapes.Shape made = array(shapes.fresh(type(tree)));
        if (tree.getInitializers() != null) {
            for (ExpressionTree each : tree.getInitializers()) {
                gives(each, each, scan(each, null), made.element());
            }
            return made;
        }
        Shapes.Shape at = made;
        ExpressionTree last = null;
        for (ExpressionTree dimension : tree.getDimensions()) {
            unbox(tree, dimension, scan(dimension, null));
            at = last == null ? at : array(at.element());
            last = dimension;
        }
        boolean empty = last instanceof LiteralTree length && Integer.valueOf(0).equals(length.getValue());
        if (!empty) {
            graph.mark(at.element().node(), Graph.NULL);
        }
        return made;
    }

    // Calls.

    @Override
    public Shapes.Shape visitMethodInvocation(MethodInvocationTree tree, Void unused) {
        ExecutableElement called = (ExecutableElement) element(tree);
        ExpressionTree select = tree.getMethodSelect();
        ExpressionTree on = select instanceof MemberSelectTree member && !isTypeName(member.getExpression()) ? member.getExpression() : null;
        Shapes.Shape receiver = on == null ? null : scan(on, null);
        List<Shapes.Shape> args = new ArrayList<>();
        for (ExpressionTree arg : tree.getArguments()) {
            args.add(scan(arg, null));
        }
        boolean isStatic = called.getModifiers().contains(Modifier.STATIC);
        if (on != null && !isStatic) {
            needs(tree, on, receiver);
        }
        if (on != null && Construction.constructor(tree) != null) {
            // outer.super(..) runs on this object, and outer is the one around it.
            TypeElement above = (TypeElement) called.getEnclosingElement();
            isInside(shapes.asSuper(self(open.peek().element), above), above, receiver);
            receiver = null;
        }
        Shapes.Env env = methodEnv(called, type(select), args, isStatic ? null
                : receiver != null ? envOf(receiver, (TypeElement) called.getEnclosingElement())
                : inherited((TypeElement) called.getEnclosingElement()));
        // The compiler's lists are linked: a place in one takes as long as it is far.
        Shapes.Shape result = invoke(called, receiver, args, new ArrayList<>(tree.getArguments()), env, tree);
        if (called.getSimpleName().contentEquals("exit") && called.getEnclosingElement().toString().equals("java.lang.System")) {
            known.dead = true;
        }
        return result == null ? null : known(tree, shapes.retype(result, type(tree)));
    }

    /** What the type parameters of a method stand for in one call, after those of its class: as the compiler has it, or as the arguments say. */
    private Shapes.Env methodEnv(ExecutableElement called, TypeMirror used, List<Shapes.Shape> given, Shapes.Env ofClass) {
        List<? extends TypeParameterElement> params = called.getTypeParameters();
        if (params.isEmpty()) {
            return ofClass;
        }
        Map<Element, TypeMirror> bound = new HashMap<>();
        if (used instanceof ExecutableType actual) {
            bind(called.getReturnType(), actual.getReturnType(), bound);
            for (int i = 0; i < called.getParameters().size(); i++) {
                bind(called.getParameters().get(i).asType(), actual.getParameterTypes().get(i), bound);
            }
        }
        for (int i = 0; used == null && i < Math.min(given.size(), called.getParameters().size()); i++) {
            bind(called.getParameters().get(i).asType(), given.get(i), bound);
        }
        Shapes.Shape[] args = new Shapes.Shape[params.size()];
        // JDK 17 leaves the U of the inner call of nullsFirst(comparing(P::nick)) as
        // it is. It is no type of the program, and all calls would have its values.
        boolean own = project.isProject(called);
        for (int i = 0; i < args.length; i++) {
            TypeMirror type = bound.get(params.get(i));
            boolean known = type != null && (own || !(type instanceof TypeVariable left && params.contains(left.asElement())));
            args[i] = known ? shapes.fresh(type) : own ? null : shapes.fresh(project.named("java.lang.Object").asType());
        }
        Shapes.Env env = new Shapes.Env(params, args, args.length, ofClass);
        for (int i = 0; i < args.length; i++) {
            bounded(i, env);
        }
        shapes.stands(env);
        return env;
    }

    /** {@code <A extends List<String>, B extends A> void add(B all)}: no argument says what A is, but its bound does. */
    private void bounded(int i, Shapes.Env env) {
        if (env.args()[i] == null) {
            TypeMirror bound = env.params().get(i).getBounds().get(0);
            if (bound instanceof TypeVariable other && env.params().contains(other.asElement())) {
                bounded(env.params().indexOf(other.asElement()), env);
            }
            env.args()[i] = shapes.substitute(bound, env);
        }
    }

    private void bind(TypeMirror formal, TypeMirror actual, Map<Element, TypeMirror> bound) {
        TypeMirror wanted = shapes.core(formal);
        TypeMirror given = shapes.core(actual);
        if (wanted.getKind() == TypeKind.TYPEVAR) {
            bound.putIfAbsent(((TypeVariable) wanted).asElement(), given);
        } else if (wanted instanceof ArrayType a && given instanceof ArrayType b) {
            bind(a.getComponentType(), b.getComponentType(), bound);
        } else if (wanted.getKind() == TypeKind.DECLARED && given.getKind() == TypeKind.DECLARED) {
            List<? extends TypeMirror> a = Shapes.arguments((DeclaredType) wanted);
            List<? extends TypeMirror> b = Shapes.arguments((DeclaredType) given);
            for (int i = 0; i < Math.min(a.size(), b.size()); i++) {
                bind(a.get(i), b.get(i), bound);
            }
        }
    }

    private void bind(TypeMirror formal, Shapes.Shape given, Map<Element, TypeMirror> bound) {
        TypeMirror wanted = shapes.core(formal);
        TypeMirror type = given == null ? null : shapes.core(given.type());
        if (type == null || type.getKind() == TypeKind.NULL) {
            return;
        }
        if (wanted.getKind() == TypeKind.TYPEVAR) {
            bound.putIfAbsent(((TypeVariable) wanted).asElement(),
                    type.getKind().isPrimitive() ? project.types.boxedClass((PrimitiveType) type).asType() : type);
        } else if (wanted instanceof ArrayType array && type.getKind() == TypeKind.ARRAY) {
            bind(array.getComponentType(), given.element(), bound);
        } else if (wanted.getKind() == TypeKind.DECLARED) {
            List<? extends TypeMirror> args = Shapes.arguments((DeclaredType) wanted);
            Shapes.Shape above = args.isEmpty() ? null : shapes.asSuper(given, Project.element(wanted));
            for (int i = 0; above != null && i < Math.min(args.size(), above.args().length); i++) {
                bind(args.get(i), above.args()[i], bound);
            }
        }
    }

    /** One call: its arguments go to the parameters, its result comes back. */
    private Shapes.Shape invoke(ExecutableElement called, Shapes.Shape receiver, List<Shapes.Shape> args,
            List<? extends ExpressionTree> trees, Shapes.Env env, Tree site) {
        if (!project.isProject(called)) {
            return uses.invoke(called, receiver, args, trees, env, site);
        }
        pass(called, args, trees, env, site, param -> shapes.write(declared(param), env));
        known.forgetFields();
        if (!project.method(called).isAdded()) {
            shown(called, receiver, site);
            return called.getKind() == ElementKind.CONSTRUCTOR ? null : shapes.read(result(called), env);
        }
        if (called.getSimpleName().contentEquals("valueOf") && args.size() == 1) {
            needs(site, null, args.get(0));
        }
        return added(called, receiver, env, site);
    }

    /** The program's own toString or hashCode is called, of an object that may have none. */
    private void shown(ExecutableElement called, Shapes.Shape receiver, Tree site) {
        if (!called.getParameters().isEmpty() || open.isEmpty()) {
            return;
        }
        Shapes.Shape on = receiver != null ? receiver : self(open.peek().element);
        if (called.getSimpleName().contentEquals("toString")) {
            text(site, on);
        } else if (called.getSimpleName().contentEquals("hashCode")) {
            hash(site, on);
        }
    }

    /** A method Java adds to a record or an enum. */
    private Shapes.Shape added(ExecutableElement called, Shapes.Shape receiver, Shapes.Env env, Tree site) {
        String name = called.getSimpleName().toString();
        Project.TypeInfo owner = project.type(called.getEnclosingElement());
        if (owner.is(ElementKind.ENUM)) {
            Shapes.Shape shape = shapes.fresh(called.getReturnType());
            graph.mark((name.equals("values") ? array(shape).element() : shape).node(), Graph.HASH, "enum " + owner.name);
            return shape;
        }
        Shapes.Shape on = receiver != null ? receiver : self(owner.element);
        if (name.equals("toString")) {
            text(site, on);
        } else if (name.equals("hashCode")) {
            hash(site, on);
        }
        VariableElement field = owner.component(project.method(called));
        return field != null ? shapes.read(declared(field), env) : shapes.fresh(called.getReturnType());
    }

    /** Gives the arguments of a call to its parameters. */
    void pass(ExecutableElement called, List<Shapes.Shape> args, List<? extends ExpressionTree> trees, Shapes.Env env, Tree site,
            Function<VariableElement, Shapes.Shape> place) {
        List<? extends VariableElement> params = called.getParameters();
        for (int i = 0; i < args.size() && !params.isEmpty(); i++) {
            VariableElement param = params.get(Math.min(i, params.size() - 1));
            Shapes.Shape target = place.apply(param);
            if (called.isVarArgs() && i >= params.size() - 1 && !isWholeArray(args, params, i)) {
                target = target.element();
            }
            convert(site, trees == null ? null : trees.get(i), args.get(i), target.type());
            shapes.flow(args.get(i), target);
        }
    }

    /** An array given for the variable arguments itself. */
    boolean isWholeArray(List<Shapes.Shape> args, List<? extends VariableElement> params, int i) {
        return args.size() == params.size() && args.get(i) != null && (args.get(i).type().getKind() == TypeKind.NULL
                || project.types.isAssignable(project.types.erasure(shapes.core(args.get(i).type())),
                        project.types.erasure(params.get(i).asType())));
    }

    @Override
    public Shapes.Shape visitNewClass(NewClassTree tree, Void unused) {
        Shapes.Shape around = scan(tree.getEnclosingExpression(), null);
        if (around != null) {
            needs(tree, tree.getEnclosingExpression(), around);
        }
        List<Shapes.Shape> args = new ArrayList<>();
        List<ExpressionTree> trees = new ArrayList<>(tree.getArguments());
        for (ExpressionTree arg : trees) {
            args.add(scan(arg, null));
        }
        ExecutableElement constructor = (ExecutableElement) element(tree);
        Shapes.Shape made = shapes.fresh(type(tree));
        TypeElement type = shapes.element(made);
        isInside(made, type, around);
        if (tree.getClassBody() != null) {
            if (around != null) {
                args.add(0, around);
                trees.add(0, tree.getEnclosingExpression());
            }
            // The class has a constructor of its own, whose code gives all of them to the one above.
            pass(constructor, args, trees, null, tree, this::declared);
            known.forgetFields();
            scan(tree.getClassBody(), null);
            made(made, project.type(type));
            return made;
        }
        Shapes.Env env = shapes.env(type, made);
        if (project.type(type) == null) {
            uses.construct(constructor, args, trees, env, tree, made);
            return made;
        }
        Shapes.Env all = methodEnv(constructor, null, args, env);
        pass(constructor, args, trees, all, tree, param -> shapes.write(declared(param), all));
        known.forgetFields();
        made(made, project.type(type));
        return made;
    }

    /** An object of an inner class has the type arguments of the one around it. */
    private void isInside(Shapes.Shape made, TypeElement type, Shapes.Shape around) {
        int own = type.getTypeParameters().size();
        if (made.args().length <= own || !(((DeclaredType) type.asType()).getEnclosingType() instanceof DeclaredType outer)) {
            return;
        }
        TypeElement of = (TypeElement) outer.asElement();
        Shapes.Shape above = around == null ? null : shapes.asSuper(around, of);
        for (Project.TypeInfo at : around == null && !scopes.contains(of) ? open : List.<Project.TypeInfo>of()) {
            above = above != null ? above : shapes.asSuper(self(at.element), of);
        }
        for (int i = 0; above != null && i < Math.min(above.args().length, made.args().length - own); i++) {
            shapes.unify(made.args()[own + i], above.args()[i]);
        }
    }

    // Functions as values.

    /** A function value: its parameters and its result in one use of the interface. */
    private record Value(ExecutableElement asked, Shapes.Env env, Shapes.Shape shape) {}

    private Value function(Tree tree) {
        Shapes.Shape shape = shapes.fresh(type(tree));
        graph.mark(shape.node(), Graph.TEXT, "toString of a lambda");
        graph.mark(shape.node(), Graph.HASH, "hashCode of a lambda");
        TypeElement type = shapes.element(shape);
        ExecutableElement asked = type == null ? null : project.functionalMethod(type);
        return asked == null ? null : new Value(asked, envOf(shape, (TypeElement) asked.getEnclosingElement()), shape);
    }

    private Shapes.Shape param(Value function, int i) {
        VariableElement param = function.asked().getParameters().get(i);
        return project.isProject(param) ? shapes.read(declared(param), function.env()) : shapes.substitute(param.asType(), function.env());
    }

    private Shapes.Shape result(Value function) {
        return project.isProject(function.asked()) ? shapes.write(result(function.asked()), function.env())
                : shapes.substitute(function.asked().getReturnType(), function.env());
    }

    @Override
    public Shapes.Shape visitLambdaExpression(LambdaExpressionTree tree, Void unused) {
        Value function = function(tree);
        if (function == null) {
            return shapes.unsure(shapes.fresh(type(tree)));
        }
        for (int i = 0; i < tree.getParameters().size(); i++) {
            shapes.flow(param(function, i), declared((VariableElement) element(tree.getParameters().get(i))));
        }
        Shapes.Shape outer = returned;
        Shapes.Shape outerYield = yielded;
        returned = result(function);
        known.branch(() -> {
            known.forgetFields();
            if (tree.getBody() instanceof ExpressionTree body) {
                Shapes.Shape value = scan(body, null);
                if (returned.type().getKind() != TypeKind.VOID) {
                    gives(tree, body, value, returned);
                }
            } else {
                scan(tree.getBody(), null);
            }
        });
        returned = outer;
        yielded = outerYield;
        return function.shape();
    }

    @Override
    public Shapes.Shape visitMemberReference(MemberReferenceTree tree, Void unused) {
        ExpressionTree on = tree.getQualifierExpression();
        boolean onType = isTypeName(on) || on instanceof ParameterizedTypeTree || on instanceof ArrayTypeTree || on instanceof AnnotatedTypeTree;
        Shapes.Shape receiver = onType ? null : scan(on, null);
        Value function = function(tree);
        if (function == null) {
            return shapes.unsure(shapes.fresh(type(tree)));
        }
        List<Shapes.Shape> args = new ArrayList<>();
        for (int i = 0; i < function.asked().getParameters().size(); i++) {
            args.add(param(function, i));
        }
        Shapes.Shape value = refer(tree, receiver, args, function);
        gives(tree, null, value, result(function));
        return function.shape();
    }

    private Shapes.Shape refer(MemberReferenceTree tree, Shapes.Shape receiver, List<Shapes.Shape> args, Value function) {
        ExecutableElement called = element(tree) instanceof ExecutableElement found ? found : null;
        if (tree.getMode() == MemberReferenceTree.ReferenceMode.NEW) {
            Shapes.Shape made = shapes.fresh(result(function).type().getKind() == TypeKind.VOID || called == null
                    ? type(tree.getQualifierExpression()) : madeType(tree, function));
            TypeElement type = shapes.element(made);
            if (called == null || type == null) {
                array(made);
                graph.mark(made.args().length > 0 ? made.element().node() : Graph.NONE, Graph.NULL);
                return made;
            }
            Shapes.Env env = shapes.env(type, made);
            if (project.type(type) == null) {
                uses.construct(called, args, null, env, tree, made);
            } else {
                Shapes.Env all = methodEnv(called, null, args, env);
                pass(called, args, null, all, tree, param -> shapes.write(declared(param), all));
                made(made, project.type(type));
            }
            return made;
        }
        boolean isStatic = called.getModifiers().contains(Modifier.STATIC);
        Shapes.Shape on = receiver;
        List<Shapes.Shape> rest = args;
        if (!isStatic && on == null) {
            on = args.get(0);
            rest = args.subList(1, args.size());
        }
        if (!isStatic) {
            needs(tree, receiver == null ? null : tree.getQualifierExpression(), on);
        }
        Shapes.Env env = methodEnv(called, null, rest, isStatic ? null : envOf(on, (TypeElement) called.getEnclosingElement()));
        return invoke(called, on, rest, null, env, tree);
    }

    /** {@code ArrayList::new}: the arguments are those the function is to give. */
    private TypeMirror madeType(MemberReferenceTree tree, Value function) {
        TypeMirror named = type(tree.getQualifierExpression());
        TypeElement element = Project.element(named);
        if (element == null || element.getTypeParameters().isEmpty() || !((DeclaredType) named).getTypeArguments().isEmpty()) {
            return named;
        }
        Shapes.Shape self = shapes.fresh(element.asType());
        TypeElement wanted = shapes.element(result(function));
        Shapes.Shape above = wanted == null ? null : shapes.asSuper(self, wanted);
        Map<Element, TypeMirror> bound = new HashMap<>();
        if (above != null) {
            bind(above.type(), shapes.core(result(function).type()), bound);
            for (int i = 0; i < above.args().length; i++) {
                bind(above.args()[i].type(), result(function).args()[i].type(), bound);
            }
        }
        TypeMirror[] args = element.getTypeParameters().stream()
                .map(p -> bound.getOrDefault(p, project.named("java.lang.Object").asType())).toArray(TypeMirror[]::new);
        return project.types.getDeclaredType(element, args);
    }
}
