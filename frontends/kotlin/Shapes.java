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
    /** Marks that go on to the parts of a value of an unknown type. */
    private static final int INSIDE = Graph.TEXT | Graph.HASH;

    /** {@code args}: one for each type argument of the class, or the element of an array. */
    record Shape(IrType type, int node, Shape[] args) {
        Shape at(int other) {
            return new Shape(type, other, args);
        }

        /** What an array holds. */
        Shape element() {
            return args[0];
        }
    }

    private static final Shape[] EMPTY = {};
    static final Map<IrTypeParameter, Shape> NOTHING = Map.of();

    final Graph graph = new Graph();
    private final Project project;
    private final Types types;
    /** By a class of the project and the name of one above it: what the class gives for its type parameters. */
    private final Map<IrClass, Map<String, Shape>> supers = new HashMap<>();
    /** The type parameters whose bound is being written out. */
    private final Set<IrTypeParameter> bounded = new HashSet<>();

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

    /** Whether each value of the type is a number or a text itself. */
    static boolean isUnmarked(IrType type) {
        return Types.unboxed(type) != null || Types.isString(type) || Types.isUnit(type) || Types.isNothing(type);
    }

    /** New places for a value of the type; {@code env} has those of the type parameters that are known. */
    Shape fresh(IrType type, Map<IrTypeParameter, Shape> env) {
        if (type == null) {
            return new Shape(null, graph.node(), EMPTY);
        }
        Shape known = Types.parameter(type) == null ? null : env.get(Types.parameter(type));
        if (known != null) {
            return known;
        }
        if (isUnmarked(type)) {
            return new Shape(type, Types.isFlexible(type) ? graph.node() : Graph.NONE, EMPTY);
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
            args[i] = fresh(given.get(i), env);
        }
        if (opens) {
            bounded.remove(param);
        }
        return new Shape(type, graph.node(), args.length == 0 ? EMPTY : args);
    }

    /** The type parameters of the class of a value with their places; {@code self} has them for its class or one below. */
    Map<IrTypeParameter, Shape> env(Shape self, IrClass of) {
        Shape at = asSuper(self, of);
        Map<IrTypeParameter, Shape> env = new HashMap<>();
        for (int i = 0; at != null && i < at.args.length && i < of.getTypeParameters().size(); i++) {
            env.put(of.getTypeParameters().get(i), at.args[i]);
        }
        return env;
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
        Map<IrTypeParameter, Shape> env = new HashMap<>();
        for (int i = 0; i < shape.args.length && i < from.getTypeParameters().size(); i++) {
            env.put(from.getTypeParameters().get(i), shape.args[i]);
        }
        for (IrType each : from.getSuperTypes()) {
            IrClass above = Types.classOf(each);
            if (above != null && types.above(above).contains(name)) {
                Shape found = asSuper(fresh(each, env).at(shape.node), target);
                if (found != null && project.type(from) != null) {
                    link(superOf(from, name), found);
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

    /** The arguments of two values of one class are the same places. */
    private void link(Shape one, Shape other) {
        for (int i = 0; one != null && i < Math.min(one.args.length, other.args.length); i++) {
            flow(one.args[i], other.args[i]);
            flow(other.args[i], one.args[i]);
        }
    }

    /** The value goes from one place to another. */
    void flow(Shape from, Shape to) {
        if (from == null || to == null || from == to) {
            return;
        }
        graph.edge(from.node, to.node);
        if (to.args.length == 0) {
            show(from, to.node);
            return;
        }
        if (from.args.length == 0 && (from.type == null || Types.classOf(Types.bound(from.type)) == null || project.type(from.type) == null)) {
            for (Shape arg : to.args) {
                spread(from.node, arg);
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

    private void parts(Shape from, Shape to, IrClass type) {
        for (int i = 0; i < Math.min(from.args.length, to.args.length); i++) {
            Variance variance = type == null || i >= type.getTypeParameters().size() ? Variance.INVARIANT
                    : type.getTypeParameters().get(i).getVariance();
            if (variance != Variance.IN_VARIANCE) {
                flow(from.args[i], to.args[i]);
            }
            // Through a list that can be changed, a value goes both ways.
            if (variance != Variance.OUT_VARIANCE) {
                flow(to.args[i], from.args[i]);
            }
        }
    }

    private void spread(int from, Shape to) {
        graph.edge(from, to.node, INSIDE);
        for (Shape arg : to.args) {
            spread(from, arg);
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
