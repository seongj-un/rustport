import java.util.ArrayDeque;
import java.util.ArrayList;
import java.util.BitSet;
import java.util.Deque;
import java.util.HashMap;
import java.util.LinkedHashMap;
import java.util.LinkedHashSet;
import java.util.List;
import java.util.Map;
import java.util.Set;
import javax.lang.model.element.Element;
import javax.lang.model.type.ArrayType;
import javax.lang.model.type.DeclaredType;
import javax.lang.model.type.TypeKind;
import javax.lang.model.type.TypeMirror;
import javax.lang.model.type.TypeVariable;

/**
 * The places of a container that the program names by types that do not say
 * the same: the elements of a {@code Box<String>[]} that goes on as an
 * {@code Object[]} or a {@code T[]}, and what a {@code List<?>} holds that
 * came back out of an {@code Object}. What goes in by one name comes out by
 * every other, so once all names are known each value is given to all of them.
 */
final class SamePlace {
    /** Values given to names, and steps to find those: without an end they could be the square of the program. */
    private static final int MOST_GIVEN = 1_000_000;
    private static final int MOST_STEPS = 200_000_000;

    private record Put(Shapes.Shape value, int place) {}

    /** One place with everything that is known to go in and out of it. */
    private static final class Place {
        /** One shape for the values of a type, and one for the names of a type without arguments. */
        final Map<Object, Shapes.Shape> values = new LinkedHashMap<>();
        final Map<Object, Shapes.Shape> plain = new LinkedHashMap<>();
        final List<Shapes.Shape> named = new ArrayList<>();
        final List<Shapes.Shape> put = new ArrayList<>();
        final BitSet names = new BitSet();
    }

    private final Shapes shapes;
    private final Graph graph;
    /** The places of containers: elements of arrays and type arguments. */
    private final BitSet places = new BitSet();
    private final List<Put> puts = new ArrayList<>();
    /** Where a put went to in the round before. */
    private final Map<Integer, Place> placeOf = new HashMap<>();
    /** The other names of a place, by arrays of another type. */
    private final Map<Integer, List<Shapes.Shape>> names = new HashMap<>();
    /** The values that a place was found in, by a type that does not say where it came from. */
    private final Map<Integer, List<Integer>> foundIn = new HashMap<>();
    /** The places in a value whose type does not name them. */
    private final Map<Integer, List<Shapes.Shape>> hidden = new HashMap<>();
    /** What stands for a type parameter of the program. */
    private final Map<Element, List<Shapes.Shape>> uses = new HashMap<>();
    private boolean closing;
    private int given;
    private int steps;

    SamePlace(Shapes shapes, Graph graph) {
        this.shapes = shapes;
        this.graph = graph;
    }

    /** The shape is a type argument or the element of an array. */
    void isPlace(Shapes.Shape shape) {
        if (shape.node() != Graph.NONE) {
            places.set(shape.node());
        }
    }

    void puts(Shapes.Shape value, Shapes.Shape place) {
        if (!closing && place.node() != Graph.NONE && places.get(place.node()) && value.node() != Graph.NONE) {
            puts.add(new Put(value, place.node()));
        }
    }

    /** Two arrays are one: their elements are the same places. */
    void isAlso(Shapes.Shape a, Shapes.Shape b) {
        if (!key(a.type()).equals(key(b.type()))) {
            name(a, b);
            name(b, a);
        }
    }

    private void name(Shapes.Shape of, Shapes.Shape other) {
        if (of.node() != Graph.NONE && other.node() != Graph.NONE) {
            add(names, of.node(), other);
            graph.mark(of.node(), Graph.NAMED);
        }
    }

    void isFoundIn(Shapes.Shape place, int value) {
        if (value != Graph.NONE && place.node() != Graph.NONE) {
            add(foundIn, place.node(), value);
            graph.mark(place.node(), Graph.NAMED);
        }
    }

    void isHiddenIn(Shapes.Shape place, int value) {
        if (value != Graph.NONE && place.node() != Graph.NONE) {
            add(hidden, value, place);
        }
    }

    void standsFor(Shapes.Shape arg, Element param) {
        uses.computeIfAbsent(param, p -> new ArrayList<>(1)).add(arg);
    }

    private static <K, T> void add(Map<K, List<T>> all, K key, T one) {
        all.computeIfAbsent(key, n -> new ArrayList<>(1)).add(one);
    }

    /** What two types have to have in common to say the same. */
    private Object key(TypeMirror type) {
        TypeMirror core = shapes.core(type);
        if (core instanceof ArrayType array) {
            return List.of(TypeKind.ARRAY, key(array.getComponentType()));
        }
        if (core instanceof DeclaredType declared) {
            List<Object> all = new ArrayList<>(List.of(declared.asElement()));
            Shapes.arguments(declared).forEach(a -> all.add(key(a)));
            return all;
        }
        return core instanceof TypeVariable param ? param.asElement() : core.getKind();
    }

    /** Gives each value to every name of the place it was put in; false when that would take too long. */
    boolean close() {
        closing = true;
        boolean more = puts.stream().anyMatch(p -> graph.has(p.place(), Graph.NAMED));
        while (more && !isTooMuch()) {
            more = round();
        }
        graph.forgetBackwards();
        return !isTooMuch();
    }

