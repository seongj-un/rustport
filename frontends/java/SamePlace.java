import java.util.ArrayDeque;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.BitSet;
import java.util.Deque;
import java.util.HashMap;
import java.util.HashSet;
import java.util.LinkedHashMap;
import java.util.LinkedHashSet;
import java.util.List;
import java.util.Map;
import java.util.Set;
import java.util.stream.IntStream;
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
    /** The nodes of all of those: a type with many arguments has one for each. */
    private static final int MOST_LINKED = 4_000_000;
    private static final int MOST_STEPS = 200_000_000;

    /** Nodes of which each is asked for once: a new question costs nothing, however many nodes there are. */
    private static final class Asked {
        private int[] in = {};
        private int question;

        Asked again() {
            question++;
            return this;
        }

        boolean add(int node) {
            if (node >= in.length) {
                in = Arrays.copyOf(in, Math.max(node + 1, in.length * 2));
            }
            boolean isNew = in[node] != question;
            in[node] = question;
            return isNew;
        }
    }

    /** One place with everything that is known to go in and out of it. */
    private static final class Place {
        /** One shape for the values of a type, and one for the names of a type without arguments. */
        final Map<Object, Shapes.Shape> values = new LinkedHashMap<>();
        final Map<Object, Shapes.Shape> plain = new LinkedHashMap<>();
        final List<Shapes.Shape> named = new ArrayList<>();
        final List<Shapes.Shape> put = new ArrayList<>();
        final Set<Integer> names = new HashSet<>();
    }

    private final Shapes shapes;
    private final Graph graph;
    /**
     * Every value with the node it goes to. Only when all is read is it known
     * which nodes are names of a place: the {@code T} of a call is one when
     * the array it got has another name.
     */
    private Shapes.Shape[] put = new Shapes.Shape[1024];
    private int[] putIn = new int[1024];
    private int puts;
    /** Where a put went to in the round before. */
    private final Map<Integer, Place> placeOf = new HashMap<>();
    /** The other names of a place, by arrays of another type. */
    private final Map<Integer, List<Shapes.Shape>> names = new HashMap<>();
    /** The values that a place was found in, by a type that does not say where it came from. */
    private final Map<Integer, List<Integer>> foundIn = new HashMap<>();
    /** The places in a value whose type does not name them. */
    private final Map<Integer, List<Shapes.Shape>> hidden = new HashMap<>();
    /** The nodes for what a class names above it, which every value of the class has. */
    private final BitSet ofClasses = new BitSet();
    /** What stands for a type parameter of the program. */
    private final Map<Element, List<Shapes.Shape>> uses = new HashMap<>();
    private final Asked asked = new Asked();
    private final Asked lookedIn = new Asked();
    /** Set once all is read. */
    private Shapes.Shape none;
    private int given;
    private int linked;
    private long steps;

    SamePlace(Shapes shapes, Graph graph) {
        this.shapes = shapes;
        this.graph = graph;
    }

    void puts(Shapes.Shape value, Shapes.Shape place) {
        if (none != null || place.node() == Graph.NONE || value.node() == Graph.NONE) {
            return;
        }
        if (puts == put.length) {
            put = Arrays.copyOf(put, puts * 2);
            putIn = Arrays.copyOf(putIn, puts * 2);
        }
        put[puts] = value;
        putIn[puts++] = place.node();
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

    /** What is hidden in the node is so in every value that holds it. */
    void isOfClass(int node) {
        ofClasses.set(node);
    }

    void standsFor(Shapes.Shape arg, Element param) {
        uses.computeIfAbsent(param, p -> new ArrayList<>(1)).add(arg);
    }

    private static <K, T> void add(Map<K, List<T>> all, K key, T one) {
        all.computeIfAbsent(key, n -> new ArrayList<>(1)).add(one);
    }

    /** What two types have to have in common to say the same. */
    private Object key(TypeMirror type) {
        return key(type, new ArrayList<>());
    }

    /** {@code around} are the captured types whose bounds this one is in. */
    private Object key(TypeMirror type, List<Element> around) {
        int outside = around.size();
        TypeMirror core = shapes.core(type, around);
        Object key = core.getKind();
        if (core instanceof ArrayType array) {
            key = List.of(TypeKind.ARRAY, key(array.getComponentType(), around));
        } else if (core instanceof DeclaredType declared) {
            List<Object> all = new ArrayList<>(List.of(declared.asElement()));
            Shapes.arguments(declared).forEach(a -> all.add(key(a, around)));
            key = all;
        } else if (Shapes.isCaptured(core)) {
            // Every use of a type captures its own: how far out it is says the same of all of them.
            key = around.size() - around.indexOf(((TypeVariable) core).asElement());
        } else if (core instanceof TypeVariable param) {
            key = param.asElement();
        }
        around.subList(outside, around.size()).clear();
        return key;
    }

    /** Gives each value to every name of the place it was put in; false when that would take too long. */
    boolean close(TypeMirror nothing) {
        none = shapes.none(nothing);
        boolean more = IntStream.range(0, graph.size()).anyMatch(node -> graph.has(node, Graph.NAMED));
        while (more && !isTooMuch()) {
            more = round();
        }
        graph.forgetBackwards();
        put = new Shapes.Shape[0];
        return !isTooMuch();
    }

    private boolean isTooMuch() {
        return given > MOST_GIVEN || linked > MOST_LINKED || steps > MOST_STEPS;
    }

    /** One value given to a place that holds others may give those a new name: then there is another round. */
    private boolean round() {
        steps += graph.size();
        graph.readBackwards();
        Map<Integer, List<Integer>> byPlace = new LinkedHashMap<>();
        for (int i = 0; i < puts; i++) {
            if (graph.has(putIn[i], Graph.NAMED)) {
                add(byPlace, putIn[i], i);
            }
        }
        // The code of a List<T> may put a null in: no value goes to the place, but its mark does.
        for (int node = 0; node < graph.size(); node++) {
            if (graph.has(node, Graph.NAMED) && graph.has(node, Graph.PUT)) {
                byPlace.putIfAbsent(node, List.of());
            }
        }
        boolean more = false;
        BitSet seen = new BitSet();
        for (int start : byPlace.keySet()) {
            if (!seen.get(start) && !isTooMuch()) {
                List<Integer> here = new ArrayList<>();
                Set<Shapes.Shape> others = new LinkedHashSet<>();
                namesOf(start, seen, byPlace, here, others);
                more |= !here.isEmpty() && give(here, others);
                more |= graph.has(start, Graph.PUT) && givesNull(others);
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
            if (isTooMuch()) {
                break;
            }
            if (place.names.add(name.node())) {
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
            if (isTooMuch()) {
                break;
            }
            if (placeOf.put(i, place) != place) {
                Shapes.Shape value = put[i];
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

    private boolean givesNull(Set<Shapes.Shape> others) {
        int then = given;
        for (Shapes.Shape name : others) {
            if (name.node() != Graph.NONE && !graph.has(name.node(), Graph.PUT)) {
                gives(none, name);
            }
        }
        return given > then;
    }

    private void gives(Shapes.Shape value, Shapes.Shape name) {
        // Past the limit nothing is counted: the number would come round to less than none.
        if (isTooMuch()) {
            return;
        }
        given++;
        if (shapes.mayBe(value, name)) {
            linked += Math.max(value.size(), name.size());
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
        asked.again();
        lookedIn.again();
        seen.set(start);
        while (!own.isEmpty()) {
            int at = own.pop();
            here.addAll(byPlace.getOrDefault(at, List.of()));
            graph.names(at, next -> {
                steps++;
                if (!seen.get(next)) {
                    seen.set(next);
                    own.push(next);
                }
            });
            push(at, asked, found);
        }
        while (!found.isEmpty() && !isTooMuch()) {
            int at = found.pop();
            Set<Shapes.Shape> more = new LinkedHashSet<>();
            names.getOrDefault(at, List.of()).forEach(name -> withUses(name, more));
            foundIn.getOrDefault(at, List.of()).forEach(value -> cameFrom(value, more));
            for (Shapes.Shape each : more) {
                others.add(each);
                push(each.node(), asked, found);
            }
            graph.names(at, next -> push(next, asked, found));
        }
    }

    private void push(int node, Asked asked, Deque<Integer> queue) {
        steps++;
        if (node != Graph.NONE && asked.add(node)) {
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
    private void cameFrom(int value, Set<Shapes.Shape> all) {
        Deque<Integer> queue = new ArrayDeque<>();
        push(value, lookedIn, queue);
        while (!queue.isEmpty() && !isTooMuch()) {
            int at = queue.pop();
            hidden.getOrDefault(at, List.of()).forEach(place -> withUses(place, all));
            boolean isClass = ofClasses.get(at);
            graph.sources(at, (from, isHeld) -> {
                if (!isHeld && !isClass || ofClasses.get(from)) {
                    push(from, lookedIn, queue);
                }
            });
        }
    }
}
