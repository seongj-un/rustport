import java.util.ArrayList;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import java.util.Set;
import org.jetbrains.kotlin.ir.IrElement;
import org.jetbrains.kotlin.ir.declarations.IrClass;
import org.jetbrains.kotlin.ir.declarations.IrConstructor;
import org.jetbrains.kotlin.ir.declarations.IrFunction;
import org.jetbrains.kotlin.ir.declarations.IrTypeParameter;
import org.jetbrains.kotlin.ir.declarations.IrValueParameter;
import org.jetbrains.kotlin.ir.expressions.IrExpression;
import org.jetbrains.kotlin.ir.expressions.IrFunctionAccessExpression;
import org.jetbrains.kotlin.ir.expressions.IrFunctionExpression;
import org.jetbrains.kotlin.ir.expressions.IrReturn;
import org.jetbrains.kotlin.ir.expressions.IrVararg;
import org.jetbrains.kotlin.ir.expressions.IrVarargElement;
import org.jetbrains.kotlin.ir.types.IrType;
import org.jetbrains.kotlin.ir.util.IrUtilsKt;

/**
 * What a call into a library does with the values it gets. The types of the
 * function say where they go: what a list holds goes to the parameter of the
 * function given to {@code map}, and what that gives to the new list. The
 * words of the tables say the rest.
 */
final class LibraryUse {
    /** Uses of a collection of the JDK that its order has no part in; those of Kotlin have the word {@code free}. */
    private static final Set<String> ORDER_FREE = Set.of("size", "isEmpty", "contains", "containsKey", "containsValue", "containsAll",
            "getOrDefault", "put", "putAll", "putIfAbsent", "add", "addAll", "remove", "removeAll", "retainAll", "clear",
            "merge", "compute", "computeIfAbsent", "computeIfPresent", "replace", "equals", "hashCode", "sort", "close", "removeIf", "count",
            "anyMatch", "allMatch", "noneMatch", "toString", "new");
    /** Sorts that leave nothing of the order before when no two elements are equal to the order. */
    private static final Set<String> SORTS = Set.of("sorted", "sortedDescending", "toSortedSet", "sort", "sortDescending", "sortedArray",
            "max", "min", "maxOrNull", "minOrNull");
    /** What gives the greatest or least of what a function gives. */
    private static final Set<String> MOSTS = Set.of("maxOf", "minOf", "maxOfOrNull", "minOfOrNull");
    /** Sorts by a part of the element; by the key of a map the same. */
    private static final Set<String> SORTS_BY = Set.of("sortedBy", "sortedByDescending", "sortBy", "sortByDescending");
    /** Calls that take null for a parameter that is not a type variable or Object. */
    private static final Set<String> TAKES_NULL = Set.of("print", "println", "append", "equals", "equalsIgnoreCase", "exit",
            "toString", "deepToString", "hashCode", "deepEquals", "format", "formatted", "printf", "hash");
    /** Other looks at a collection. */
    private static final Set<String> PARTS = Set.of("keySet", "values", "entrySet", "subList", "reversed", "headSet", "tailSet", "subSet",
            "descendingSet", "headMap", "tailMap", "subMap", "descendingMap", "descendingKeySet", "navigableKeySet");
    /** Most functions by hand, or none. */
    private static final int FEW = 2;

    private final Project project;
    private final Types types;
    private final Flow flow;

    LibraryUse(Project project, Flow flow) {
        this.project = project;
        this.types = project.types;
        this.flow = flow;
    }

