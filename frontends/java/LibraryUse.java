import com.sun.source.tree.ArrayAccessTree;
import com.sun.source.tree.AssignmentTree;
import com.sun.source.tree.BlockTree;
import com.sun.source.tree.ClassTree;
import com.sun.source.tree.CompoundAssignmentTree;
import com.sun.source.tree.ExpressionStatementTree;
import com.sun.source.tree.ExpressionTree;
import com.sun.source.tree.LambdaExpressionTree;
import com.sun.source.tree.LiteralTree;
import com.sun.source.tree.MemberReferenceTree;
import com.sun.source.tree.MemberSelectTree;
import com.sun.source.tree.MethodInvocationTree;
import com.sun.source.tree.NewArrayTree;
import com.sun.source.tree.ParenthesizedTree;
import com.sun.source.tree.StatementTree;
import com.sun.source.tree.Tree;
import com.sun.source.tree.UnaryTree;
import com.sun.source.tree.VariableTree;
import com.sun.source.util.TreePath;
import com.sun.source.util.TreeScanner;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.HashSet;
import java.util.IdentityHashMap;
import java.util.List;
import java.util.Map;
import java.util.Set;
import javax.lang.model.element.Element;
import javax.lang.model.element.ElementKind;
import javax.lang.model.element.ExecutableElement;
import javax.lang.model.element.Modifier;
import javax.lang.model.element.TypeElement;
import javax.lang.model.element.VariableElement;
import javax.lang.model.type.ArrayType;
import javax.lang.model.type.TypeKind;
import javax.lang.model.type.TypeMirror;
import javax.lang.model.util.ElementFilter;

/**
 * What a call into the JDK does with the values it gets, by the words of
 * {@link LibraryTable}: which results can be null, which collections have an
 * order that differs from run to run, and which uses would show it.
 */
final class LibraryUse {
    /** Uses of a collection that its order has no part in. */
    private static final Set<String> ORDER_FREE = Set.of("size", "isEmpty", "contains", "containsKey", "containsValue", "containsAll",
            "get", "getOrDefault", "put", "putAll", "putIfAbsent", "add", "addAll", "remove", "removeAll", "retainAll", "clear",
            "merge", "compute", "computeIfAbsent", "computeIfPresent", "replace", "equals", "hashCode", "sort", "close");
    /** Parts of a collection: they have its order. */
    private static final Set<String> VIEWS = Set.of("keySet", "values", "entrySet", "stream");
    /** Parts and turned views of a collection: they fail as it does. */
    private static final Set<String> PARTS = Set.of("keySet", "values", "entrySet", "subList", "reversed", "headSet", "tailSet", "subSet",
            "descendingSet", "headMap", "tailMap", "subMap", "descendingMap", "descendingKeySet", "navigableKeySet");
    /** Ends of a stream that give an Optional: it cannot hold a null. */
    private static final Set<String> OPTIONAL = Set.of("findFirst", "findAny", "max", "min", "reduce");
    /** Steps of a stream that keep its order. */
    private static final Set<String> STEPS = Set.of("map", "filter", "flatMap", "mapToInt", "mapToLong", "mapToDouble", "mapToObj",
            "boxed", "asLongStream", "asDoubleStream", "distinct");
    /** Ends of a stream that its order has no part in; not for doubles, whose sum it changes. */
    private static final Set<String> ENDS = Set.of("count", "anyMatch", "allMatch", "noneMatch", "sum", "average", "summaryStatistics");
    /** Collectors whose result does not depend on the order. */
    private static final Set<String> COLLECTORS = Set.of("toSet", "toUnmodifiableSet", "counting", "summingInt", "summingLong",
            "averagingInt", "averagingLong");
    /** Calls into the JDK that change what they are called on, with those that {@link LibraryTable} says change a collection. */
    private static final Set<String> CHANGES = Set.of("print", "println", "printf", "write", "newLine", "append", "appendCodePoint",
            "insert", "setCharAt", "setLength", "deleteCharAt", "push", "pop", "offer", "offerFirst", "offerLast", "poll", "pollFirst",
            "pollLast", "remove", "removeFirst", "removeLast", "addFirst", "addLast", "next", "nextInt", "nextLong", "nextDouble",
            "nextFloat", "nextBoolean", "nextGaussian", "nextLine", "read", "readLine");
    /** Calls that take null for a parameter that is not a type variable or Object. */
    private static final Set<String> TAKES_NULL = Set.of("print", "println", "append", "equals", "equalsIgnoreCase", "exit",
            "toString", "deepToString", "hashCode", "deepEquals", "format", "formatted", "printf", "hash");

