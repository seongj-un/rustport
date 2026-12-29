import java.util.ArrayList;
import java.util.HashMap;
import java.util.HashSet;
import java.util.List;
import java.util.Map;
import java.util.Set;
import org.jetbrains.kotlin.ir.declarations.IrClass;
import org.jetbrains.kotlin.ir.declarations.IrTypeParameter;
import org.jetbrains.kotlin.ir.types.IrType;
import org.jetbrains.kotlin.types.Variance;

/**
 * The places of one value: a node of the {@link Graph} for the value itself
 * and one for each type argument, so that what a list holds is apart from
 * the list. Two places a value goes between are linked part by part.
 */
final class Shapes {
    /** Marks of a value that may be those of its parts, where nothing says which they are. */
    private static final int MAYBE_INSIDE = Graph.TEXT | Graph.HASH;

    /**
     * {@code args}: one for each type argument of the class, or the element
     * of an array. {@code inside}: for a value of any type, what all its
     * parts have, for the code that asks what it is ({@code is List<*>}).
     */
    record Shape(IrType type, int node, Shape[] args, int inside) {
        Shape(IrType type, int node, Shape[] args) {
            this(type, node, args, Graph.NONE);
        }

        Shape at(int other) {
            return new Shape(type, other, args, inside);
        }

        /** What an array holds. */
        Shape element() {
            return args[0];
        }
    }

    private static final List<String> COLLECTIONS = List.of("java.lang.Iterable", "java.util.Map", "java.util.Map.Entry");
    private static final Shape[] EMPTY = {};
    static final Map<IrTypeParameter, Shape> NOTHING = Map.of();

    final Graph graph = new Graph();
    private final Project project;
    private final Types types;
    /** By a class of the project and the name of one above it: what the class gives for its type parameters. */
    private final Map<IrClass, Map<String, Shape>> supers = new HashMap<>();
    /** The type parameters whose bound is being written out. */
    private final Set<IrTypeParameter> bounded = new HashSet<>();

    /** Whether some code puts a value into a List or a Map: it asks whether it is one that can be changed. */
    boolean areAllWritten;
    /** Whether a class of the project may take a value of an {@code out T}, or give one of an {@code in T}. */
    boolean isUnsafe;

    Shapes(Project project) {
        this.project = project;
        this.types = project.types;
    }

    /** A value that never has a mark: a number, a text. */
    Shape none(IrType type) {
        return new Shape(type, Graph.NONE, EMPTY);
    }

    Shape fresh(IrType type) {
        return fresh(type, NOTHING);
    }

    /** Whether each value of the type is a number or a text itself: null is the only mark it can have. */
    static boolean isUnmarked(IrType type) {
        return Types.unboxed(type) != null || Types.isString(type) || Types.isUnit(type) || Types.isNothing(type);
    }

    /** New places for a value of the type; {@code env} has those of the type parameters that are known. */
    Shape fresh(IrType type, Map<IrTypeParameter, Shape> env) {
        return fresh(type, env, false);
    }

    /** {@code isPart}: an object holds the value, so that a number too is one that can be null. */
    private Shape fresh(IrType type, Map<IrTypeParameter, Shape> env, boolean isPart) {
        if (type == null) {
            return new Shape(null, graph.node(), EMPTY, graph.node());
        }
        Shape known = Types.parameter(type) == null ? null : env.get(Types.parameter(type));
        if (known != null) {
            return Types.isNullable(type) ? orNull(known) : known;
        }
        if (isUnmarked(type)) {
            boolean isNever = Types.isUnit(type) || Types.isNothing(type) && !Types.isNullable(type) || !isPart && Types.primitive(type) != null;
            return new Shape(type, isNever ? Graph.NONE : graph.node(), EMPTY);
        }
        if (Types.isArray(type) && Types.arguments(type).isEmpty()) {
            return new Shape(type, graph.node(), new Shape[] {none(null)});
        }
        // Of C : MutableCollection<T> what it holds is known too, of T : Comparable<T> once.
        IrTypeParameter param = Types.parameter(type);
        boolean opens = param != null && bounded.add(param);
        List<IrType> given = param == null || opens ? Types.arguments(Types.bound(type)) : List.of();
        Shape[] args = new Shape[given.size()];
        for (int i = 0; i < args.length; i++) {
            args[i] = fresh(given.get(i), env, true);
        }
        if (opens) {
            bounded.remove(param);
        }
        return args.length > 0 ? new Shape(type, graph.node(), args) : new Shape(type, graph.node(), EMPTY, isAny(type) ? graph.node() : Graph.NONE);
    }

