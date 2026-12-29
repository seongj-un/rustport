// The table of tests_held.rs: collections that a value of the static type
// Object holds, and what a collection asks its elements. JvmCollections.java
// runs them and says how.

import java.util.*;
import java.util.function.*;

public class JvmHeld extends JvmCases {
    static void table() {
        group("HELD_CASES", JvmHeld::held);
        group("ASKED_CASES", JvmHeld::asked);
        group("ASKED_CHANGES", JvmHeld::changing);
    }

    @SafeVarargs static <C extends Collection<Object>> C fill(C c, Object... elements) {
        c.addAll(Arrays.asList(elements));
        return c;
    }

    @SafeVarargs static <T, C extends Collection<T>> C of(C c, T... elements) {
        c.addAll(Arrays.asList(elements));
        return c;
    }

    static <K, V> Map<K, V> with(Map<K, V> m, K key, V value) {
        m.put(key, value);
        return m;
    }

    static List<Object> everything() {
        return Arrays.asList(
            of(new ArrayList<String>(), "a", "b"), of(new LinkedList<String>(), "a", "b"), of(new Stack<String>(), "a", "b"), List.of("a", "b"), fill(new ArrayList<>(), "a", "b"),
            fill(new LinkedList<>(), "b", "a"), of(new ArrayList<String>(), "a", null), fill(new ArrayList<>(), "a", null), of(new ArrayList<Integer>(), 1, 2), of(new ArrayList<Long>(), 1L, 2L),
            fill(new ArrayList<>(), 1, 2), new ArrayList<String>(), new LinkedList<Integer>(),
            of(new HashSet<String>(), "a", "b"), fill(new LinkedHashSet<>(), "b", "a"), of(new HashSet<String>(), "a", null), fill(new HashSet<>(), null, "a"), of(new HashSet<Integer>(), 1, 2),
            fill(new HashSet<>(), 1, 2), of(new HashSet<Long>(), 1L, 2L), new HashSet<String>(), new TreeSet<Integer>(),
            with(new HashMap<String, Integer>(), "a", 1), with(new LinkedHashMap<Object, Object>(), "a", 1), with(new HashMap<String, Integer>(), "a", null), with(new HashMap<Object, Object>(), "a", null),
            with(new HashMap<Object, Object>(), "b", null), with(new HashMap<String, Long>(), "a", 1L), new HashMap<String, Integer>(), new TreeMap<Integer, Integer>(),
            of(new ArrayDeque<String>(), "a", "b"), of(new ArrayDeque<String>(), "a", "b"), of(new PriorityQueue<String>(), "a", "b"), with(new HashMap<Integer, String>(), 1, "a").values(),
            with(new HashMap<String, Integer>(), "a", 1).entrySet(), with(new HashMap<Object, Object>(), "a", 1).entrySet(), with(with(new HashMap<Object, Object>(), "a", 1), "b", 2).keySet(),
            of(new ArrayList<List<String>>(), List.of("a")), of(new ArrayList<List<Object>>(), List.of("a")), fill(new ArrayList<>(), List.of("a")), of(new ArrayList<String>(), "a"), "a", 1, 'a', null);
    }