    /** A collection in the order of its keys' hash codes. */
    private record Hashed(int keys, int collection, String name) {}

    private final Project project;
    private final Shapes shapes;
    private final Graph graph;
    private final Flow flow;
    private final Callbacks callbacks;
    private final List<Hashed> hashed = new ArrayList<>();
    private final Map<BlockTree, Map<StatementTree, StatementTree>> following = new IdentityHashMap<>();
    /** Everything the JDK compares by the natural order. */
    private int ordered = Graph.NONE;
    private final Map<TypeElement, Map<String, Boolean>> subtypes = new HashMap<>();
    private final Map<TypeElement, Map<String, Boolean>> owns = new HashMap<>();

    LibraryUse(Project project, Shapes shapes, Flow flow, Callbacks callbacks) {
        this.project = project;
        this.shapes = shapes;
        this.graph = shapes.graph;
        this.flow = flow;
        this.callbacks = callbacks;
    }

    /** After everything is linked: a hash code that differs makes an order that does. */
    void finish() {
        for (Hashed each : hashed) {
            if (graph.has(each.keys(), Graph.HASH)) {
                graph.mark(each.collection(), Graph.ORDER, each.name() + " by the " + graph.why(each.keys(), Graph.HASH));
            }
        }
    }

    private boolean is(Shapes.Shape shape, String type) {
        TypeElement element = shape == null ? null : shapes.element(shape);
        return element != null && is(element, type);
    }

    private boolean is(TypeElement element, String type) {
        return subtypes.computeIfAbsent(element, e -> new HashMap<>()).computeIfAbsent(type, t -> project.isSubtype(element, t));
    }

    private boolean isCollection(Shapes.Shape shape) {
        return is(shape, "java.lang.Iterable") || is(shape, "java.util.Map");
    }

    private boolean isStream(Shapes.Shape shape) {
        return is(shape, "java.util.stream.BaseStream");
    }

    /** What a for loop over the value gives. */
    Shapes.Shape item(Shapes.Shape over) {
        if (shapes.core(over.type()).getKind() == TypeKind.ARRAY) {
            return over.element();
        }
        Shapes.Shape iterable = shapes.asSuper(over, project.named("java.lang.Iterable"));
        return iterable != null && iterable.args().length == 1 ? iterable.args()[0] : unknown();
    }

    private Shapes.Shape unknown() {
        return shapes.unsure(shapes.fresh(project.named("java.lang.Object").asType()));
    }

    // Objects of the JDK.

    /** Whether objects of a JDK type have a text or a hash code of their own. */
    private boolean owns(TypeElement type, String method) {
        return owns.computeIfAbsent(type, t -> new HashMap<>()).computeIfAbsent(method, m -> {
            boolean shown = m.equals("toString") && (is(type, "java.util.Collection") || is(type, "java.util.Map")
                    || is(type, "java.util.Map.Entry"));
            List<TypeElement> all = new ArrayList<>(List.of(type));
            all.addAll(project.supertypes(type));
            return shown || all.stream().filter(t -> !t.getQualifiedName().contentEquals("java.lang.Object"))
                    .flatMap(t -> ElementFilter.methodsIn(t.getEnclosedElements()).stream())
                    .anyMatch(e -> e.getSimpleName().contentEquals(m) && e.getParameters().isEmpty());
        });
    }

    private void libraryObject(Shapes.Shape shape) {
        TypeMirror type = shapes.core(shape.type());
        TypeElement element = Project.element(type);
        if (type.getKind() == TypeKind.ARRAY) {
            flow.array(shape);
        } else if (element != null && project.type(element) == null) {
            String name = element.getSimpleName().toString();
            if (!owns(element, "toString")) {
                graph.mark(shape.node(), Graph.TEXT, "toString of " + name);
            }
            if (!owns(element, "hashCode")) {
                graph.mark(shape.node(), Graph.HASH, "hashCode of " + name);
            }
        }
    }

    // Calls.

    Library.Member member(ExecutableElement called, Shapes.Shape receiver) {
        TypeElement start = receiver == null ? null : shapes.element(receiver);
        return project.library.method(start == null ? (TypeElement) called.getEnclosingElement() : start, called);
    }