    /** The place as the {@code T?} of a declaration: a null there does not come from a T, and goes to none. */
    private Shape orNull(Shape known) {
        if (known.node == Graph.NONE) {
            return known;
        }
        int node = graph.node();
        graph.edge(known.node, node);
        graph.edge(node, known.node, Graph.ALL & ~Graph.NULL);
        return known.at(node);
    }

    /** The same value after it was asked whether it is null. */
    Shape withoutNull(Shape shape) {
        return shape == null || shape.node == Graph.NONE ? shape : shape.at(graph.withoutNull(shape.node));
    }

    /** From one place to another; before a {@code T?} goes where no null can be, the program has looked at it. */
    private void edge(Shape from, Shape to) {
        int marks = to.type != null && isUnmarked(to.type) ? Graph.NULL : Graph.ALL;
        boolean isAsked = from.type != null && to.type != null && Types.isNullable(from.type) && !Types.isNullable(to.type) && !Types.isFlexible(to.type)
                && (Types.parameter(to.type) == null || Types.parameter(to.type) == Types.parameter(from.type));
        graph.edge(from.node, to.node, isAsked ? marks & ~Graph.NULL : marks);
    }

    private boolean isAny(IrType type) {
        String name = types.name(Types.bound(type));
        return name == null || name.equals(Types.OBJECT);
    }

    /** The type parameters that a type of the class has arguments for, in their order: after its own those of the classes around an inner one. */
    static List<IrTypeParameter> parameters(IrClass type) {
        if (!type.isInner() || !(type.getParent() instanceof IrClass around)) {
            return type.getTypeParameters();
        }
        List<IrTypeParameter> all = new ArrayList<>(type.getTypeParameters());
        all.addAll(parameters(around));
        return all;
    }

    /** The type parameters of the class of a value with their places; {@code self} has them for its class or one below. */
    Map<IrTypeParameter, Shape> env(Shape self, IrClass of) {
        Shape at = asSuper(self, of);
        return at == null ? new HashMap<>() : arguments(at, of);
    }

    private static Map<IrTypeParameter, Shape> arguments(Shape shape, IrClass of) {
        List<IrTypeParameter> params = parameters(of);
        Map<IrTypeParameter, Shape> env = new HashMap<>();
        for (int i = 0; i < Math.min(shape.args.length, params.size()); i++) {
            env.put(params.get(i), shape.args[i]);
        }
        return env;
    }

    // Generic code has one place for each thing it declares. What a type
    // parameter stands for is apart in each use of it: a value of a T comes
    // from one of the same use, so nothing goes from the code to a use there.

    /** What the type parameter that the type of the place is stands for; null when it is none, or not known. */
    private static Shape standsFor(Shape place, Map<IrTypeParameter, Shape> env) {
        IrTypeParameter param = place.type == null ? null : Types.parameter(place.type);
        return param == null ? null : env.get(param);
    }

    /** The place in one use: with what {@code env} has where the declaration has a type parameter. */
    Shape used(Shape place, Map<IrTypeParameter, Shape> env) {
        Shape known = standsFor(place, env);
        if (known != null) {
            return known;
        }
        Shape[] args = new Shape[place.args.length];
        boolean isSame = true;
        for (int i = 0; i < args.length; i++) {
            args[i] = used(place.args[i], env);
            isSame &= args[i] == place.args[i];
        }
        return isSame ? place : new Shape(place.type, place.node, args, place.inside);
    }