    Shapes.Shape call(IrFunctionAccessExpression tree, IrFunction called, List<Shapes.Shape> args) {
        Shapes shapes = flow.shapes;
        Library.Member member = project.library.member(tree);
        List<IrValueParameter> params = called.getParameters();
        boolean onValue = called.getDispatchReceiverParameter() != null;
        Shapes.Shape on = onValue ? args.get(0) : null;
        Map<IrTypeParameter, Shapes.Shape> env = new HashMap<>();
        Shapes.Shape made = null;
        if (called instanceof IrConstructor) {
            made = flow.libraryObject(shapes.fresh(tree.getType()));
            env.putAll(shapes.env(made, IrUtilsKt.getParentAsClass(called)));
        } else if (on != null && called.getParent() instanceof IrClass in) {
            env.putAll(shapes.env(on, in));
        }
        List<IrTypeParameter> own = called.getTypeParameters();
        for (int i = 0; i < own.size(); i++) {
            int given = called instanceof IrConstructor ? i + tree.getTypeArguments().size() - own.size() : i;
            env.put(own.get(i), flow.libraryObject(shapes.fresh(given < tree.getTypeArguments().size() ? tree.getTypeArguments().get(given) : null)));
        }
        for (IrTypeParameter each : own) {
            bounds(each, env);
        }
        Shapes.Shape result = made != null ? made : flow.libraryObject(shapes.fresh(called.getReturnType(), env));
        for (int i = onValue ? 1 : 0; i < Math.min(args.size(), params.size()); i++) {
            if (args.get(i) != null) {
                Shapes.Shape asked = shapes.fresh(params.get(i).getType(), env);
                shapes.flow(args.get(i), asked);
                if (member != null && member.is("builds") && Types.isFunction(params.get(i).getType())) {
                    // What the function fills is what the call gives.
                    flow.graph.edge(asked.args()[0].node(), result.node(), Graph.ORDER);
                }
            }
        }
        if (member == null) {
            return result;
        }
        if (member.name().equals("filterIsInstance")) {
            // Its type does not say that the elements are those of the list.
            shapes.flow(held(args.get(0)), held(result));
        }
        uses(tree, called, member, args);
        if (member.is("null") && Types.isFlexible(tree.getType())) {
            // The node may be the one of what the collection holds.
            int node = flow.graph.node();
            flow.graph.edge(result.node(), node);
            flow.graph.mark(node, Graph.NULL);
            result = result.at(node);
        }
        marks(tree, member, result, args);
        order(tree, called, member, args, result);
        return result;
    }

    /** {@code C : MutableCollection<in R>}: what the function gives goes into the collection. */
    private void bounds(IrTypeParameter param, Map<IrTypeParameter, Shapes.Shape> env) {
        for (IrType each : param.getSuperTypes()) {
            IrClass of = Types.classOf(each);
            Shapes.Shape at = of == null || Types.arguments(each).isEmpty() ? null : flow.shapes.asSuper(env.get(param), of);
            Shapes.Shape bound = at == null ? null : flow.shapes.fresh(each, env);
            for (int i = 0; at != null && i < Math.min(at.args().length, bound.args().length); i++) {
                flow.shapes.flow(bound.args()[i], at.args()[i]);
                flow.shapes.flow(at.args()[i], bound.args()[i]);
            }
        }
    }

    private void uses(IrFunctionAccessExpression tree, IrFunction called, Library.Member member, List<Shapes.Shape> args) {
        String name = member.name();
        for (int i = 0; i < args.size(); i++) {
            Shapes.Shape arg = args.get(i);
            if (arg == null) {
                continue;
            }
            boolean isReceiver = i == 0 && called.getDispatchReceiverParameter() != null;
            if (member.is("text") && (!isReceiver || name.equals("toString"))) {
                IrValueParameter param = params(called, i);
                // The function shows what is in a vararg, not the array.
                boolean isWhole = param.getVarargElementType() == null && isText(member, param.getType(), i);
                IrExpression last = tree.getArguments().get(tree.getArguments().size() - 1);
                boolean isMapped = member.is("joins") && i == 0 && last != null && Types.isFunction(last.getType());
                boolean isContent = i == 0 && name.startsWith("content");
                flow.text(tree.getArguments().get(i), isMapped ? null : isContent ? content(name, arg) : isWhole ? arg : held(arg));
            }
            if (member.is("hash") && (name.equals("hashCode") || name.startsWith("content") && name.endsWith("HashCode"))) {
                flow.hash(tree, name.startsWith("content") ? content(name, arg) : arg);
            }
            if (!isReceiver) {
                nulls(tree, called, member, args, i);
            }
        }
        if (member.is("changes")) {
            Shapes.Shape changed = args.isEmpty() ? null : args.get(0);
            if (changed != null) {
                flow.changedCollection.put(tree, changed.node());
            }
        }
    }

