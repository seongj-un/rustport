// The table of tests_cases.rs: small programs, each with a name, and the text
// they give. JvmCollections.java runs them and says how.

import java.util.*;
import java.util.function.*;

public class JvmCases extends JvmMaps {
    static void table() {
        group("THROWN_CASES", JvmCases::thrown);
        group("CHANGED_CASES", JvmCases::changes);
        group("FIXED_CASES", JvmCases::fixed);
        group("NULL_CASES", JvmCases::nulls);
        group("ORDER_CASES", JvmCases::orders);
        group("OBJECT_CASES", JvmCases::objects);
    }

    static void group(String name, Runnable cases) {
        line("");
        line("pub const " + name + ": &[(&str, &str)] = &[");
        cases.run();
        line("];");
    }

    static void kase(String name, Supplier<String> body) {
        line("    (" + rs(name) + ", " + rs(body.get()) + "),");
    }

    /** What the call gave, then what is in the collections. */
    static String then(Call c, Object... after) {
        StringBuilder b = new StringBuilder(result(c));
        for (Object o : after) b.append(' ').append(o instanceof Object[] ? Arrays.toString((Object[]) o) : o);
        return b.toString();
    }

    static String quiet(Runnable body, Object... after) {
        return then(() -> {
            body.run();
            return "";
        }, after);
    }

    // ------------------------------------------ exceptions of the program

    /** The natural order, which throws at one of its calls. */
    static Comparator<Integer> failing(int call) {
        int[] left = {call};
        return (a, b) -> {
            if (--left[0] == 0) throw new IllegalStateException("compare " + a + " " + b);
            return Integer.compare(a, b);
        };
    }

    static class Key {
        final int n, bad;
        Key(int n, int bad) {
            this.n = n;
            this.bad = bad;
        }
        @Override public int hashCode() {
            if (bad == 1) throw new IllegalStateException("hashCode");
            return n % 4;
        }
        @Override public boolean equals(Object o) {
            if (bad == 2) throw new IllegalStateException("equals");
            return o instanceof Key && ((Key) o).n == n;
        }
        @Override public String toString() {
            if (bad == 3) throw new IllegalStateException("toString");
            return "k" + n;
        }
    }

    static Map<Key, Integer> keys(Map<Key, Integer> m) {
        for (int i = 1; i < 6; i++) m.put(new Key(i, 0), i);
        return m;
    }

    static void thrown() {
        for (int call = 1; call < 9; call++) {
            int n = call;
            kase("a comparator that throws at call " + n, () -> {
                List<Integer> a = new ArrayList<>(List.of(5, 3, 4, 1, 2)), b = new LinkedList<>(a), c = new Stack<>();
                c.addAll(a);
                Integer[] d = a.toArray(new Integer[0]);
                List<Integer> e = new ArrayList<>(a);
                return quiet(() -> a.sort(failing(n)), a) + quiet(() -> b.sort(failing(n)), b) + quiet(() -> c.sort(failing(n)), c)
                    + quiet(() -> Arrays.sort(d, failing(n)), (Object) d) + quiet(() -> e.subList(1, 5).sort(failing(n)), e);
            });
        }
        for (int call : new int[] {20, 90, 130}) {
            kase("a comparator that throws in a long list at call " + call, () -> {
                List<Integer> a = new ArrayList<>();
                for (int i = 0; i < 40; i++) a.add(i * 7 % 40);
                String got = quiet(() -> a.sort(failing(call)), a);
                a.sort(null);
                return got + a.get(0) + a.get(39);
            });
        }
        for (int bad = 1; bad < 3; bad++) {
            int how = bad;
            kase("a key whose " + (how == 1 ? "hashCode" : "equals") + " throws", () -> {
                Map<Key, Integer> a = keys(new HashMap<>()), b = keys(new LinkedHashMap<>());
                Set<Key> c = new HashSet<>(a.keySet());
                Key k = new Key(9, how);
                return then(() -> a.put(k, 0), a) + then(() -> b.put(k, 0), b) + then(() -> c.add(k), c) + then(() -> a.get(k)) + then(() -> a.remove(k), a.size())
                    + then(() -> a.merge(k, 1, Integer::sum), a) + then(() -> a.computeIfAbsent(k, x -> 1), a) + then(() -> new ArrayList<>(c).contains(k))
                    + then(() -> a.put(new Key(9, 0), 9), a);
            });
        }
        kase("an element whose toString throws", () -> {
            List<Key> a = new ArrayList<>(List.of(new Key(1, 0), new Key(2, 3)));
            String got = then(() -> a.toString()) + then(() -> new HashMap<>(Map.of(new Key(2, 3), 1)).toString());
            a.remove(1);
            return got + a;
        });
        kase("a key that throws in a tree", () -> {
            Map<Integer, Integer> m = new TreeMap<>(failing(8));
            StringBuilder b = new StringBuilder();
            for (int i : new int[] {4, 2, 6, 1, 3, 5}) b.append(then(() -> m.put(i, i), m));
            return b.toString();
        });
        kase("a callback that throws", () -> {
            List<Integer> a = new ArrayList<>(List.of(1, 2, 3, 4, 5));
            Map<Integer, Integer> m = new HashMap<>(Map.of(1, 1)), t = new TreeMap<>(Map.of(1, 1));
            Function<Integer, Integer> bad = x -> {
                if (x == 3) throw new IllegalStateException("callback");
                return x * 10;
            };
            return then(() -> a.removeIf(x -> bad.apply(x) < 30), a) + quiet(() -> a.replaceAll(x -> bad.apply(x)), a)
                + then(() -> m.computeIfAbsent(3, bad), m) + then(() -> t.computeIfAbsent(3, bad), t)
                + then(() -> m.merge(1, 3, (x, y) -> bad.apply(y)), m) + then(() -> t.compute(1, (k, v) -> bad.apply(3)), t);
        });
    }