    void construct(ExecutableElement constructor, List<Shapes.Shape> args, List<? extends ExpressionTree> trees, Shapes.Env env,
            Tree site, Shapes.Shape made) {
        Library.Member member = project.library.method(shapes.element(made), constructor);
        libraryObject(made);
        if (member == null) {
            return;
        }
        arguments(member, constructor, null, args, trees, env, site);
        collection(member, made);
        if (member.is("refuses")) {
            graph.mark(made.node(), Graph.REFUSES);
        }
        for (int i = 0; i < args.size(); i++) {
            if (isCollection(args.get(i)) || isStream(args.get(i))) {
                copied(args.get(i), made, trees == null ? site : trees.get(i), site);
            }
        }
    }

    Shapes.Shape invoke(ExecutableElement called, Shapes.Shape receiver, List<Shapes.Shape> args,
            List<? extends ExpressionTree> trees, Shapes.Env env, Tree site) {
        String name = called.getSimpleName().toString();
        if (receiver != null && shapes.core(receiver.type()).getKind() == TypeKind.ARRAY) {
            Shapes.Shape copy = flow.array(shapes.fresh(receiver.type()));
            shapes.flow(receiver.element(), copy.element());
            return copy;
        }
        Library.Member member = member(called, receiver);
        if (member == null) {
            return shapes.unsure(shapes.fresh(called.getReturnType()));
        }
        arguments(member, called, receiver, args, trees, env, site);
        moves(member, name, receiver, args);
        if (member.is("changes")) {
            Shapes.Shape changed = receiver != null ? receiver : args.isEmpty() ? null : args.get(0);
            if (changed != null) {
                flow.changedCollection.put(site, changed.node());
            }
        }
        Shapes.Shape result = result(member, name, called, receiver, args, trees, env, site);
        order(called, name, receiver, args, trees, result, site);
        return result;
    }

    /** What the call reads of its arguments, and what it gives on. */
    private void arguments(Library.Member member, ExecutableElement called, Shapes.Shape receiver, List<Shapes.Shape> args,
            List<? extends ExpressionTree> trees, Shapes.Env env, Tree site) {
        String name = called.getSimpleName().toString();
        List<Shapes.Shape> given = new ArrayList<>(args);
        for (int i = 0; i < args.size(); i++) {
            ExpressionTree tree = trees == null ? null : trees.get(i);
            Shapes.Shape arg = args.get(i);
            if (arg == null || arg.type().getKind().isPrimitive()) {
                continue;
            }
            boolean value = i > 0 && is(receiver, "java.util.Map");
            boolean spread = isSpread(called, args, i);
            if (member.is("nonnull")) {
                flow.needs(site, tree, arg);
            } else if (!takesNull(called, name, i, spread) || value && name.equals("merge")) {
                // That it fails on null is not certain, so nothing is learned.
                flow.needs(site, null, arg);
            } else if (!value && isCollection(receiver)) {
                flow.refuses(site, arg, receiver);
            }
            if (member.is("nonnull") || member.is("absent")) {
                given.set(i, arg.at(graph.withoutNull(arg.node())));
            }
            if (is(receiver, "java.util.Optional") && (name.equals("flatMap") || name.equals("or")) && arg.args().length > 0) {
                // The function has to give an Optional.
                flow.needs(site, null, arg.args()[arg.args().length - 1]);
            }
            Tree at = tree == null ? site : tree;
            if (member.is("text")) {
                // String.join runs through the collection and shows what it holds.
                boolean each = takesCollection(called, i) && !is(arg, "java.util.Collection") && !is(arg, "java.util.Map");
                flow.text(at, isArrays(member) ? innermost(arg, name.equals("deepToString")) : each ? item(arg) : spread ? arg.element() : arg);
            }
            if (name.equals("hash") || name.equals("hashCode")) {
                flow.hash(at, isArrays(member) || spread ? arg.element() : arg);
            }
            if (member.is("order")) {
                compared(arg);
            }
        }
        if (receiver != null && name.equals("toString") && member.is("text")) {
            flow.text(site, receiver);
        }
        if (receiver != null && name.equals("hashCode") && member.is("hash")) {
            flow.hash(site, receiver);
        }
        if (receiver != null && member.is("order")) {
            compared(receiver);
        }
        if (!isOwnResult(name)) {
            flow.pass(called, given, trees, env, site, param -> shapes.substitute(param.asType(), env));
        }
        if (runsCode(member, called, receiver, args)) {
            flow.ranCode();
        }
    }