    /** The code sees at the place what its type parameters stand for in one use. */
    void enter(Shape place, Map<IrTypeParameter, Shape> env) {
        Shape known = standsFor(place, env);
        if (known == null) {
            for (Shape arg : place.args) {
                enter(arg, env);
            }
        } else if (known != place) {
            onto(known, place);
            // Of C : MutableCollection<T>, the code puts a T into it.
            Shape at = place.args.length == 0 ? null : asSuper(known, Types.classOf(Types.bound(place.type)));
            for (int i = 0; at != null && i < Math.min(at.args.length, place.args.length); i++) {
                Shape asked = used(place.args[i], env);
                flow(at.args[i], asked);
                flow(asked, at.args[i]);
                enter(place.args[i], env);
            }
        }
    }

    /** {@code U : T}: a value of a U may go where a T does. */
    void bounds(List<IrTypeParameter> params, Map<IrTypeParameter, Shape> env) {
        for (IrTypeParameter each : params) {
            for (IrType bound : each.getSuperTypes()) {
                if (Types.parameter(bound) != null) {
                    flow(env.get(each), env.get(Types.parameter(bound)));
                }
            }
        }
    }

    /** What the value and its parts have, at a place that does not tell them apart. */
    private void onto(Shape from, Shape to) {
        graph.edge(from.node, to.node);
        show(from, to.node);
        graph.edge(from.inside, to.inside);
        hold(from, to.inside);
    }

    /** The value as one of a class above its own; null when it is none. */
    Shape asSuper(Shape shape, IrClass target) {
        IrType type = shape.type == null ? null : Types.bound(shape.type);
        IrClass from = type == null ? null : Types.classOf(type);
        if (from == null || target == null) {
            return null;
        }
        if (Types.isArray(from)) {
            return from == target ? shape : null;
        }
        String name = types.name(target);
        if (types.name(from).equals(name)) {
            return shape;
        }
        if (!types.above(from).contains(name)) {
            return null;
        }
        Map<IrTypeParameter, Shape> env = arguments(shape, from);
        for (IrType each : from.getSuperTypes()) {
            IrClass above = Types.classOf(each);
            if (above != null && types.above(above).contains(name)) {
                Shape found = asSuper(fresh(each, env).at(shape.node), target);
                Shape inCode = found == null || project.type(from) == null ? null : superOf(from, name);
                for (int i = 0; inCode != null && i < Math.min(inCode.args.length, found.args.length); i++) {
                    link(inCode.args[i], found.args[i], parameters(from));
                }
                return found;
            }
        }
        return null;
    }

    /** What the methods of a class of the project give and take where a library knows them by a type above. */
    Shape superOf(IrClass type, String name) {
        Map<String, Shape> known = supers.computeIfAbsent(type, t -> new HashMap<>());
        if (known.containsKey(name)) {
            return known.get(name);
        }
        known.put(name, null);
        Shape found = null;
        for (IrType each : type.getSuperTypes()) {
            IrClass above = Types.classOf(each);
            if (above != null && types.above(above).contains(name)) {
                Shape at = fresh(each);
                found = types.name(above).equals(name) ? at : named(at, above, name);
                break;
            }
        }
        known.put(name, found);
        return found;
    }

    private Shape named(Shape shape, IrClass from, String name) {
        for (IrType each : from.getSuperTypes()) {
            IrClass above = Types.classOf(each);
            if (above != null && types.above(above).contains(name)) {
                Shape at = fresh(each, env(shape, from)).at(shape.node);
                return types.name(above).equals(name) ? at : named(at, above, name);
            }
        }
        return null;
    }

    /** What the code of a class says it is above, and what one object of it is there, are the same but for the {@code params} of the class. */
    private void link(Shape inCode, Shape one, List<IrTypeParameter> params) {
        if (inCode.type != null && params.contains(Types.parameter(inCode.type))) {
            onto(one, inCode);
        } else if (inCode.args.length == 0 || inCode.args.length != one.args.length) {
            flow(inCode, one);
            flow(one, inCode);
        } else {
            edge(inCode, one);
            edge(one, inCode);
            for (int i = 0; i < one.args.length; i++) {
                link(inCode.args[i], one.args[i], params);
            }
        }
    }

