import java.util.ArrayList;
import java.util.HashMap;
import java.util.HashSet;
import java.util.List;
import java.util.Map;
import java.util.Set;
import java.util.function.IntBinaryOperator;

/**
 * What is known about names at one point of a method, more than their
 * declarations say: after {@code if (x == null) return;} the name {@code x}
 * has the node of a value that is not null. A name without an entry has what
 * its declaration has, so forgetting is always right.
 *
 * <p>A key is a local ({@code v3}), a field of one ({@code v3.7}), of this
 * object ({@code this.7}) or of a class ({@code s7}); a field that can be set
 * again has a {@code !}. {@code v3@Item} says that {@code v3} is an Item.
 */
final class Known {
    private static final Integer ABSENT = Integer.MIN_VALUE;

    /** What a branch leaves behind: the names it touched, with their nodes at its end. */
    record End(Map<String, Integer> touched, boolean dead) {}

    private record Change(String key, Integer before) {}

    private final Map<String, Integer> nodes = new HashMap<>();
    /** The keys with a field that can be set again, and the keys that start with a name. */
    private final Set<String> settable = new HashSet<>();
    private final Map<String, Set<String>> under = new HashMap<>();
    private final List<Change> changes = new ArrayList<>();
    /** Makes a node that has what either of two has. */
    private final IntBinaryOperator either;
    /** The code here is never reached. */
    boolean dead;

    Known(IntBinaryOperator either) {
        this.either = either;
    }

    Integer get(String key) {
        return key == null ? null : nodes.get(key);
    }

    void put(String key, int node) {
        if (key != null) {
            change(key, node);
        }
    }

    /** The name gets another value. */
    void assign(String key, int node) {
        forget(key);
        put(key, node);
    }

    void forget(String key) {
        String root = root(key);
        if (!root.equals(key)) {
            change(key, ABSENT);
            return;
        }
        Set<String> keys = under.get(root);
        if (keys != null) {
            List.copyOf(keys).forEach(k -> change(k, ABSENT));
        }
    }

    /** Other code ran: it may have set any field. */
    void forgetFields() {
        if (!settable.isEmpty()) {
            List.copyOf(settable).forEach(k -> change(k, ABSENT));
        }
    }

    void forget(End end) {
        end.touched().keySet().forEach(k -> change(k, ABSENT));
    }

    /** Runs {@code code} and takes back what it learned. */
    End branch(Runnable code) {
        int start = changes.size();
        boolean before = dead;
        code.run();
        Map<String, Integer> touched = new HashMap<>();
        for (int i = start; i < changes.size(); i++) {
            String key = changes.get(i).key();
            touched.put(key, nodes.getOrDefault(key, ABSENT));
        }
        while (changes.size() > start) {
            Change last = changes.remove(changes.size() - 1);
            set(last.key(), last.before());
        }
        End end = new End(touched, dead);
        dead = before;
        return end;
    }

    /** Goes on from the ends of branches: what is known in all of them is known. */
    void join(End... ends) {
        List<End> alive = new ArrayList<>();
        Set<String> keys = new HashSet<>();
        for (End end : ends) {
            if (!end.dead()) {
                alive.add(end);
                keys.addAll(end.touched().keySet());
            }
        }
        if (alive.isEmpty()) {
            dead = true;
            return;
        }
        for (String key : keys) {
            Integer now = nodes.getOrDefault(key, ABSENT);
            Integer all = null;
            for (End end : alive) {
                Integer here = end.touched().getOrDefault(key, now);
                boolean none = here.equals(ABSENT) || ABSENT.equals(all);
                all = none ? ABSENT : all == null || all.equals(here) ? here : Integer.valueOf(either.applyAsInt(all, here));
            }
            change(key, all);
        }
    }

    private void change(String key, Integer node) {
        Integer before = nodes.getOrDefault(key, ABSENT);
        if (!before.equals(node)) {
            changes.add(new Change(key, before));
            set(key, node);
        }
    }

    private void set(String key, Integer node) {
        if (node.equals(ABSENT)) {
            nodes.remove(key);
            settable.remove(key);
            under.get(root(key)).remove(key);
        } else {
            nodes.put(key, node);
            under.computeIfAbsent(root(key), r -> new HashSet<>()).add(key);
            if (key.indexOf('!') >= 0) {
                settable.add(key);
            }
        }
    }

    private static String root(String key) {
        for (int i = 0; i < key.length(); i++) {
            if (key.charAt(i) == '.' || key.charAt(i) == '@') {
                return key.substring(0, i);
            }
        }
        return key;
    }
}
