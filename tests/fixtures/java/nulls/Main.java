import java.util.ArrayList;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import java.util.Optional;
import java.util.function.Function;

public class Main {
    static String cached;
    static String title = "x";
    static final Map<String, Integer> COUNTS = new HashMap<>();

    static class Node {
        final int key;
        final String label;
        Node next;

        Node(int key, String label) {
            this.key = key;
            this.label = label;
        }

        Node last() {
            Node at = this;
            while (at.next != null) {
                at = at.next;
            }
            return at;
        }

        Node find(int wanted) {
            for (Node at = this; at != null; at = at.next) {
                if (at.key == wanted) {
                    return at;
                }
            }
            return null;
        }
    }

    record Entry(String name, String note) {
        int length() {
            return note() == null ? 0 : note().length();
        }

        int unsafe() {
            return note().length();
        }
    }

    static int count(String word) {
        Integer found = COUNTS.get(word);
        return found == null ? 0 : found;
    }

    static int unboxed(String word) {
        return COUNTS.get(word);
    }

    static Node made(Map<String, Node> all, String name) {
        Node found = all.get(name);
        if (found == null) {
            found = new Node(1, name);
            all.put(name, found);
        }
        return found;
    }

    static String early(String text) {
        if (text == null) {
            return "";
        }
        return text.trim();
    }

    static String upper(String text) {
        return text.toUpperCase();
    }

    static <T> T same(T value) {
        return value;
    }

    static Optional<String> maybe(String text) {
        return Optional.ofNullable(text);
    }

    static String through(Function<String, String> step, String text) {
        return step.apply(text);
    }

    static List<String> holes() {
        List<String> all = new ArrayList<>();
        all.add(null);
        all.add("x");
        return all;
    }

    static String[] slots(int size) {
        return new String[size];
    }

    static String[] parts(String text) {
        return text.split(",");
    }

    static String day(String name) {
        return switch (name) {
            case "sat", "sun" -> "free";
            default -> null;
        };
    }

    static int sorted(String kind) {
        switch (kind) {
            case "a":
                return 1;
            default:
                return 2;
        }
    }

    public static void main(String[] args) {
        cached = args.length > 0 ? args[0] : null;
        Node node = new Node(1, "root");
        node.next = new Node(2, "end");
        Node found = node.find(3);
        System.out.println(found == null ? node.last().label : found.label);
        System.out.println(new Entry("a", cached).length() + new Entry("b", null).unsafe());
        System.out.println(count("a") + unboxed("a") + made(new HashMap<>(), "m").key);
        System.out.println(early(cached) + upper(title) + same("x") + same(null) + maybe(cached).orElse("none"));
        System.out.println(through(t -> t.isEmpty() ? null : t, "k"));
        System.out.println(holes().size() + slots(3).length + parts("a,b").length + day("mon") + sorted(cached));
    }
}