    // --------------------------- callbacks that change what called them

    static int fib(Map<Integer, Integer> memo, int n) {
        return n < 2 ? n : memo.computeIfAbsent(n, k -> fib(memo, k - 1) + fib(memo, k - 2));
    }

    /** A loop over c that calls the action at the element x. */
    static String loop(Collection<Integer> c, int x, Runnable action) {
        List<Integer> seen = new ArrayList<>();
        return quiet(() -> {
            for (Integer y : c) {
                seen.add(y);
                if (y == x) action.run();
            }
        }, seen, c);
    }

    static void changes() {
        List<Function<Collection<Integer>, Collection<Integer>>> makers = List.of(
            ArrayList::new, LinkedList::new, ArrayDeque::new, HashSet::new, LinkedHashSet::new, TreeSet::new, PriorityQueue::new);
        for (int i = 0; i < makers.size(); i++) {
            Function<Collection<Integer>, Collection<Integer>> make = makers.get(i);
            kase("a loop that changes collection " + i, () -> {
                StringBuilder b = new StringBuilder();
                for (int x = 1; x < 5; x++) {
                    int at = x;
                    Collection<Integer> c = make.apply(List.of(1, 2, 3, 4)), d = make.apply(c), e = make.apply(c), f = make.apply(c);
                    b.append(loop(c, x, () -> c.remove(at))).append(loop(d, x, () -> d.add(9))).append(loop(e, x, () -> e.remove(1)))
                        .append(loop(f, x, () -> f.clear()));
                }
                return b.toString();
            });
            kase("callbacks that change collection " + i, () -> {
                Collection<Integer> c = make.apply(List.of(1, 2, 3, 4)), d = make.apply(c), e = make.apply(c);
                return quiet(() -> c.forEach(x -> {
                    if (x == 2) c.add(9);
                }), c) + then(() -> d.removeIf(x -> {
                    if (x == 2) d.add(9);
                    return x == 1;
                }), d) + then(() -> e.retainAll(e), e);
            });
        }
        List<Supplier<Map<Integer, Integer>>> maps = List.of(HashMap::new, LinkedHashMap::new, TreeMap::new);
        for (int i = 0; i < maps.size(); i++) {
            Supplier<Map<Integer, Integer>> make = maps.get(i);
            kase("callbacks that change map " + i, () -> {
                Map<Integer, Integer> m = make.get();
                m.put(1, 10);
                m.put(2, 20);
                StringBuilder b = new StringBuilder();
                b.append(then(() -> fib(make.get(), 3))).append(then(() -> fib(make.get(), 30)));
                b.append(then(() -> m.computeIfAbsent(3, k -> m.put(3, 5)), m));
                b.append(then(() -> m.computeIfAbsent(4, k -> m.get(1) + m.size()), m));
                b.append(then(() -> m.merge(1, 1, (x, y) -> m.remove(2)), m));
                b.append(then(() -> m.compute(1, (k, v) -> m.put(1, 7)), m));
                b.append(then(() -> m.computeIfPresent(1, (k, v) -> {
                    m.clear();
                    return 8;
                }), m));
                m.putAll(Map.of(1, 1));
                m.put(2, 2);
                b.append(quiet(() -> m.forEach((k, v) -> m.put(k, v + 1)), m)).append(quiet(() -> m.forEach((k, v) -> {
                    if (k < 3) m.put(k + 5, v); // without an end, a HashMap goes on as long as there is memory
                }), m));
                b.append(quiet(() -> m.replaceAll((k, v) -> k == 1 ? m.remove(2) : v), m));
                b.append(quiet(() -> m.keySet().forEach(k -> m.remove(k)), m));
                return b.toString();
            });
        }
        kase("a sublist after its list changed", () -> {
            List<Integer> a = new ArrayList<>(List.of(1, 2, 3, 4)), part = a.subList(1, 3);
            part.add(9);
            String got = a + "" + part;
            a.add(5);
            return got + then(() -> part.size()) + then(() -> part.get(0)) + quiet(() -> part.clear()) + a;
        });
        kase("an iterator that gives an element late", () -> {
            Queue<Integer> q = new PriorityQueue<>(List.of(0, 10, 1, 11, 12, 2, 3));
            Iterator<Integer> it = q.iterator();
            StringBuilder b = new StringBuilder();
            while (it.hasNext()) {
                int x = it.next();
                b.append(x).append(' ');
                if (x == 11) it.remove(); // 3 takes its place, and goes up to one before it
            }
            return b + "" + q + then(() -> it.next()) + quiet(() -> it.remove(), q);
        });
        kase("an iterator out of turn", () -> {
            List<Integer> a = new ArrayList<>(List.of(1, 2));
            Iterator<Integer> it = a.iterator();
            return quiet(() -> it.remove()) + then(() -> it.next()) + quiet(() -> it.remove(), a) + quiet(() -> it.remove()) + then(() -> it.next()) + then(() -> it.next())
                + it.hasNext();
        });
    }