    static void held() {
        kase("equals of what an Object holds", () -> {
            StringBuilder b = new StringBuilder();
            List<Object> all = everything();
            for (Object x : all) {
                for (Object y : all) b.append(Objects.equals(x, y) ? '1' : '0');
                b.append(' ');
            }
            return b.toString();
        });
        kase("a sorted one that an Object holds", () -> {
            Object tree = of(new TreeSet<String>(), "b", "a"), hashed = of(new HashSet<String>(), "a", "b"), any = fill(new HashSet<>(), "a", "b"), one = fill(new HashSet<>(), "a");
            Object sorted = with(new TreeMap<String, Integer>(), "a", 1), map = with(new HashMap<String, Integer>(), "a", 1), wide = with(new HashMap<Object, Object>(), "a", 1);
            return "" + tree.equals(tree) + tree.equals(hashed) + hashed.equals(tree) + any.equals(tree) + tree.equals(one) + one.equals(tree) + tree.hashCode()
                + sorted.equals(map) + map.equals(sorted) + sorted.equals(wide) + sorted.equals(tree) + sorted.hashCode() + tree + sorted;
        });
        kase("== of what an Object holds", () -> {
            LinkedList<String> l = of(new LinkedList<>(), "a");
            List<String> list = l;
            Deque<String> deque = l, ring = of(new ArrayDeque<>(), "a");
            Queue<String> queue = l, ringQueue = ring;
            Collection<String> all = l, ringAll = ring;
            TreeSet<String> tree = of(new TreeSet<>(), "a");
            Set<String> set = tree;
            Collection<String> treeAll = tree;
            TreeMap<String, Integer> sorted = new TreeMap<>();
            Map<String, Integer> map = sorted;
            Object[] same = {l, list, deque, queue, all, ring, ringQueue, ringAll, tree, set, treeAll, sorted, map, new LinkedList<>(l), null};
            StringBuilder b = new StringBuilder();
            for (Object x : same) {
                for (Object y : same) b.append(x == y ? '1' : '0').append(Objects.equals(x, y) ? '1' : '0');
                b.append(' ');
            }
            return b.toString();
        });
        kase("instanceof of a Collection", () -> {
            StringBuilder b = new StringBuilder();
            for (Collection<String> c : List.<Collection<String>>of(of(new ArrayList<String>(), "a", "b"), of(new LinkedList<String>(), "a", "b"), of(new HashSet<String>(), "a", "b"), of(new TreeSet<String>(), "a", "b"),
                    of(new ArrayDeque<String>(), "a", "b"), with(new HashMap<Integer, String>(), 1, "a").values(), with(new HashMap<String, Integer>(), "a", 1).keySet(), Collections.unmodifiableCollection(new ArrayList<String>()))) {
                Object o = c;
                b.append(c instanceof List<String> l ? "list" + l.get(1) : "no").append(c instanceof Set<String> s ? "set" + s.contains("a") : "no").append(o instanceof Collection<?> all ? all.size() : -1)
                    .append(o instanceof Map).append(o instanceof String).append(' ');
            }
            Object map = with(new TreeMap<String, Integer>(), "a", 1), text = "a";
            return b.append(map instanceof Map<?, ?> m ? m.size() : -1).append(map instanceof Collection).append(map instanceof List).append(text instanceof List).append(text instanceof Map).append(map instanceof Queue)
                .append(new ArrayList<>(List.of(1)) instanceof Object o && o instanceof Deque).toString();
        });
        kase("a collection that holds itself", () -> {
            List<Object> a = new ArrayList<>(), linked = new LinkedList<>();
            a.add(a);
            linked.add(linked);
            List<Object> b = new ArrayList<>(a), c = new LinkedList<>(a);
            Map<Object, Object> m = new HashMap<>();
            m.put("self", m);
            Map<Object, Object> copy = new HashMap<>(m);
            return "" + a.equals(a) + a.equals(b) + b.equals(a) + c.equals(a) + a.equals(c) + linked.equals(linked) + a.contains(a) + a.indexOf(b) + c.contains(b) + m.equals(m) + copy.equals(m) + m.containsValue(m)
                + a.remove(a) + a + linked.remove(linked) + linked;
        });
        kase("a null that an Object holds", () -> {
            Object x = null, there = "a";
            List<Object> a = new ArrayList<>(Arrays.asList(x, there));
            Map<Object, Object> m = new HashMap<>();
            m.put(x, x);
            return "" + a.contains(null) + a.contains(x) + a.indexOf(x) + a.equals(Arrays.asList(null, "a")) + (x == null) + (there == null) + Objects.isNull(x) + Objects.nonNull(x) + Objects.isNull(there)
                + Objects.equals(x, null) + Objects.hashCode(x) + Objects.toString(x) + Objects.toString(x, "other") + Objects.requireNonNullElse(x, "else") + then(() -> Objects.requireNonNull(x))
                + then(() -> Objects.requireNonNull(x, "a name")) + then(() -> Objects.requireNonNull(there)) + then(() -> new ArrayDeque<Object>().add(x)) + then(() -> new PriorityQueue<Object>().add(x))
                + Optional.ofNullable(x).isPresent() + Optional.ofNullable(there).isPresent() + Optional.ofNullable(x) + then(() -> List.of(x)) + m + m.containsKey(null) + m.get(x) + m.containsValue(null) + m.getOrDefault(x, 5)
                + m.putIfAbsent(x, 1) + m + a.remove(x) + a + Optional.of(there).map(v -> x) + then(() -> Optional.of(x));
        });
    }