    /** Whether the JDK may come to code of the program in the call. */
    private boolean runsCode(Library.Member member, ExecutableElement called, Shapes.Shape receiver, List<Shapes.Shape> args) {
        boolean asks = member.is("text") || member.is("equals") || member.is("hash") || member.is("order");
        if (asks && project.replacesLibrary() || project.isReplaced(called) || isFunction(receiver) || args.stream().anyMatch(this::isFunction)
                || receiver != null && isOpen(receiver) && !callbacks.runBy(called).isEmpty()) {
            return true;
        }
        List<? extends VariableElement> params = called.getParameters();
        for (int i = 0; i < args.size(); i++) {
            TypeElement asked = Project.element(params.get(Math.min(i, params.size() - 1)).asType());
            if (asked != null && args.get(i) != null && isOpen(args.get(i))
                    && (project.functionalMethod(asked) != null || !callbacks.runOf(asked).isEmpty())) {
                return true;
            }
        }
        return false;
    }

    /** Whether the value may be an object of a class of the program. */
    boolean isOpen(Shapes.Shape shape) {
        TypeElement element = shapes.element(shape);
        return element != null ? project.isOpen(element) : shapes.core(shape.type()).getKind() == TypeKind.TYPEVAR;
    }

    /** What a method of the JDK gives that stands for one of the program's interface. */
    Shapes.Shape given(ExecutableElement method) {
        Library.Member member = project.library.method(Project.owner(method), method);
        Shapes.Shape shape = shapes.fresh(method.getReturnType());
        if (member == null) {
            return shapes.unsure(shape);
        }
        if (member.is("null")) {
            graph.mark(shape.node(), Graph.NULL);
        }
        return shape;
    }

    private boolean isFunction(Shapes.Shape shape) {
        TypeElement element = shape == null ? null : shapes.element(shape);
        return element != null && (project.library.is(element, "lazy") || project.type(element) != null && element.getKind().isInterface());
    }

    private static boolean isArrays(Library.Member member) {
        return member.owner().equals("java.util.Arrays");
    }

    private Shapes.Shape innermost(Shapes.Shape array, boolean deep) {
        Shapes.Shape at = array.args().length == 0 ? array : array.element();
        while (deep && shapes.core(at.type()).getKind() == TypeKind.ARRAY) {
            at = at.element();
        }
        return at;
    }

    private boolean takesNull(ExecutableElement called, String name, int i, boolean spread) {
        List<? extends VariableElement> params = called.getParameters();
        TypeMirror type = params.get(Math.min(i, params.size() - 1)).asType();
        TypeElement element = Project.element(type);
        boolean any = type.getKind() == TypeKind.TYPEVAR || element != null && element.getQualifiedName().contentEquals("java.lang.Object");
        boolean varArgs = called.isVarArgs() && i >= params.size() - 1 && !spread;
        boolean exception = called.getKind() == ElementKind.CONSTRUCTOR && project.isThrowable((TypeElement) called.getEnclosingElement());
        return any && !name.equals("compareTo") || varArgs || exception || TAKES_NULL.contains(name) || element != null && is(element, "java.util.Comparator");
    }

    /** {@code Objects.hash(all)}: the array is the arguments, not one of them. */
    private boolean isSpread(ExecutableElement called, List<Shapes.Shape> args, int i) {
        return called.isVarArgs() && i == args.size() - 1 && args.size() == called.getParameters().size()
                && shapes.core(args.get(i).type()) instanceof ArrayType array && !array.getComponentType().getKind().isPrimitive();
    }

    /** The parameters of the project's compareTo get what an ordered collection holds. */
    private void compared(Shapes.Shape shape) {
        if (ordered == Graph.NONE) {
            ordered = graph.node();
            project.libraryOverrides.forEach((over, methods) -> {
                if (over.getSimpleName().contentEquals("compareTo")) {
                    methods.forEach(m -> graph.edge(ordered, flow.declared(m.element.getParameters().get(0)).node(), Graph.NULL));
                }
            });
        }
        for (Shapes.Shape arg : shape.args()) {
            graph.edge(arg.node(), ordered, Graph.NULL);
        }
    }

    /** Calls that hand an argument on as their result, without keeping it. */
    private static boolean isOwnResult(String name) {
        return name.equals("orElse") || name.equals("getOrDefault") || name.equals("toArray");
    }

    /** Values that the parameter types do not tie together. */
    private void moves(Library.Member member, String name, Shapes.Shape receiver, List<Shapes.Shape> args) {
        if (name.equals("arraycopy") && args.get(0).args().length == 1 && args.get(2).args().length == 1) {
            shapes.flow(args.get(0).element(), args.get(2).element());
        } else if (name.equals("fill") && isArrays(member) && args.get(0).args().length == 1) {
            shapes.flow(args.get(args.size() - 1), args.get(0).element());
        }
    }