    // ------------------------------------------- what cannot be changed

    static void fixed() {
        List<Supplier<List<Integer>>> lists = List.of(
            () -> List.of(2, 1), () -> List.of(), () -> List.copyOf(new ArrayList<>(List.of(3))), () -> Collections.unmodifiableList(new ArrayList<>(List.of(2, 1))),
            () -> Arrays.asList(2, 1), Collections::emptyList, () -> Collections.singletonList(1), () -> Collections.nCopies(2, 1), () -> List.of(3, 2, 1).subList(0, 2));
        for (int i = 0; i < lists.size(); i++) {
            Supplier<List<Integer>> make = lists.get(i);
            kase("the fixed list " + i, () -> {
                List<Integer> c = make.get();
                return then(() -> c.add(1)) + quiet(() -> c.add(0, 1)) + then(() -> c.addAll(List.of())) + then(() -> c.set(0, 7)) + then(() -> c.remove(0))
                    + then(() -> c.remove((Integer) 1)) + then(() -> c.removeIf(x -> true)) + quiet(() -> c.sort(null)) + quiet(() -> c.clear()) + quiet(() -> c.replaceAll(x -> x))
                    + quiet(() -> Collections.swap(c, 0, 1)) + then(() -> c.contains(1)) + c + c.hashCode();
            });
        }
        kase("the fixed maps and sets", () -> {
            List<Map<Integer, Integer>> maps = List.of(Map.of(1, 2), Map.of(), Collections.unmodifiableMap(new HashMap<>(Map.of(1, 2))), Collections.emptyMap(), Collections.singletonMap(1, 2));
            StringBuilder b = new StringBuilder();
            for (Map<Integer, Integer> m : maps) {
                b.append(then(() -> m.put(1, 3))).append(then(() -> m.remove(1))).append(then(() -> m.remove(5))).append(quiet(() -> m.clear())).append(then(() -> m.merge(1, 1, Integer::sum)))
                    .append(then(() -> m.keySet().remove(1))).append(then(() -> m.getOrDefault(4, 0))).append(m);
            }
            List<Set<Integer>> sets = List.of(Set.of(1), Set.of(), Collections.unmodifiableSet(new HashSet<>(Set.of(1))), Collections.emptySet(), Collections.singleton(1));
            for (Set<Integer> s : sets) b.append(then(() -> s.add(2))).append(then(() -> s.remove(1))).append(then(() -> s.remove(5))).append(quiet(() -> s.clear())).append(s);
            return b.toString();
        });
        kase("the entries of maps", () -> {
            Map<String, Integer> m = new TreeMap<>(Map.of("a", 1));
            Map.Entry<String, Integer> live = m.entrySet().iterator().next(), copy = ((TreeMap<String, Integer>) m).firstEntry(), own = Map.entry("a", 1), simple = new AbstractMap.SimpleEntry<>("a", 1);
            return then(() -> live.setValue(5), m) + then(() -> copy.setValue(6)) + then(() -> own.setValue(6)) + then(() -> simple.setValue(6), simple)
                + own.equals(copy) + own.equals(live) + own.hashCode() + then(() -> Map.ofEntries(own, copy)) + Map.ofEntries(own);
        });
        kase("the same key or element twice", () -> then(() -> Map.of("a", 1, "a", 2)) + then(() -> Set.of(1, 2, 1)) + then(() -> Set.of("x", "x")));
        kase("one object for all that is empty", () -> "" + (List.of() == List.of()) + (Set.of() == Set.copyOf(new ArrayList<>())) + (Map.of() == Map.of()) + (Collections.emptyList() == List.of())
            + (List.copyOf(List.of(1)) == List.of(1)));
    }