    // ------------------------------------- what a collection asks for

    static StringBuilder log = new StringBuilder();
    static Runnable change = () -> { };

    /** Equal by the letter, in any case. The hash code is not. */
    record Token(String kind, String value) {
    }

    record Price(int value) {
    }

    static class Label {
        String value() {
            return "inner";
        }
        @Override public String toString() {
            return "Label<" + value() + ">";
        }
        @Override public int hashCode() {
            return 7;
        }
    }

    static class Counter {
        private int n = 5;
        int value() {
            return ++n;
        }
        @Override public String toString() {
            return "at " + n;
        }
        @Override public int hashCode() {
            return n;
        }
    }

    static class Asked {
        final String name;
        Asked(String name) {
            this.name = name;
        }
        @Override public boolean equals(Object o) {
            log.append(name).append('=').append(o).append(' ');
            change.run();
            return o instanceof Asked && ((Asked) o).name.equalsIgnoreCase(name);
        }
        @Override public int hashCode() {
            log.append('#').append(name).append(' ');
            change.run();
            return name.charAt(0);
        }
        @Override public String toString() {
            return name;
        }
    }

    static int calls;

    /** A record equals another by its parts, and counts how often it is asked. */
    record Tree(int n, List<Tree> kids) {
        @Override public boolean equals(Object o) {
            calls++;
            return o instanceof Tree && n == ((Tree) o).n && kids.equals(((Tree) o).kids);
        }
        @Override public int hashCode() {
            return 7;
        }
    }

    static List<Tree> grove(int kind, List<Tree> trees) {
        List<Tree> more = new ArrayList<>(trees);
        more.add(new Tree(9, List.of()));
        return switch (kind) {
            case 0 -> new ArrayList<>(trees);
            case 1 -> new LinkedList<>(trees);
            case 2 -> List.copyOf(trees);
            case 3 -> more.subList(0, trees.size());
            default -> List.copyOf(more).subList(0, trees.size());
        };
    }

    /** Trees that differ in the last leaf only. */
    static Tree tree(int kind, int depth, int leaf) {
        if (depth == 0) return new Tree(leaf, List.of());
        return new Tree(0, grove(kind, List.of(new Tree(5, List.of()), new Tree(6, List.of()), tree(kind, depth - 1, leaf))));
    }

    static String asks(Call c) {
        log.setLength(0);
        return result(c) + "{" + log + "}";
    }

    static Asked[] letters(String names) {
        return names.chars().mapToObj(c -> new Asked("" + (char) c)).toArray(Asked[]::new);
    }

    static List<List<Asked>> kinds(Asked... elements) {
        List<Asked> all = Arrays.asList(elements), more = new ArrayList<>(all), back = new ArrayList<>(all);
        more.add(new Asked("z"));
        Collections.reverse(back);
        return List.of(new ArrayList<>(all), new LinkedList<>(all), of(new Stack<>(), elements), all, List.of(elements), more.subList(0, elements.length), Collections.unmodifiableList(new ArrayList<>(all)),
            List.copyOf(more).subList(0, elements.length), back.reversed(), new LinkedList<>(more).subList(0, elements.length), Collections.unmodifiableList(new LinkedList<>(all)));
    }

