import java.util.ArrayList;
import java.util.Arrays;
import java.util.List;
import java.util.function.IntConsumer;

/**
 * Where values go: a node for every place a value can be (a field, a
 * parameter, an element of a collection), an edge for every place it moves on
 * to. A mark set where a value is made reaches every place the value can. An
 * edge may hold marks back. Each node is visited once a mark, so the time is
 * linear in the nodes and edges.
 *
 * <p>A mark has a second form for a value whose type does not say what it
 * holds, like the {@code Object} a list is given as: something in it has the
 * mark. It goes along with the value until a type names the content again.
 */
final class Graph {
    /** The value can be null. */
    static final int NULL = 1;
    /** A collection whose order differs from run to run. */
    static final int ORDER = 2;
    /** A collection that cannot be changed. */
    static final int FIXED = 4;
    /** A value whose text differs from run to run: the {@code toString} of Object. */
    static final int TEXT = 8;
    /** A value whose hash code differs from run to run: the {@code hashCode} of Object. */
    static final int HASH = 16;
    /** A collection or a comparator that fails on a null: one of {@code List.of}, a TreeMap, {@code naturalOrder()}. */
    static final int REFUSES = 32;
    /** A comparator that fails whatever it gets: what it compares has a null key. No comparator is a collection. */
    static final int FAILS = FIXED;
    /** A value of a type parameter: null where the argument says so, which its own class does not see. */
    static final int OPEN = 64;
    static final int ALL = 127;
    /** The null is there for certain. NULL alone is also where the frontend cannot tell. */
    static final int PUT = NULL << 7;
    /** A place of a container that {@link SamePlace} has other names of. It goes from one name of a place to another only. */
    static final int NAMED = 1 << 14;
    /** What a container shows of what it holds. */
    static final int SHOWN = ORDER | TEXT | HASH;
    /** How far the second form of a mark is from the first. */
    private static final int HELD = 7;

    /** The node of a value that never has a mark: a number, a literal. */
    static final int NONE = -1;

    private int nodes;
    private int edges;
    /** The first edge of a node, and of an edge the next one of its node; -1 ends it. */
    private int[] first = new int[1024];
    private int[] next = new int[1024];
    private int[] target = new int[1024];
    /** The marks an edge lets through, and what it makes of them: how far it moves them up. */
    private short[] lets = new short[1024];
    private byte[] moves = new byte[1024];
    private short[] marks = new short[1024];
    /** Why a node has ORDER, TEXT or HASH, for itself and for what it holds: a place in {@code reasons}. */
    private final int[][] why = new int[6][1024];
    private final List<String> reasons = new ArrayList<>();
    private int[] queue = new int[1024];
    private short[] queued = new short[1024];
    /** The edges the other way round: the last one to a node, the next one to it, and where it comes from. */
    private int[] into = {};
    private int[] nextInto = {};
    private int[] source = {};

    int node() {
        if (nodes == first.length) {
            first = Arrays.copyOf(first, nodes * 2);
            marks = Arrays.copyOf(marks, nodes * 2);
            for (int i = 0; i < why.length; i++) {
                why[i] = Arrays.copyOf(why[i], nodes * 2);
            }
        }
        first[nodes] = -1;
        return nodes++;
    }

    void edge(int from, int to) {
        edge(from, to, ALL);
    }

    void edge(int from, int to, int marks) {
        edge(from, to, marks | marks << HELD, 0);
    }

    /** Two names of one place: what either gets, both have. */
    void same(int a, int b) {
        edge(a, b, ALL | ALL << HELD | NAMED, 0);
        edge(b, a, ALL | ALL << HELD | NAMED, 0);
    }

    /** What goes in by {@code name} is in the place too, but of its marks only the text and the order go there. */
    void alsoNamed(int name, int place) {
        edge(name, place, SHOWN | SHOWN << HELD | NAMED, 0);
        edge(place, name, NAMED, 0);
    }

    /** The nodes that are known to be the same place as {@code node}. */
    void names(int node, IntConsumer each) {
        for (int edge = first[node]; edge != -1; edge = next[edge]) {
            if ((lets[edge] & NAMED) != 0) {
                each.accept(target[edge]);
            }
        }
    }

    /** Makes ready for {@link #sources}: edges that are made later are not in there. */
    void readBackwards() {
        into = new int[nodes];
        Arrays.fill(into, -1);
        nextInto = new int[edges];
        source = new int[edges];
        for (int node = 0; node < nodes; node++) {
            for (int edge = first[node]; edge != -1; edge = next[edge]) {
                source[edge] = node;
                nextInto[edge] = into[target[edge]];
                into[target[edge]] = edge;
            }
        }
    }