    // ----------------------------------------- null, and what is not there

    static void nulls() {
        kase("a null where none may be", () -> {
            List<Integer> a = new ArrayList<>(Arrays.asList(2, null, 1));
            Map<String, Integer> m = new HashMap<>(), t = new TreeMap<>();
            m.put(null, 1);
            t.put("a", 1);
            return then(() -> List.of(1, null)) + then(() -> List.copyOf(a)) + then(() -> Set.of(1, null)) + then(() -> Map.of("a", null)) + then(() -> new ArrayDeque<>(a))
                + then(() -> new ArrayDeque<Integer>().offer(null)) + then(() -> new PriorityQueue<Integer>().add(null)) + then(() -> new TreeSet<>(a)) + quiet(() -> a.sort(null), a)
                + quiet(() -> a.sort(Comparator.nullsFirst(Comparator.naturalOrder())), a) + then(() -> Collections.max(a)) + then(() -> t.get(null)) + then(() -> t.put(null, 1)) + m + m.get(null)
                + then(() -> List.of(1).contains(null)) + a.contains(null) + a.indexOf(null) + then(() -> m.merge(null, null, Integer::sum)) + then(() -> Map.entry(1, null));
        });
        kase("nothing there", () -> {
            List<Integer> a = new ArrayList<>();
            Deque<Integer> d = new ArrayDeque<>();
            TreeMap<Integer, Integer> t = new TreeMap<>();
            return then(() -> a.get(0)) + then(() -> a.remove(-1)) + then(() -> a.iterator().next()) + then(() -> new LinkedList<Integer>().getFirst()) + then(() -> a.getFirst()) + then(() -> d.pop())
                + then(() -> d.poll()) + then(() -> new Stack<Integer>().pop()) + then(() -> new PriorityQueue<Integer>().remove()) + then(() -> t.firstKey()) + then(() -> t.firstEntry())
                + then(() -> new TreeSet<Integer>().first()) + then(() -> Collections.max(a)) + then(() -> new int[0][0].length) + then(() -> new int[2][-1].length)
                + then(() -> new String[] {"a"}[1]) + then(() -> new HashMap<Integer, Integer>().entrySet().iterator().next()) + then(() -> new ArrayList<Integer>(-1));
        });
        kase("java.util.Objects", () -> {
            String none = null;
            return then(() -> Objects.requireNonNull(none)) + then(() -> Objects.requireNonNull(none, "a name")) + then(() -> Objects.requireNonNull("x")) + Objects.requireNonNullElse(none, "else")
                + Objects.toString(none) + Objects.toString(none, "other") + Objects.toString("x", "other") + Objects.isNull(none) + Objects.nonNull(none) + Objects.equals(none, "x") + Objects.equals(none, none)
                + Objects.hashCode(none) + " " + Objects.hash(1, "a", none, 2.5, true) + " " + Objects.hash() + Objects.compare("a", "b", Comparator.reverseOrder());
        });
        kase("java.util.Optional", () -> {
            Optional<Integer> some = Optional.of(5), none = Optional.empty();
            StringBuilder b = new StringBuilder();
            for (Optional<Integer> o : List.of(some, none)) {
                b.append(o).append(o.isPresent()).append(o.isEmpty()).append(then(() -> o.get())).append(then(() -> o.orElseThrow())).append(then(() -> o.orElseThrow(() -> new IllegalStateException("none"))))
                    .append(o.orElse(1)).append(o.orElseGet(() -> 2)).append(o.orElse(null)).append(o.map(x -> x + 1)).append(o.map(x -> (Integer) null)).append(o.flatMap(x -> Optional.of("s" + x)))
                    .append(o.filter(x -> x > 5)).append(o.filter(x -> x == 5)).append(o.or(() -> Optional.of(3))).append(o.hashCode()).append(o.equals(some));
                o.ifPresent(x -> b.append("present").append(x));
                o.ifPresentOrElse(x -> b.append("present").append(x), () -> b.append("absent"));
            }
            return b.append(then(() -> Optional.of(null))).append(Optional.ofNullable(null)).append(Optional.ofNullable(7)).toString();
        });
        kase("java.lang.Enum", () -> then(() -> Small.valueOf("TWO")) + then(() -> Small.valueOf("two")) + then(() -> Small.valueOf(null)) + then(() -> EnumSet.range(Small.TWO, Small.ONE))
            + then(() -> EnumSet.copyOf(new ArrayList<Small>())) + then(() -> new EnumMap<>(new HashMap<Small, Integer>())) + Small.TWO.compareTo(Small.FIVE) + Small.TWO.equals(Small.TWO)
            + then(() -> new TreeMap<Small, Integer>().put(null, 1)) + EnumSet.range(Small.TWO, Small.FOUR));
    }