    private Shapes.Shape result(Library.Member member, String name, ExecutableElement called, Shapes.Shape receiver,
            List<Shapes.Shape> args, List<? extends ExpressionTree> trees, Shapes.Env env, Tree site) {
        TypeMirror type = called.getReturnType();
        if (type.getKind().isPrimitive() || type.getKind() == TypeKind.VOID) {
            return shapes.fresh(type);
        }
        if (name.equals("toArray") && type.getKind() == TypeKind.ARRAY && receiver != null) {
            return toArray(called, receiver, args, trees, env);
        }
        boolean without = (member.is("nonnull") || member.is("absent")) && !called.getTypeParameters().isEmpty();
        Shapes.Shape result = shapes.substitute(type, without ? withoutNull(env) : env);
        if (type.getKind() == TypeKind.TYPEVAR) {
            int node = graph.node();
            graph.edge(result.node(), node);
            if (isOwnResult(name)) {
                Shapes.Shape other = args.get(args.size() - 1);
                graph.edge(other.node(), node);
                shapes.flow(other.at(Graph.NONE), result);
            }
            result = result.at(node);
        } else {
            libraryObject(result);
        }
        if (member.is("null")) {
            graph.mark(result.node(), Graph.NULL);
        }
        if (member.is("holes") && !isWhole(trees)) {
            int node = graph.node();
            graph.edge(result.element().node(), node);
            graph.mark(node, Graph.NULL);
            result = new Shapes.Shape(result.type(), result.node(), new Shapes.Shape[] {result.element().at(node)}, false);
        }
        boolean few = name.equals("of") && (is(result, "java.util.Map") ? args.size() <= 2
                : args.size() <= 1 && args.stream().noneMatch(a -> a.type().getKind() == TypeKind.ARRAY));
        Shapes.Shape made = is(result, "java.util.stream.Collector") && result.args().length == 3 ? result.args()[2] : result;
        if (!few || !member.is("salted")) {
            collection(member, made);
        }
        if (member.is("fixed")) {
            graph.mark(made.node(), Graph.FIXED);
        }
        if (member.is("refuses")) {
            graph.mark(made.node(), Graph.REFUSES);
        }
        if (made != result) {
            // Collectors.toMap fails on a null value, groupingBy on a null key.
            for (int i = 0; i < made.args().length; i++) {
                if (member.is("refuses") || name.equals("toMap") && i == 1 || name.equals("groupingBy") && i == 0) {
                    flow.needs(site, null, made.args()[i]);
                }
            }
        }
        if (PARTS.contains(name) && isCollection(receiver)) {
            graph.edge(receiver.node(), result.node(), Graph.FIXED | Graph.REFUSES);
        }
        return result;
    }

    /** {@code Arrays.copyOf(a, a.length)}: nothing is added. */
    private static boolean isWhole(List<? extends ExpressionTree> trees) {
        return trees != null && trees.get(trees.size() - 1) instanceof MemberSelectTree length
                && length.getIdentifier().contentEquals("length")
                && length.getExpression().toString().equals(trees.get(0).toString());
    }

    private Shapes.Env withoutNull(Shapes.Env env) {
        Shapes.Shape[] args = env.args().clone();
        for (int i = 0; i < args.length; i++) {
            args[i] = args[i].at(graph.withoutNull(args[i].node()));
        }
        return new Shapes.Env(env.params(), args, env.own(), env.next());
    }

    private Shapes.Shape toArray(ExecutableElement called, Shapes.Shape receiver, List<Shapes.Shape> args,
            List<? extends ExpressionTree> trees, Shapes.Env env) {
        TypeMirror type = args.isEmpty() || args.get(0).args().length == 0 ? called.getReturnType() : args.get(0).type();
        Shapes.Shape array = flow.array(shapes.fresh(shapes.core(type).getKind() == TypeKind.ARRAY ? type : called.getReturnType()));
        Shapes.Shape held = receiver.args().length == 0 ? unknown() : isStream(receiver) ? receiver.args()[0] : item(receiver);
        shapes.flow(held, array.element());
        if (args.size() == 1 && !isFunction(args.get(0)) && !fits(trees)) {
            graph.mark(array.element().node(), Graph.NULL);
        }
        return array;
    }

    /** {@code new String[0]} and {@code new String[list.size()]}: no room is left. */
    private static boolean fits(List<? extends ExpressionTree> trees) {
        if (trees == null || !(trees.get(0) instanceof NewArrayTree array) || array.getDimensions().size() != 1) {
            return false;
        }
        ExpressionTree length = array.getDimensions().get(0);
        return length instanceof LiteralTree zero && Integer.valueOf(0).equals(zero.getValue())
                || length instanceof MethodInvocationTree call && call.getArguments().isEmpty()
                && call.getMethodSelect() instanceof MemberSelectTree select && select.getIdentifier().contentEquals("size");
    }