    static void asked() {
        Asked[] x = letters("aAbB");
        kase("what a small set or map asks", () -> {
            StringBuilder b = new StringBuilder(asks(() -> Set.of(x[0]))).append(asks(() -> Set.of(x[0], x[2]).size())).append(asks(() -> Set.of(x[0], x[1]))).append(asks(() -> Set.of(x[0], x[0])))
                .append(asks(() -> Map.of(x[0], 1))).append(asks(() -> Collections.singletonMap(x[0], 1)));
            for (Set<Asked> s : List.of(Set.of(x[0]), Set.of(x[0], x[2]), Collections.singleton(x[0]), Set.<Asked>of(), Collections.<Asked>emptySet())) {
                for (Asked y : x) b.append(asks(() -> s.contains(y)));
            }
            for (Map<Asked, Integer> m : List.of(Map.of(x[0], 1), Collections.singletonMap(x[0], 1), Map.<Asked, Integer>of(), Collections.<Asked, Integer>emptyMap())) {
                for (Asked y : x) b.append(asks(() -> m.get(y))).append(asks(() -> m.containsKey(y))).append(asks(() -> m.getOrDefault(y, 9))).append(asks(() -> m.keySet().contains(y)));
            }
            return b.toString();
        });
        kase("what a map without entries asks", () -> {
            StringBuilder b = new StringBuilder();
            for (int i = 0; i < 4; i++) {
                Map<Asked, Integer> m = i % 2 == 0 ? new HashMap<>() : new LinkedHashMap<>();
                if (i > 1) {
                    m.put(x[2], 1);
                    m.clear();
                }
                b.append(asks(() -> m.get(x[0]))).append(asks(() -> m.containsKey(x[0]))).append(asks(() -> m.getOrDefault(x[0], 1))).append(asks(() -> m.replace(x[0], 1))).append(asks(() -> m.computeIfPresent(x[0], (k, v) -> v)))
                    .append(asks(() -> m.remove(x[0]))).append(asks(() -> m.keySet().contains(x[0]))).append(asks(() -> m.put(x[0], 1))).append(asks(() -> m.get(x[0])));
            }
            return b.append(asks(() -> new HashSet<Asked>().contains(x[0]))).append(asks(() -> new HashSet<Asked>().remove(x[0]))).toString();
        });
        kase("the order of a + b", () -> {
            List<Integer> l = new ArrayList<>();
            StringBuilder text = new StringBuilder("a");
            Supplier<Integer> more = () -> {
                l.add(l.size());
                text.append("b");
                return l.size();
            };
            Function<String, Integer> bad = why -> {
                throw new Error(why);
            };
            String all = l + " " + more.get() + l + more.get() + text;
            all = all + "|" + text + more.get() + text + "|";
            all += result(() -> "" + more.get() + bad.apply("no") + more.get()) + l + "|";
            String s = "s";
            s += text + "" + more.get() + text;
            s += text.append("c") + "-" + text.append("d");
            return all + s;
        });
        kase("a + b with a method value()", () -> {
            Token token = new Token("num", "42");
            Price price = new Price(3);
            Label label = new Label();
            Counter counter = new Counter();
            String s = "tok " + token + price + label + counter + token.value() + price.value() + label.value() + counter.value();
            s += token;
            s += price;
            return s + new StringBuilder().append(label).append(counter) + List.of(token) + Optional.of(price);
        });
        kase("printf and hash with a method value()", () -> {
            Token token = new Token("num", "42");
            Price price = new Price(3);
            return String.format("%s|%s|%s|%5s|%d", token, price, new Label(), new Counter(), price.value()) + Objects.hash(new Label(), new Counter()) + Objects.toString(price);
        });
        kase("how often a record is asked", () -> {
            StringBuilder b = new StringBuilder();
            for (int kind = 0; kind < 5; kind++) {
                int k = kind;
                Tree one = tree(k, 12, 1), two = tree(k, 12, 2), leaf = tree(k, 1, 3);
                Set<Tree> set = new HashSet<>();
                Map<Tree, Integer> map = new LinkedHashMap<>();
                List<Call> all = List.of(() -> one.equals(two), () -> one.equals(tree(k, 12, 1)), () -> one.kids.equals(two.kids), () -> one.kids.contains(two), () -> two.kids.indexOf(leaf), () -> two.kids.lastIndexOf(leaf),
                    () -> set.add(one), () -> set.add(two), () -> set.add(leaf), () -> set.contains(tree(k, 12, 4)), () -> set.contains(tree(k, 12, 2)), () -> set.remove(tree(k, 2, 2)),
                    () -> map.put(one, 1), () -> map.put(two, 2), () -> map.get(leaf), () -> map.put(tree(k, 12, 2), 3), () -> map.containsKey(two.kids.get(2)),
                    () -> Objects.equals(one, two), () -> Arrays.asList(one).contains(two), () -> Collections.nCopies(3, one).contains(two), () -> Collections.nCopies(3, one).indexOf(tree(k, 12, 1)), () -> Collections.nCopies(3, one).lastIndexOf(tree(k, 12, 1)),
                    () -> Collections.nCopies(3, one).lastIndexOf(two), () -> Collections.nCopies(0, one).lastIndexOf(two), () -> new ArrayDeque<>(List.of(one)).contains(two));
                for (Call c : all) {
                    calls = 0;
                    b.append(result(c)).append(' ').append(calls).append(' ');
                }
            }
            return b.toString();
        });
        for (int kind = 0; kind < 11; kind++) {
            int k = kind;
            kase("what equals of list " + k + " asks", () -> {
                StringBuilder b = new StringBuilder();
                Asked[] own = letters("abc");
                List<Asked> list = kinds(own).get(k);
                for (Asked[] others : List.of(own, letters("ABC"), letters("ABCD"), letters("AB"), letters("AX"))) {
                    for (List<Asked> other : kinds(others)) {
                        log.setLength(0);
                        b.append(list.equals(other)).append(log.length() / 4).append(' ');
                    }
                }
                return b.append(asks(() -> list.equals(list))).append(asks(() -> list.hashCode())).append(asks(() -> list.contains(own[1]))).append(asks(() -> list.lastIndexOf(own[1]))).toString();
            });
        }
        kase("what isEmpty of a part of a tree compares", () -> {
            int[] calls = {0};
            TreeMap<Integer, Integer> m = new TreeMap<>((a, b) -> {
                calls[0]++;
                return Integer.compare(a, b);
            });
            for (int i = 0; i < 100; i++) m.put(i, i);
            TreeSet<Integer> s = new TreeSet<>(m.comparator());
            s.addAll(m.keySet());
            List<Collection<Integer>> parts = List.of(s, s.headSet(50), s.tailSet(50), s.subSet(10, 20), s.headSet(0), s.tailSet(100), s.subSet(10, false, 11, false), s.descendingSet(), s.descendingSet().tailSet(50),
                m.keySet(), m.headMap(50).keySet(), m.tailMap(50).keySet(), m.tailMap(100).keySet(), m.tailMap(50).values(), m.descendingMap().headMap(50, true).navigableKeySet(), new TreeSet<Integer>().tailSet(1));
            StringBuilder b = new StringBuilder();
            for (Collection<Integer> part : parts) {
                calls[0] = 0;
                b.append(part.isEmpty()).append(calls[0]).append(' ');
            }
            calls[0] = 0;
            return b.append(m.tailMap(50).entrySet().isEmpty()).append(calls[0]).append(m.tailMap(50).isEmpty()).append(calls[0]).toString();
        });
    }