    // ------------------------------------------------- orders and Object

    record Person(String name, int age, long id, double score) {}

    static void orders() {
        kase("java.util.Comparator", () -> {
            List<Person> all = new ArrayList<>(List.of(new Person("Kim", 30, 5L, 1.5), new Person("Lee", 25, 9L, Double.NaN), new Person("kim", 30, 2L, -0.0), new Person("Choi", 25, 7L, 0.0), new Person("Lee", 40, 1L, 0.0)));
            List<Comparator<Person>> orders = List.of(
                Comparator.comparing(Person::name), Comparator.comparing(Person::name, Comparator.reverseOrder()), Comparator.comparing(Person::name, String.CASE_INSENSITIVE_ORDER).thenComparingInt(Person::age),
                Comparator.comparingInt(Person::age).thenComparingLong(Person::id), Comparator.comparingLong(Person::id).reversed(), Comparator.comparingDouble(Person::score).thenComparing(Person::name),
                Comparator.comparingInt(Person::age).thenComparing(Person::name, Comparator.reverseOrder()), Comparator.comparingInt(Person::age).reversed().thenComparingDouble(Person::score),
                Comparator.comparingInt(Person::age).thenComparing(Comparator.comparing(Person::id)));
            StringBuilder b = new StringBuilder();
            for (Comparator<Person> by : orders) {
                List<Person> sorted = new ArrayList<>(all);
                sorted.sort(by);
                for (Person p : sorted) b.append(p.id());
                b.append(' ').append(by.compare(all.get(0), all.get(2))).append(' ');
            }
            return b.toString();
        });
        kase("the orders of Map.Entry", () -> {
            List<Map.Entry<String, Integer>> all = new ArrayList<>(new TreeMap<>(Map.of("b", 2, "a", 3, "c", 1)).entrySet());
            StringBuilder b = new StringBuilder();
            List<Comparator<Map.Entry<String, Integer>>> orders = List.of(
                Map.Entry.comparingByValue(), Map.Entry.comparingByKey(), Map.Entry.comparingByValue(Comparator.reverseOrder()), Map.Entry.comparingByKey(Comparator.reverseOrder()),
                Map.Entry.<String, Integer>comparingByValue().reversed().thenComparing(Map.Entry.comparingByKey()));
            for (Comparator<Map.Entry<String, Integer>> by : orders) {
                all.sort(by);
                b.append(all);
            }
            return b.toString();
        });
        kase("an order that shows in nothing", () -> {
            Set<Integer> s = Set.of(3, 1, 2);
            Map<Small, Integer> byEnum = new HashMap<>(Map.of(Small.TWO, 2, Small.ONE, 1)), sorted = new TreeMap<>(byEnum);
            List<Integer> a = new ArrayList<>(List.of(1, 2, 3, 4));
            StringBuilder b = new StringBuilder();
            b.append(new HashSet<>(s)).append(new TreeSet<>(s)).append(s.equals(new HashSet<>(s))).append(s.hashCode()).append(Collections.max(s)).append(Collections.min(s)).append(Collections.frequency(s, 1))
                .append(Collections.disjoint(s, a)).append(a.containsAll(s)).append(a.removeAll(s)).append(a).append(byEnum.equals(sorted)).append(sorted.equals(byEnum)).append(sorted)
                .append(new EnumMap<>(byEnum)).append(byEnum.containsValue(2)).append(byEnum.get(Small.ONE)).append(new TreeSet<>(byEnum.keySet())).append(Map.copyOf(byEnum).size());
            Set<Small> c = new HashSet<>(byEnum.keySet()), d = new HashSet<>(c);
            b.append(byEnum.values().contains(2)).append(byEnum.values().contains(3)).append(byEnum.entrySet().contains(Map.entry(Small.TWO, 2))).append(c.containsAll(d)).append(c.equals(d))
                .append(c.equals(byEnum.keySet())).append(Set.copyOf(c).equals(d)).append(c.addAll(List.of(Small.SIX, Small.FIVE))).append(c.removeAll(d)).append(new TreeSet<>(c))
                .append(d.retainAll(Set.of(Small.ONE, Small.SIX))).append(d).append(c.removeAll(List.of(Small.FIVE, Small.ONE))).append(c).append(EnumSet.copyOf(byEnum.keySet()))
                .append(Collections.max(byEnum.values())).append(byEnum.keySet().remove(Small.ONE)).append(byEnum).append(Collections.disjoint(c, d));
            return b.toString();
        });
    }