    /** The value goes from one place to another. */
    void flow(Shape from, Shape to) {
        if (from == null || to == null || from == to) {
            return;
        }
        edge(from, to);
        if (to.args.length == 0) {
            show(from, to.node);
            graph.edge(from.inside, to.inside);
            hold(from, to.inside);
            return;
        }
        if (from.args.length == 0 && (from.type == null || Types.classOf(Types.bound(from.type)) == null || project.type(from.type) == null)) {
            boolean isKnown = from.inside != Graph.NONE;
            for (Shape arg : to.args) {
                spread(isKnown ? from.inside : from.node, arg, isKnown ? Graph.SHOWN : MAYBE_INSIDE);
            }
            return;
        }
        IrClass type = to.type == null ? null : Types.classOf(Types.bound(to.type));
        Shape at = type != null && Types.isArray(type) ? from : asSuper(from, type);
        if (at == null) {
            // Down, by a cast.
            IrClass below = from.type == null ? null : Types.classOf(Types.bound(from.type));
            Shape down = below == null || Types.isArray(below) ? null : asSuper(to, below);
            parts(from, down != null ? down : to, below);
            return;
        }
        parts(at, to, type);
    }

    /** A collection that is read only: {@code List<out T>}. */
    boolean onlyGives(IrType type) {
        IrClass of = type == null ? null : Types.classOf(Types.bound(type));
        List<IrTypeParameter> params = of == null ? List.of() : of.getTypeParameters();
        return !params.isEmpty() && params.get(params.size() - 1).getVariance() == Variance.OUT_VARIANCE
                && COLLECTIONS.stream().anyMatch(c -> types.isSubtype(type, c));
    }

    private void parts(Shape from, Shape to, IrClass type) {
        for (int i = 0; i < Math.min(from.args.length, to.args.length); i++) {
            Variance variance = type == null || i >= type.getTypeParameters().size() ? Variance.INVARIANT
                    : type.getTypeParameters().get(i).getVariance();
            boolean isBoth = isUnsafe && type != null && project.type(type) != null;
            if (variance != Variance.IN_VARIANCE || isBoth) {
                flow(from.args[i], to.args[i]);
            }
            // Through a list that can be changed, a value goes both ways.
            if (variance != Variance.OUT_VARIANCE || isBoth || areAllWritten && (onlyGives(from.type) || onlyGives(to.type))) {
                flow(to.args[i], from.args[i]);
            }
        }
    }

    private void spread(int from, Shape to, int marks) {
        if (to.type != null && isUnmarked(to.type)) {
            return;
        }
        graph.edge(from, to.node, marks);
        graph.edge(from, to.inside, marks);
        for (Shape arg : to.args) {
            spread(from, arg, marks);
        }
    }

    /** The node gets what each part of a value has. */
    private void hold(Shape shape, int node) {
        for (Shape arg : shape.args) {
            graph.edge(arg.node, node, Graph.SHOWN);
            graph.edge(arg.inside, node, Graph.SHOWN);
            hold(arg, node);
        }
    }

    /** The node gets what the parts of a value would show. */
    void show(Shape shape, int node) {
        for (Shape arg : shape.args) {
            graph.edge(arg.node, node, Graph.SHOWN);
            show(arg, node);
        }
    }

    /** A place that gets what any of them has. */
    Shape join(IrType type, List<Shape> all) {
        List<Shape> given = new ArrayList<>(all);
        given.removeIf(s -> s == null || s.node == Graph.NONE && s.args.length == 0);
        if (given.isEmpty()) {
            return none(type);
        }
        Shape result = fresh(type);
        if (result.node == Graph.NONE) {
            return result;
        }
        given.forEach(s -> flow(s, result));
        return result;
    }
}