    private boolean isTooMuch() {
        return given > MOST_GIVEN || steps > MOST_STEPS;
    }

    /** One value given to a place that holds others may give those a new name: then there is another round. */
    private boolean round() {
        graph.readBackwards();
        Map<Integer, List<Integer>> byPlace = new LinkedHashMap<>();
        for (int i = 0; i < puts.size(); i++) {
            if (graph.has(puts.get(i).place(), Graph.NAMED)) {
                add(byPlace, puts.get(i).place(), i);
            }
        }
        boolean more = false;
        BitSet seen = new BitSet();
        for (int start : byPlace.keySet()) {
            if (!seen.get(start) && !isTooMuch()) {
                List<Integer> here = new ArrayList<>();
                Set<Shapes.Shape> others = new LinkedHashSet<>();
                namesOf(start, seen, byPlace, here, others);
                more |= give(here, others);
            }
        }
        return more;
    }

    private boolean give(List<Integer> here, Set<Shapes.Shape> others) {
        // What was two places before is one that starts anew.
        Set<Place> before = new LinkedHashSet<>();
        here.forEach(i -> before.add(placeOf.get(i)));
        before.remove(null);
        Place place = before.size() == 1 ? before.iterator().next() : new Place();
        int then = given;
        for (Shapes.Shape name : others) {
            if (!place.names.get(name.node())) {
                place.names.set(name.node());
                if (name.args().length > 0) {
                    place.named.add(name);
                    place.values.values().forEach(v -> gives(v, name));
                } else {
                    Shapes.Shape all = place.plain.get(key(name.type()));
                    if (all == null) {
                        all = shapes.fresh(name.type());
                        place.plain.put(key(name.type()), all);
                        for (Shapes.Shape value : place.put) {
                            gives(value, all);
                        }
                    }
                    gives(all, name);
                }
            }
        }
        for (int i : here) {
            if (placeOf.put(i, place) != place) {
                Shapes.Shape value = puts.get(i).value();
                place.put.add(value);
                place.plain.values().forEach(all -> gives(value, all));
                Shapes.Shape same = place.values.get(key(value.type()));
                if (same == null) {
                    same = shapes.fresh(value.type());
                    place.values.put(key(value.type()), same);
                    for (Shapes.Shape name : place.named) {
                        gives(same, name);
                    }
                }
                gives(value, same);
            }
        }
        return given > then;
    }

    private void gives(Shapes.Shape value, Shapes.Shape name) {
        given++;
        if (!isTooMuch() && shapes.mayBe(value, name)) {
            shapes.flow(value, name);
        }
    }

    /**
     * The other names of a place. Those that {@code start} itself goes by are
     * looked at once in a round, with all that is put {@code here} by any of
     * them.
     */
    private void namesOf(int start, BitSet seen, Map<Integer, List<Integer>> byPlace, List<Integer> here, Set<Shapes.Shape> others) {
        Deque<Integer> own = new ArrayDeque<>(List.of(start));
        Deque<Integer> found = new ArrayDeque<>();
        BitSet asked = new BitSet();
        seen.set(start);
        while (!own.isEmpty()) {
            int at = own.pop();
            here.addAll(byPlace.getOrDefault(at, List.of()));
            graph.names(at, next -> push(next, seen, own));
            asked.set(at);
            found.push(at);
        }
        BitSet lookedIn = new BitSet();
        while (!found.isEmpty() && !isTooMuch()) {
            int at = found.pop();
            Set<Shapes.Shape> more = new LinkedHashSet<>();
            names.getOrDefault(at, List.of()).forEach(name -> withUses(name, more));
            foundIn.getOrDefault(at, List.of()).forEach(value -> cameFrom(value, lookedIn, more));
            for (Shapes.Shape each : more) {
                others.add(each);
                push(each.node(), asked, found);
            }
            graph.names(at, next -> push(next, asked, found));
        }
    }

    private void push(int node, BitSet asked, Deque<Integer> queue) {
        steps++;
        if (node != Graph.NONE && !asked.get(node)) {
            asked.set(node);
            queue.push(node);
        }
    }

    /** A {@code T} is a place of everything that stands for it. */
    private void withUses(Shapes.Shape name, Set<Shapes.Shape> all) {
        Deque<Shapes.Shape> queue = new ArrayDeque<>(List.of(name));
        while (!queue.isEmpty()) {
            Shapes.Shape at = queue.pop();
            steps++;
            if (all.add(at) && shapes.core(at.type()) instanceof TypeVariable param) {
                uses.getOrDefault(param.asElement(), List.of()).forEach(queue::push);
            }
        }
    }

    /** The places in everything that the value may be. */
    private void cameFrom(int value, BitSet asked, Set<Shapes.Shape> all) {
        Deque<Integer> queue = new ArrayDeque<>();
        push(value, asked, queue);
        while (!queue.isEmpty() && !isTooMuch()) {
            int at = queue.pop();
            hidden.getOrDefault(at, List.of()).forEach(place -> withUses(place, all));
            graph.sources(at, from -> push(from, asked, queue));
        }
    }
}
