import java.util.ArrayList;
import java.util.Arrays;
import java.util.List;

/**
 * Where values go: a node for every place a value can be (a field, a
 * parameter, an element of a collection), an edge for every place it moves on
 * to. A mark set where a value is made reaches every place the value can. An
 * edge may hold marks back. Each node is visited once a mark, so the time is
 * linear in the nodes and edges.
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
    /** A collection that fails on a null: one of {@code List.of}, a TreeMap. */
    static final int REFUSES = 32;
    static final int ALL = 63;
    /** What a container shows of what it holds. */
    static final int SHOWN = ORDER | TEXT | HASH;

    /** The node of a value that never has a mark: a number, a literal. */
    static final int NONE = -1;

    private int nodes;
    private int edges;
    /** The first edge of a node, and of an edge the next one of its node; -1 ends it. */
    private int[] first = new int[1024];
    private int[] next = new int[1024];
    private int[] target = new int[1024];
    private byte[] lets = new byte[1024];
    private byte[] marks = new byte[1024];
    /** Why a node has ORDER, TEXT or HASH: a place in {@code reasons}. */
    private final int[][] why = {new int[1024], new int[1024], new int[1024]};
    private final List<String> reasons = new ArrayList<>();
    private int[] queue = new int[1024];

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
        if (from == NONE || to == NONE || from == to) {
            return;
        }
        if (edges == next.length) {
            next = Arrays.copyOf(next, edges * 2);
            target = Arrays.copyOf(target, edges * 2);
            lets = Arrays.copyOf(lets, edges * 2);
        }
        target[edges] = to;
        lets[edges] = (byte) marks;
        next[edges] = first[from];
        first[from] = edges++;
        for (int mark = 1; mark <= REFUSES; mark <<= 1) {
            if ((marks & mark) != 0 && has(from, mark)) {
                spread(to, mark, reason(from, mark));
            }
        }
    }

    /** A node that gets what both have. */
    int either(int a, int b) {
        int node = node();
        edge(a, node);
        edge(b, node);
        return node;
    }

    /** A node that gets what {@code from} has but the marks held back. */
    int without(int from, int marks) {
        if (from == NONE) {
            return NONE;
        }
        int node = node();
        edge(from, node, ALL & ~marks);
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
            default -> null;
        };
    }

    private void spread(int start, int mark, int reason) {
        if (has(start, mark)) {
            return;
        }
        int[] of = reasonsOf(mark);
        int waiting = 0;
        queue[waiting++] = start;
        marks[start] |= (byte) mark;
        while (waiting > 0) {
            int node = queue[--waiting];
            if (of != null) {
                of[node] = reason;
            }
            for (int edge = first[node]; edge != -1; edge = next[edge]) {
                int to = target[edge];
                if ((lets[edge] & mark) != 0 && (marks[to] & mark) == 0) {
                    marks[to] |= (byte) mark;
                    if (waiting == queue.length) {
                        queue = Arrays.copyOf(queue, waiting * 2);
                    }
                    queue[waiting++] = to;
                }
            }
        }
    }
}