    /** A null given to the library, where that fails. */
    private void nulls(IrFunctionAccessExpression tree, IrFunction called, Library.Member member, List<Shapes.Shape> args, int i) {
        IrExpression given = tree.getArguments().get(i);
        if (given instanceof IrVararg all && member.is("nonnull")) {
            for (IrVarargElement each : all.getElements()) {
                if (each instanceof IrExpression one) {
                    flow.given(tree, one, null);
                }
            }
        } else if (member.owner().startsWith("java.") && (member.is("nonnull") || !takesNull(called, member.name(), i))) {
            flow.given(tree, given, args.get(i));
        } else if (i == 1 && isOrdered(tree.getArguments().get(0).getType())) {
            flow.refuses(tree, given, args.get(i), args.get(0));
        } else if (member.owner().startsWith("kotlin") && !Types.takesNull(params(called, i).getType())) {
            // Those of Kotlin look at what they get when they start.
            flow.needs(tree, given, args.get(i));
        }
    }

    private boolean takesNull(IrFunction called, String name, int i) {
        IrValueParameter param = params(called, i);
        String type = types.name(param.getType());
        boolean any = Types.parameter(param.getType()) != null || Types.OBJECT.equals(type);
        boolean isException = called instanceof IrConstructor && types.isSubtype(IrUtilsKt.getDefaultType(IrUtilsKt.getParentAsClass(called)), "java.lang.Throwable");
        return any && !name.equals("compareTo") || param.getVarargElementType() != null || isException || TAKES_NULL.contains(name)
                || types.isSubtype(param.getType(), "java.util.Comparator");
    }

    /** Whether the text of the argument itself is made, not only of what it holds: {@code joinToString} shows the elements. */
    private static boolean isText(Library.Member member, IrType asked, int i) {
        return !(member.is("joins") && i == 0) && !Types.isFunction(asked);
    }

    private static IrValueParameter params(IrFunction called, int i) {
        return called.getParameters().get(Math.min(i, called.getParameters().size() - 1));
    }

    /** What {@code contentToString} shows of an array, and {@code contentDeepToString} of one that holds more of them. */
    private Shapes.Shape content(String name, Shapes.Shape array) {
        Shapes.Shape at = held(array);
        while (name.startsWith("contentDeep") && at != null && at.type() != null && Types.isArray(at.type())) {
            at = held(at);
        }
        return at;
    }

    private Shapes.Shape held(Shapes.Shape shape) {
        return shape.args().length == 0 ? null : shape.args()[shape.args().length - 1];
    }

    private void marks(IrFunctionAccessExpression tree, Library.Member member, Shapes.Shape result, List<Shapes.Shape> args) {
        String name = member.text().startsWith("new(") ? Types.simple(member.owner()) : member.owner().startsWith("kotlin") ? member.name()
                : Types.simple(member.owner()) + "." + member.name();
        boolean few = member.name().equals("of") && tree.getArguments().size() < FEW + 1
                && tree.getArguments().stream().noneMatch(a -> a != null && Types.isArray(a.getType()))
                && (types.isSubtype(tree.getType(), "java.util.Map") || tree.getArguments().size() < FEW);
        if (member.is("salted") && !few) {
            flow.graph.mark(result.node(), Graph.ORDER, name);
        }
        if (member.is("hashed") && result.args().length > 0) {
            flow.hashed(result.args()[0], result, name);
        }
        if (member.is("fixed")) {
            flow.graph.mark(result.node(), Graph.FIXED);
        }
        if (member.is("refuses")) {
            flow.graph.mark(result.node(), Graph.REFUSES);
        }
        boolean isPart = member.is("part") || member.owner().startsWith("java.util.") && PARTS.contains(member.name());
        if (isPart && args.get(0) != null) {
            flow.graph.edge(args.get(0).node(), result.node(), Graph.FIXED | Graph.REFUSES);
        }
    }

    // Order.

    private boolean isOrdered(IrType type) {
        return types.isSubtype(type, "java.lang.Iterable") || types.isSubtype(type, "java.util.Map") || types.isSubtype(type, "kotlin.sequences.Sequence")
                || types.isSubtype(type, "java.util.stream.BaseStream") || Types.isArray(type);
    }