    // Order.

    /** The order a new collection has. */
    private void collection(Library.Member member, Shapes.Shape collection) {
        TypeElement element = shapes.element(collection);
        String name = element == null ? "" : member.text().startsWith("new(") ? element.getSimpleName().toString()
                : member.owner().substring(member.owner().lastIndexOf('.') + 1) + "." + member.text().replaceAll("\\(.*", "");
        if (member.is("salted")) {
            graph.mark(collection.node(), Graph.ORDER, name);
        }
        if (member.is("hashed") && collection.args().length > 0) {
            int keys = graph.node();
            graph.edge(shapes.wholeNode(collection.args()[0]), keys, Graph.HASH);
            shapes.show(collection.args()[0], keys);
            hashed.add(new Hashed(keys, collection.node(), name));
        }
    }

    /** Whether the order of a collection is used, or goes to what the call gives. */
    private void order(ExecutableElement called, String name, Shapes.Shape receiver, List<Shapes.Shape> args,
            List<? extends ExpressionTree> trees, Shapes.Shape result, Tree site) {
        if (isStream(receiver)) {
            stream(name, receiver, args, trees, result, site);
        } else if (isCollection(receiver)) {
            if (VIEWS.contains(name)) {
                graph.edge(receiver.node(), result.node(), Graph.ORDER | Graph.FIXED);
            } else if (name.equals("removeIf") || name.equals("replaceAll") ? !isQuiet(trees) : !ORDER_FREE.contains(name)) {
                flow.order(site, receiver);
            }
        }
        for (int i = 0; i < args.size(); i++) {
            Shapes.Shape arg = args.get(i);
            Tree at = trees == null ? site : trees.get(i);
            if (!takesCollection(called, i) || !isCollection(arg) && !isStream(arg)) {
                continue;
            }
            switch (name) {
                case "addAll", "putAll" -> copied(arg, receiver != null ? receiver : args.get(0), at, site);
                case "unmodifiableList", "unmodifiableSet", "unmodifiableMap", "unmodifiableCollection", "unmodifiableSortedMap",
                        "unmodifiableSortedSet", "concat" -> graph.edge(arg.node(), result.node(), Graph.ORDER | Graph.REFUSES);
                case "copyOf" -> copied(arg, result, at, site);
                case "max", "min" -> {
                    if (arg.args().length == 0 || !isTotal(trees, 1, arg.args()[0])) {
                        flow.order(at, arg);
                    }
                }
                case "containsAll", "removeAll", "retainAll", "disjoint", "frequency", "equals", "sort" -> { }
                default -> flow.order(at, arg);
            }
        }
    }

    /** Whether the parameter is a collection by its type, not a value that happens to be one. */
    private boolean takesCollection(ExecutableElement called, int i) {
        List<? extends VariableElement> params = called.getParameters();
        TypeElement type = Project.element(params.get(Math.min(i, params.size() - 1)).asType());
        return type != null && (is(type, "java.lang.Iterable") || is(type, "java.util.Map") || is(type, "java.util.stream.BaseStream"));
    }

    private void stream(String name, Shapes.Shape receiver, List<Shapes.Shape> args, List<? extends ExpressionTree> trees,
            Shapes.Shape result, Tree site) {
        Shapes.Shape element = receiver.args().length == 0 ? null : receiver.args()[0];
        boolean doubles = is(receiver, "java.util.stream.DoubleStream");
        if (OPTIONAL.contains(name) && args.size() <= 1 && element != null) {
            flow.needs(site, null, element);
        }
        if (isLoud(trees)) {
            flow.order(site, receiver);
        } else if (STEPS.contains(name) || name.equals("sorted") && element != null && !isTotal(trees, 0, element)) {
            graph.edge(receiver.node(), result.node(), Graph.ORDER);
        } else if (name.equals("collect")) {
            if (trees != null && isFree(trees.get(0))) {
                graph.edge(receiver.node(), result.node(), Graph.ORDER);
            } else {
                flow.order(site, receiver);
            }
        } else if (name.equals("max") || name.equals("min")) {
            if (element != null && !isTotal(trees, 0, element)) {
                flow.order(site, receiver);
            }
        } else if (!name.equals("sorted") && !name.equals("close") && (!ENDS.contains(name) || doubles && !name.startsWith("count"))) {
            flow.order(site, receiver);
        }
    }