    /** Where the JDK reads what is left in an array: the runtime stops. */
    static boolean stops(int kind, int how, int op) {
        return switch (kind) {
            case 0 -> op == 4 || op == 5 || op == 6 && how == 0;
            case 1 -> op == 1 || op == 2 || op == 3 || op == 6;
            case 2 -> (op == 4 || op == 5) && how > 0;
            case 3 -> op != 6;
            default -> false;
        };
    }

    static void changing() {
        for (int kind = 0; kind < 5; kind++) {
            int k = kind;
            kase("an element that changes list " + k, () -> {
                StringBuilder b = new StringBuilder();
                for (int how = 0; how < 3; how++) {
                    for (int op = 0; op < 9; op++) {
                        if (stops(k, how, op)) {
                            b.append("stop ");
                            continue;
                        }
                        List<Asked> list = kinds(letters("abc")).get(new int[] {0, 1, 2, 5, 9}[k]), other = new ArrayList<>(Arrays.asList(letters("ABC"))), linked = new LinkedList<>(other);
                        Asked last = other.get(2), first = other.get(0);
                        int h = how, o = op;
                        change = () -> {
                            change = () -> { };
                            if (h == 0) list.add(new Asked("e"));
                            else if (h == 1) list.remove(list.size() - 1);
                            else list.clear();
                        };
                        b.append(result(() -> switch (o) {
                            case 0 -> list.equals(other);
                            case 1 -> list.contains(last);
                            case 2 -> list.indexOf(last);
                            case 3 -> list.lastIndexOf(first);
                            case 4 -> list.removeAll(List.of(last));
                            case 5 -> list.retainAll(List.of(last));
                            case 6 -> list.remove(last);
                            case 7 -> list.hashCode();
                            default -> list.equals(linked);
                        }));
                        change = () -> { };
                        b.append(result(() -> list.toString())).append(' ');
                    }
                }
                return b.toString();
            });
        }
    }
}