    static void objects() {
        kase("java.lang.Object", () -> {
            List<Object> all = new ArrayList<>(Arrays.asList(1, 1L, 1.0, 1f, 'a', "a", true, null, List.of(1), new int[] {1}.length, (byte) 1, (short) 1));
            StringBuilder b = new StringBuilder().append(all).append(all.indexOf(1L)).append(all.indexOf("a")).append(all.indexOf(null)).append(all.indexOf(List.of(1))).append(all.contains(2)).append(all.hashCode());
            for (Object o : all) b.append(o == null ? "null" : o.getClass().getName().startsWith("java.util") ? "list" : o.getClass().getSimpleName()).append(o instanceof Integer).append(o instanceof String);
            Map<Object, Object> m = new HashMap<>();
            for (Object o : all) m.put(o, m.size());
            return b.append(m).append(m.get("a")).append(m.get(1)).append(Arrays.asList(1, "1").equals(Arrays.asList(1, 1))).toString();
        });
        kase("copies of a handle", () -> {
            StringBuilder a = new StringBuilder("a"), b = a;
            b.append("b");
            Random r = new Random(42), s = r;
            int[] x = {1, 2}, y = x, z = x.clone();
            y[0] = 5;
            List<int[]> all = new ArrayList<>(List.of(x, z));
            all.get(0)[1] = 6;
            TreeMap<Integer, String> t = new TreeMap<>(Map.of(1, "a", 2, "b", 3, "c"));
            SortedMap<Integer, String> head = t.headMap(2), tail = t.tailMap(2), part = t.subMap(1, 3);
            tail.put(4, "d");
            return a + "" + a.equals(b) + a.equals(new StringBuilder("ab")) + r.nextInt() + s.nextInt() + r.nextInt(100) + Arrays.toString(x) + Arrays.toString(z) + (x == y) + x.equals(z) + Arrays.equals(x, z)
                + all.indexOf(y) + all.contains(new int[] {5, 6}) + head + tail + part + t + new TreeSet<>(t.keySet()).tailSet(3);
        });
        kase("arrays of three dimensions", () -> {
            int[][][] a = new int[2][3][1];
            a[1][2][0] = 5;
            String[][] b = {{"a", null}, {}};
            return Arrays.deepToString(a) + Arrays.deepToString(b) + a.length + a[1].length + then(() -> new int[1][2][-3].length) + Arrays.deepEquals(a, a.clone()) + Arrays.deepEquals(b, new String[][] {{"a", null}, {}});
        });
    }
}