    /** A collection's elements go into another collection. */
    private void copied(Shapes.Shape from, Shapes.Shape to, Tree at, Tree site) {
        for (int i = 0; i < from.args().length; i++) {
            // A TreeMap takes null as a value, Map.copyOf does not.
            if (i == 0 || flow.getCurrentPath().getLeaf() instanceof MethodInvocationTree call && call.getArguments().size() == 1
                    && call.getMethodSelect().toString().endsWith("copyOf")) {
                flow.refuses(site, from.args()[i], to);
            }
        }
        boolean sorted = is(to, "java.util.SortedSet") || is(to, "java.util.SortedMap") || is(to, "java.util.EnumMap");
        if (sorted) {
            return;
        }
        if (is(to, "java.util.Set") || is(to, "java.util.Map")) {
            graph.edge(from.node(), to.node(), Graph.ORDER);
        } else if (from.args().length == 0 || !sortedNext(site, from.args()[0])) {
            flow.order(at, from);
        }
    }

    /** Each statement of a block with the one after it: the compiler's list is linked. */
    private static Map<StatementTree, StatementTree> following(BlockTree block) {
        Map<StatementTree, StatementTree> after = new IdentityHashMap<>();
        StatementTree last = null;
        for (StatementTree each : block.getStatements()) {
            if (last != null) {
                after.put(last, each);
            }
            last = each;
        }
        return after;
    }

    /** {@code List<String> keys = new ArrayList<>(set); Collections.sort(keys);}. */
    private boolean sortedNext(Tree site, Shapes.Shape element) {
        TreePath parent = flow.getCurrentPath().getParentPath();
        if (flow.getCurrentPath().getLeaf() != site || !(parent.getLeaf() instanceof VariableTree variable)
                || !(parent.getParentPath().getLeaf() instanceof BlockTree block)) {
            return false;
        }
        StatementTree next = following.computeIfAbsent(block, LibraryUse::following).get(variable);
        if (!(next instanceof ExpressionStatementTree statement)
                || !(statement.getExpression() instanceof MethodInvocationTree call)
                || !(call.getMethodSelect() instanceof MemberSelectTree select) || !select.getIdentifier().contentEquals("sort")) {
            return false;
        }
        String name = variable.getName().toString();
        List<? extends ExpressionTree> args = call.getArguments();
        if (select.getExpression().toString().equals("Collections")) {
            return args.get(0).toString().equals(name) && isTotal(args, 1, element);
        }
        return select.getExpression().toString().equals(name) && isTotal(args, 0, element);
    }

    /**
     * Whether sorting leaves nothing of the order before: no two different
     * elements are equal to the order. The comparator is argument {@code i},
     * or the natural order without one.
     */
    private boolean isTotal(List<? extends ExpressionTree> trees, int i, Shapes.Shape element) {
        if (trees != null && trees.size() > i) {
            String order = trees.get(i).toString();
            if (order.equals("Map.Entry.comparingByKey()") || order.equals("Entry.comparingByKey()")) {
                return element.args().length == 2 && isDistinct(element.args()[0]);
            }
            if (!Set.of("null", "Comparator.naturalOrder()", "Comparator.reverseOrder()", "Collections.reverseOrder()").contains(order)) {
                return false;
            }
        }
        return trees != null && isDistinct(element);
    }

    private boolean isDistinct(Shapes.Shape shape) {
        TypeElement element = shapes.element(shape);
        return element != null && (element.getKind() == ElementKind.ENUM || element.getQualifiedName().contentEquals("java.lang.String")
                || shapes.unboxed(shapes.core(shape.type())) != null || element.getQualifiedName().contentEquals("java.math.BigInteger"));
    }

    /** Whether a collector gives the same whatever the order. */
    private static boolean isFree(ExpressionTree collector) {
        if (!(collector instanceof MethodInvocationTree call)) {
            return false;
        }
        String name = call.getMethodSelect() instanceof MemberSelectTree select ? select.getIdentifier().toString()
                : call.getMethodSelect().toString();
        List<? extends ExpressionTree> args = call.getArguments();
        return switch (name) {
            case "toMap" -> args.size() == 2 || args.get(2) instanceof MemberReferenceTree merge
                    && Set.of("sum", "max", "min").contains(merge.getName().toString());
            case "groupingBy", "partitioningBy", "mapping", "filtering" -> args.size() > 1 && isFree(args.get(args.size() - 1));
            default -> COLLECTORS.contains(name);
        };
    }