    void forgetBackwards() {
        into = new int[0];
        nextInto = into;
        source = into;
    }

    /** Where the values at a node come from, and what they are known to hold. */
    void sources(int node, Source each) {
        for (int edge = node < into.length ? into[node] : -1; edge != -1; edge = nextInto[edge]) {
            each.accept(source[edge], moves[edge] > 0 || moves[edge] == 0 && (lets[edge] & ALL) == 0);
        }
    }

    interface Source {
        void accept(int from, boolean isHeld);
    }

    /** {@code value} shows {@code part}, whose type says what it is. */
    void shows(int value, int part, int marks) {
        edge(part, value, marks, 0);
    }

    /** {@code value} holds {@code content}, and its type does not name it. */
    void holds(int value, int content) {
        edge(content, value, SHOWN << HELD, 0);
        edge(content, value, SHOWN, HELD);
    }

    /** {@code content} is named again: it can be anything {@code value} holds. */
    void held(int value, int content) {
        edge(value, content, SHOWN << HELD, 0);
        edge(value, content, SHOWN << HELD, -HELD);
    }

    private void edge(int from, int to, int marks, int moved) {
        if (from == NONE || to == NONE || from == to && moved == 0) {
            return;
        }
        if (edges == next.length) {
            next = Arrays.copyOf(next, edges * 2);
            target = Arrays.copyOf(target, edges * 2);
            lets = Arrays.copyOf(lets, edges * 2);
            moves = Arrays.copyOf(moves, edges * 2);
        }
        target[edges] = to;
        lets[edges] = (short) marks;
        moves[edges] = (byte) moved;
        next[edges] = first[from];
        first[from] = edges++;
        for (int left = this.marks[from] & marks; left != 0; left &= left - 1) {
            int mark = Integer.lowestOneBit(left);
            spread(to, moved(mark, moved), reason(from, mark));
        }
    }

    private static int moved(int mark, int by) {
        return by < 0 ? mark >> -by : mark << by;
    }

    /** A node that gets what both have. */
    int either(int a, int b) {
        int node = node();
        edge(a, node);
        edge(b, node);
        return node;
    }

    /** A node of the same value where it is known not to be null. */
    int withoutNull(int from) {
        if (from == NONE) {
            return NONE;
        }
        int node = node();
        edge(from, node, ALL & ~(NULL | OPEN));
        return node;
    }

    void mark(int node, int mark) {
        mark(node, mark, "");
    }

    void mark(int node, int mark, String reason) {
        if (node != NONE && !has(node, mark)) {
            reasons.add(reason);
            spread(node, mark, reasons.size() - 1);
        }
        if (node != NONE && mark == NULL) {
            spread(node, PUT, 0);
        }
    }

    /** As far as the frontend can tell the value may be null. */
    void mayBeNull(int node) {
        if (node != NONE) {
            spread(node, NULL, 0);
        }
    }

    /** All nodes so far are below this one. */
    int size() {
        return nodes;
    }

    boolean has(int node, int mark) {
        return node != NONE && (marks[node] & mark) != 0;
    }

    /** Why the node has the mark. */
    String why(int node, int mark) {
        return reasons.get(reason(node, mark));
    }

    private int reason(int node, int mark) {
        int[] of = reasonsOf(mark);
        return of == null ? 0 : of[node];
    }

    private int[] reasonsOf(int mark) {
        return switch (mark) {
            case ORDER -> why[0];
            case TEXT -> why[1];
            case HASH -> why[2];
            case ORDER << HELD -> why[3];
            case TEXT << HELD -> why[4];
            case HASH << HELD -> why[5];
            default -> null;
        };
    }

    private void spread(int start, int mark, int reason) {
        if (has(start, mark)) {
            return;
        }
        int waiting = 0;
        queue[waiting] = start;
        queued[waiting++] = (short) mark;
        marks[start] |= (short) mark;
        while (waiting > 0) {
            int node = queue[--waiting];
            int now = queued[waiting];
            int[] of = reasonsOf(now);
            if (of != null) {
                of[node] = reason;
            }
            for (int edge = first[node]; edge != -1; edge = next[edge]) {
                int to = target[edge];
                int then = moved(now, moves[edge]);
                if ((lets[edge] & now) != 0 && (marks[to] & then) == 0) {
                    marks[to] |= (short) then;
                    if (waiting == queue.length) {
                        queue = Arrays.copyOf(queue, waiting * 2);
                        queued = Arrays.copyOf(queued, waiting * 2);
                    }
                    queue[waiting] = to;
                    queued[waiting++] = (short) then;
                }
            }
        }
    }
}