    /** Whether the order of a collection is used, or goes to what the call gives. */
    private void order(IrFunctionAccessExpression tree, IrFunction called, Library.Member member, List<Shapes.Shape> args, Shapes.Shape result) {
        String name = member.name();
        boolean isKotlin = member.owner().startsWith("kotlin.");
        boolean byIndex = name.equals("get") && !types.isSubtype(tree.getArguments().get(0).getType(), "java.util.Map");
        boolean free = member.is("free") || !isKotlin && ORDER_FREE.contains(name) || name.equals("get") && !byIndex;
        for (int i = 0; i < args.size(); i++) {
            IrExpression given = tree.getArguments().get(i);
            Shapes.Shape arg = args.get(i);
            IrType asked = params(called, i).getType();
            if (arg == null || arg.node() == Graph.NONE || !isOrdered(given.getType()) || !isOrdered(asked) && !byIndex) {
                continue;
            }
            boolean into = i > 0 && member.is("changes") && args.get(0) != null;
            boolean only = i == 0 && member.is("changes") && (Types.isUnit(called.getReturnType()) || "boolean".equals(Types.unboxed(called.getReturnType())));
            if (only) {
                continue;
            } else if (into) {
                goes(arg, args.get(0));
            } else if (isTotal(name, tree, arg)) {
                continue;
            } else if (member.is("into")) {
                goes(arg, args.get(1));
                goesInto(called.getReturnType(), arg, result);
            } else if (goesInto(called.getReturnType(), arg, result)) {
                continue;
            } else if (isOrdered(tree.getType())) {
                goes(arg, result);
            } else if (!free) {
                flow.order(tree, arg);
            }
        }
    }

    /** The collections a function says it gives, also inside of others: {@code Map<K, List<T>>}. False when there is none. */
    private boolean goesInto(IrType given, Shapes.Shape from, Shapes.Shape to) {
        if (given == null || to == null || Types.parameter(given) != null) {
            return false;
        }
        boolean any = isOrdered(given);
        if (any) {
            goes(from, to);
        }
        List<IrType> inside = Types.arguments(given);
        for (int i = 0; i < Math.min(inside.size(), to.args().length) && !Types.isFunction(given); i++) {
            any |= goesInto(inside.get(i), from, to.args()[i]);
        }
        return any;
    }

    /** A sorted collection has an order of its own. */
    private void goes(Shapes.Shape from, Shapes.Shape to) {
        boolean sorted = types.isSubtype(to.type(), "java.util.SortedSet") || types.isSubtype(to.type(), "java.util.SortedMap")
                || types.isSubtype(to.type(), "java.util.EnumMap");
        if (!sorted) {
            flow.graph.edge(from.node(), to.node(), Graph.ORDER);
        }
    }

    /** Whether a sort leaves nothing of the order before: no two different elements are equal to the order. */
    private boolean isTotal(String name, IrFunctionAccessExpression tree, Shapes.Shape shape) {
        if (name.equals("toSortedMap") && tree.getArguments().size() == 1) {
            return true;
        }
        Shapes.Shape element = shape.args().length == 0 ? null : shape.args()[0];
        if (MOSTS.contains(name)) {
            return isDistinct(tree.getType());
        }
        if (SORTS.contains(name)) {
            return tree.getArguments().size() == 1 && element != null && isDistinct(element.type());
        }
        IrFunctionExpression by = SORTS_BY.contains(name) ? Code.lambda(tree.getArguments().get(1)) : null;
        return by != null && isKey(by.getFunction());
    }

    /** {@code { it.key }} on the entry of a map, or {@code { it }}. */
    private boolean isKey(IrFunction function) {
        List<? extends IrElement> statements = function.getBody() == null ? List.of() : new ArrayList<>(IrUtilsKt.getStatements(function.getBody()));
        if (statements.size() != 1 || !(statements.get(0) instanceof IrReturn end) || !isDistinct(end.getValue().getType())) {
            return false;
        }
        IrExpression value = Code.bare(end.getValue());
        boolean reads = value instanceof IrFunctionAccessExpression call && project.library.member(call) != null
                && project.library.member(call).path().equals("java.util.Map.Entry.getKey()");
        return reads || value instanceof org.jetbrains.kotlin.ir.expressions.IrGetValue;
    }

    private boolean isDistinct(IrType type) {
        IrClass of = type == null ? null : Types.classOf(type);
        return of != null && (of.getKind() == org.jetbrains.kotlin.descriptors.ClassKind.ENUM_CLASS || Types.isString(type)
                || Types.unboxed(type) != null || types.name(of).equals("java.math.BigInteger"));
    }
}