    /**
     * Whether a function of a stream surely shows in which order it is called: it prints, or changes what is outside of it.
     * What a method of the program does that it calls, or a function that a variable holds, is not followed.
     */
    private boolean isLoud(List<? extends ExpressionTree> trees) {
        if (trees == null) {
            return false;
        }
        Set<Element> inside = new HashSet<>();
        boolean[] loud = {false};
        TreeScanner<Void, Void> scanner = new TreeScanner<>() {
            /** How many functions are around: what is in none runs once, before the first element. */
            private int depth;

            @Override
            public Void visitLambdaExpression(LambdaExpressionTree tree, Void unused) {
                depth++;
                super.visitLambdaExpression(tree, null);
                depth--;
                return null;
            }

            @Override
            public Void visitClass(ClassTree tree, Void unused) {
                depth++;
                super.visitClass(tree, null);
                depth--;
                return null;
            }

            @Override
            public Void visitVariable(VariableTree tree, Void unused) {
                inside.add(flow.element(tree));
                return super.visitVariable(tree, null);
            }

            @Override
            public Void visitAssignment(AssignmentTree tree, Void unused) {
                changed(tree.getVariable());
                return super.visitAssignment(tree, null);
            }

            @Override
            public Void visitCompoundAssignment(CompoundAssignmentTree tree, Void unused) {
                changed(tree.getVariable());
                return super.visitCompoundAssignment(tree, null);
            }

            @Override
            public Void visitUnary(UnaryTree tree, Void unused) {
                if (tree.getKind().name().contains("CREMENT")) {
                    changed(tree.getExpression());
                }
                return super.visitUnary(tree, null);
            }

            @Override
            public Void visitMethodInvocation(MethodInvocationTree tree, Void unused) {
                if (tree.getMethodSelect() instanceof MemberSelectTree select) {
                    called(select, select.getExpression(), tree.getArguments());
                }
                return super.visitMethodInvocation(tree, null);
            }

            @Override
            public Void visitMemberReference(MemberReferenceTree tree, Void unused) {
                super.visitMemberReference(tree, null);
                depth++;
                called(tree, tree.getQualifierExpression(), List.of());
                depth--;
                return null;
            }

            private void called(Tree method, ExpressionTree on, List<? extends ExpressionTree> args) {
                if (!(flow.element(method) instanceof ExecutableElement called)) {
                    return;
                }
                Library.Member member = project.library.method(Project.owner(called), called);
                if (member == null || !member.is("changes") && !CHANGES.contains(called.getSimpleName().toString())) {
                    return;
                }
                // Collections.addAll changes its first argument.
                if (!called.getModifiers().contains(Modifier.STATIC)) {
                    changed(on);
                } else if (!args.isEmpty()) {
                    changed(args.get(0));
                }
            }

            private void changed(ExpressionTree place) {
                loud[0] |= depth > 0 && isOutside(place);
            }

            /** Whether a place is a variable that the functions do not make, a field of one or an element. */
            private boolean isOutside(ExpressionTree place) {
                if (place instanceof ParenthesizedTree inner) {
                    return isOutside(inner.getExpression());
                }
                if (place instanceof ArrayAccessTree array) {
                    return isOutside(array.getExpression());
                }
                Element element = flow.element(place);
                if (place instanceof MemberSelectTree select && !(element != null && element.getModifiers().contains(Modifier.STATIC))) {
                    return isOutside(select.getExpression());
                }
                return element instanceof VariableElement && !inside.contains(element);
            }
        };
        scanner.scan(trees, null);
        return loud[0];
    }

    /** A function that changes nothing the order could show in. */
    private static boolean isQuiet(List<? extends ExpressionTree> trees) {
        ExpressionTree function = trees == null || trees.isEmpty() ? null : trees.get(0);
        while (function instanceof ParenthesizedTree inner) {
            function = inner.getExpression();
        }
        if (function instanceof MemberReferenceTree) {
            return true;
        }
        if (!(function instanceof LambdaExpressionTree lambda) || lambda.getBodyKind() != LambdaExpressionTree.BodyKind.EXPRESSION) {
            return false;
        }
        boolean[] changes = {false};
        new TreeScanner<Void, Void>() {
            @Override
            public Void visitAssignment(AssignmentTree tree, Void unused) {
                changes[0] = true;
                return null;
            }

            @Override
            public Void visitCompoundAssignment(CompoundAssignmentTree tree, Void unused) {
                changes[0] = true;
                return null;
            }

            @Override
            public Void visitUnary(UnaryTree tree, Void unused) {
                changes[0] |= tree.getKind().name().contains("CREMENT");
                return super.visitUnary(tree, null);
            }
        }.scan(lambda.getBody(), null);
        return !changes[0];
    }
}
