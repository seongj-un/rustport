// The programs of tests_maps.rs: random steps on maps and sets.
// JvmCollections.java runs them and says how.

import java.util.*;
import java.util.function.*;

public class JvmMaps extends JvmCollections {
    static void sweeps() {
        sweep("MAP", 1500, JvmMaps::mapRun);
        sweep("SET", 1000, JvmMaps::setRun);
        sweep("TREE", 600, JvmMaps::treeRun);
        sweep("PART", 600, JvmMaps::partRun);
        sweep("ENUM", 400, JvmMaps::enumRun);
    }

    /** What the keys of a run are multiplied with: with 16 they share the
     *  bins of a small table. */
    static int scale;

    static Integer someKey(Rng r) {
        Integer i = some(r);
        return i == null ? null : i * scale;
    }

    static Map<Integer, Integer> someEntries(Rng r, int most) {
        Map<Integer, Integer> m = new LinkedHashMap<>();
        for (int n = r.below(most + 1); n > 0; n--) {
            Integer k = someKey(r);
            m.put(k, some(r));
        }
        return m;
    }

    @SuppressWarnings("unchecked")
    static Map<Integer, Integer> newMap(Rng r, List<Map<Integer, Integer>> vars) {
        Map<Integer, Integer> v = vars.get(r.below(vars.size())), s = someEntries(r, 9);
        Integer a = someKey(r), b = someKey(r), x = some(r);
        boolean i = r.below(2) == 0, j = r.below(2) == 0;
        Comparator<Integer> by = order(r);
        int op = r.below(22), n = r.below(20) - 1;
        if (op < 6 || op > 9 && r.below(3) > 0) s.remove(null);
        switch (op) {
            case 0: return new TreeMap<>(s);
            case 1: case 2: {
                Map<Integer, Integer> m = new TreeMap<>(by);
                m.putAll(s);
                return m;
            }
            case 3: return new TreeMap<>(v);
            case 4: return v instanceof SortedMap ? new TreeMap<>((SortedMap<Integer, Integer>) v) : new TreeMap<>();
            case 5: {
                Map<Integer, Integer> m = new TreeMap<>();
                m.putAll(v);
                return m;
            }
            case 6: return new HashMap<>(s);
            case 7: return new HashMap<>(v);
            case 8: {
                Map<Integer, Integer> m = new HashMap<>(n);
                m.putAll(s);
                return m;
            }
            case 9: return new LinkedHashMap<>(v);
            case 10: {
                Map<Integer, Integer> m = new LinkedHashMap<>(n, 0.75f, true);
                m.putAll(s);
                return m;
            }
            case 11: return Collections.unmodifiableMap(v);
            case 12: return n % 2 == 0 ? Collections.emptyMap() : Collections.singletonMap(a, x);
            case 13: return n % 2 == 0 ? Map.of() : Map.of(a, x);
            case 14: return sizeOf(v.keySet()) > 1 ? s : Map.copyOf(v);
            default: {
                if (!(v instanceof NavigableMap)) return v instanceof SortedMap ? ((SortedMap<Integer, Integer>) v).headMap(a) : new TreeMap<>(s);
                NavigableMap<Integer, Integer> t = (NavigableMap<Integer, Integer>) v;
                switch (op) {
                    case 15: return t.descendingMap();
                    case 16: return t.headMap(a, i);
                    case 17: return t.tailMap(a, i);
                    case 18: case 19: return t.subMap(a, i, b, j);
                    case 20: return t.subMap(a, b);
                    default: return Collections.unmodifiableSortedMap(t);
                }
            }
        }
    }

    /** A change of any map for a callback. */
    static Side mapChange(Rng r, List<Map<Integer, Integer>> vars) {
        Map<Integer, Integer> m = vars.get(r.below(vars.size())), many = someEntries(r, 20);
        Integer k = someKey(r), x = some(r);
        int op = r.below(8);
        return new Side(r.below(3) == 0 ? r.below(5) : -1, () -> {
            switch (op) {
                case 0: case 1: m.put(k, x); break;
                case 2: m.putAll(many); break;
                case 3: case 4: m.remove(k); break;
                case 5: m.clear(); break;
                case 6: m.get(k); break;
                default: throw new IllegalStateException("callback");
            }
        });
    }

    static final int MAP_STEPS = 50;

    @SuppressWarnings("unchecked")
    static void mapRun(Rng r, Digest d) {
        scale = r.pick(1, 1, 16, 7);
        List<Map<Integer, Integer>> vars = new ArrayList<>();
        vars.add(new HashMap<>(someEntries(r, 9)));
        vars.add(new LinkedHashMap<>(someEntries(r, 9)));
        vars.add(new TreeMap<>());
        List<Iterator<Map.Entry<Integer, Integer>>> its = new ArrayList<>();
        its.add(vars.get(0).entrySet().iterator());
        its.add(vars.get(1).entrySet().iterator());
        Map.Entry<Integer, Integer>[] kept = new Map.Entry[] {Map.entry(1, 2), Map.entry(3, 4)};
        for (int step = 0; step < MAP_STEPS; step++) {
            int at = r.below(vars.size()), which = r.below(its.size());
            Map<Integer, Integer> m = vars.get(at);
            StringBuilder all = new StringBuilder();
            switch (r.below(5)) {
                case 0: all.append(viewStep(r, m, vars)); break;
                case 1: all.append(entryStep(r, m, vars)); break;
                case 2: all.append(m instanceof NavigableMap ? sortedStep(r, (NavigableMap<Integer, Integer>) m) : ""); break;
                default: all.append(mapStep(r, m, vars));
            }
            if (r.below(3) == 0) {
                all.append(" new").append(result(() -> {
                    vars.set(at, newMap(r, vars));
                    return vars.get(at).getClass().getName();
                }));
            }
            if (r.below(3) == 0) {
                all.append(" it").append(result(() -> {
                    its.set(which, vars.get(at).entrySet().iterator());
                    return "";
                }));
            }
            for (int n = r.below(4); n > 0; n--) {
                int what = r.below(7);
                Integer x = some(r);
                all.append(" it").append(what).append(result(() -> {
                    Iterator<Map.Entry<Integer, Integer>> it = its.get(which);
                    switch (what) {
                        case 0: return it.hasNext();
                        case 1: it.remove(); return "";
                        case 2: return kept[which].setValue(x);
                        case 3: return kept[which].equals(kept[1 - which]) + " " + kept[which].hashCode();
                        default: return kept[which] = it.next();
                    }
                }));
            }
            for (Map<Integer, Integer> v : vars) all.append(' ').append(text(v));
            all.append(text(kept[0])).append(text(kept[1]));
            d.add(all.toString());
        }
    }

    static String mapStep(Rng r, Map<Integer, Integer> m, List<Map<Integer, Integer>> vars) {
        Map<Integer, Integer> other = vars.get(r.below(vars.size()));
        int o = sizeOf(m.keySet()) > 30 ? 0 : r.below(27), rest = r.below(5);
        Integer k = someKey(r), x = some(r);
        Side side = mapChange(r, vars);
        StringBuilder seen = new StringBuilder();
        String got = result(() -> {
            switch (o) {
                case 0: m.clear(); return "";
                case 1: case 2: case 3: return m.put(k, x);
                case 4: return m.get(k);
                case 5: return m.remove(k);
                case 6: return m.putIfAbsent(k, x);
                case 7: return m.replace(k, x);
                case 8: return m.getOrDefault(k, 99);
                case 9: return m.containsKey(k);
                case 10: return m.containsValue(x);
                case 11: m.putAll(other); return "";
                case 12: return m.equals(other) + " " + m.hashCode();
                case 13: case 14: return m.merge(k, x, (a, b) -> {
                    seen.append(a).append(b);
                    side.tick();
                    return rest == 0 ? null : (Integer) (a * 2 + b);
                });
                case 15: case 16: return m.compute(k, (a, b) -> {
                    seen.append(a).append(b);
                    side.tick();
                    return rest == 0 ? null : (Integer) ((b == null ? 0 : b) + 1);
                });
                case 17: return m.computeIfPresent(k, (a, b) -> {
                    seen.append(a).append(b);
                    side.tick();
                    return rest == 0 ? null : (Integer) (b + 1);
                });
                case 18: case 19: return m.computeIfAbsent(k, a -> {
                    seen.append(a);
                    side.tick();
                    return rest == 0 ? null : (Integer) rest;
                });
                case 20: case 21: m.forEach((a, b) -> {
                    seen.append(a).append('=').append(b).append(',');
                    side.tick();
                }); return "";
                case 22: m.replaceAll((a, b) -> {
                    seen.append(a).append('=').append(b).append(',');
                    side.tick();
                    return b != null && b % 5 == rest ? null : (Integer) (b == null ? 1 : b % 12 + 1);
                }); return "";
                case 23: for (Map.Entry<Integer, Integer> e : m.entrySet()) {
                    seen.append(e).append(',');
                    if (rest == 1) e.setValue(x);
                    side.tick();
                } return "";
                case 24: for (Integer a : m.keySet()) {
                    Integer b = m.get(a);
                    seen.append(a).append('=').append(b).append(',');
                    side.tick();
                } return "";
                case 25: return m.size() + " " + m.isEmpty();
                default: for (Integer b : m.values()) {
                    seen.append(b).append(',');
                    side.tick();
                } return "";
            }
        });
        return "m" + o + got + " " + seen;
    }

    /** The keys and values as collections, among those of other maps. */
    static String viewStep(Rng r, Map<Integer, Integer> m, List<Map<Integer, Integer>> vars) {
        List<Collection<Integer>> others = new ArrayList<>();
        others.add(vars.get(r.below(vars.size())).keySet());
        others.add(vars.get(r.below(vars.size())).values());
        List<Integer> list = new ArrayList<>();
        for (int n = r.below(9); n > 0; n--) list.add(someKey(r));
        others.add(list);
        return "v" + collectionStep(r, r.below(2) == 0 ? m.keySet() : m.values(), others);
    }

    static String entryStep(Rng r, Map<Integer, Integer> m, List<Map<Integer, Integer>> vars) {
        Set<Map.Entry<Integer, Integer>> s = m.entrySet(), other = vars.get(r.below(vars.size())).entrySet();
        int o = r.below(12), rest = r.below(3);
        Map.Entry<Integer, Integer> e = new AbstractMap.SimpleEntry<>(someKey(r), some(r));
        Side side = mapChange(r, vars);
        StringBuilder seen = new StringBuilder();
        String got = result(() -> {
            switch (o) {
                case 0: return s.contains(e);
                case 1: return s.remove(e);
                case 2: return s.removeAll(other);
                case 3: return s.retainAll(other);
                case 4: case 5: return s.removeIf(x -> {
                    seen.append(x).append(',');
                    side.tick();
                    return x.hashCode() % 3 == rest;
                });
                case 6: s.forEach(x -> {
                    seen.append(x).append(',');
                    if (rest == 1) x.setValue(e.getValue());
                    side.tick();
                }); return "";
                case 7: return s.equals(other) + " " + s.hashCode() + s;
                case 8: s.clear(); return "";
                case 9: return new ArrayList<>(s).toString();
                case 10: return s.containsAll(other);
                default: return s.add(e);
            }
        });
        return "e" + o + got + " " + seen;
    }

    static String sortedStep(Rng r, NavigableMap<Integer, Integer> m) {
        int o = r.below(26);
        Integer a = someKey(r), b = someKey(r);
        boolean i = r.below(2) == 0, j = r.below(2) == 0;
        return "n" + o + result(() -> {
            switch (o) {
                case 0: return m.firstKey();
                case 1: return m.lastKey();
                case 2: return m.firstEntry();
                case 3: return m.lastEntry();
                case 4: case 5: return m.pollFirstEntry();
                case 6: case 7: return m.pollLastEntry();
                case 8: return m.floorKey(a);
                case 9: return m.ceilingKey(a);
                case 10: return m.higherKey(a);
                case 11: return m.lowerKey(a);
                case 12: return m.floorEntry(a);
                case 13: return m.ceilingEntry(a);
                case 14: return m.higherEntry(a);
                case 15: return m.lowerEntry(a);
                case 16: return m.descendingMap();
                case 17: return m.navigableKeySet();
                case 18: return m.descendingKeySet();
                case 19: return m.headMap(a, i);
                case 20: return m.tailMap(a, i).size();
                case 21: return m.subMap(a, i, b, j) + " " + m.subMap(a, i, b, j).size();
                case 22: return m.descendingMap().subMap(a, i, b, j).firstEntry();
                case 23: return m.navigableKeySet().subSet(a, i, b, j);
                case 24: {
                    Map.Entry<Integer, Integer> e = m.firstEntry();
                    return e == null ? null : e.setValue(1);
                }
                default: return new TreeMap<>(m).equals(m) + " " + new TreeSet<>(m.navigableKeySet()).descendingSet();
            }
        });
    }

    // ---------------------------------------------------------- sets

    static Collection<Integer> newSet(Rng r, List<Collection<Integer>> vars) {
        Collection<Integer> v = vars.get(r.below(vars.size()));
        List<Integer> s = somes(r, 16);
        Integer a = some(r), b = some(r);
        boolean i = r.below(2) == 0, j = r.below(2) == 0;
        Comparator<Integer> by = order(r);
        int op = r.below(24), n = r.below(20) - 1;
        if (r.below(3) > 0) s.removeIf(y -> y == null);
        switch (op) {
            case 0: return new HashSet<>(s);
            case 1: return new HashSet<>(v);
            case 2: {
                Set<Integer> set = new HashSet<>(n);
                set.addAll(v);
                return set;
            }
            case 3: return new LinkedHashSet<>(s);
            case 4: return new LinkedHashSet<>(v);
            case 5: case 6: {
                Set<Integer> set = new TreeSet<>(by);
                set.addAll(s);
                return set;
            }
            case 7: return new TreeSet<>(s);
            case 8: return new TreeSet<>(v);
            case 9: return v instanceof SortedSet ? new TreeSet<>((SortedSet<Integer>) v) : new TreeSet<>();
            case 10: return n % 2 == 0 ? Collections.emptySet() : Collections.singleton(a);
            case 11: return n % 2 == 0 ? Set.of() : Set.of(a);
            case 12: return sizeOf(v) > 1 ? s : Set.copyOf(v);
            case 13: return v instanceof Set ? Collections.unmodifiableSet((Set<Integer>) v) : new HashSet<>();
            case 14: return Collections.unmodifiableCollection(v);
            case 15: return new PriorityQueue<>(v);
            case 16: return new ArrayList<>(v);
            default: {
                if (!(v instanceof NavigableSet)) return v instanceof SortedSet ? ((SortedSet<Integer>) v).tailSet(a) : new TreeSet<>(s);
                NavigableSet<Integer> t = (NavigableSet<Integer>) v;
                switch (op) {
                    case 17: return t.descendingSet();
                    case 18: return t.headSet(a, i);
                    case 19: return t.tailSet(a, i);
                    case 20: case 21: return t.subSet(a, i, b, j);
                    case 22: return t.subSet(a, b);
                    default: return Collections.unmodifiableSortedSet(t);
                }
            }
        }
    }

    static void setRun(Rng r, Digest d) {
        List<Collection<Integer>> vars = new ArrayList<>();
        vars.add(new HashSet<>(somes(r, 12)));
        vars.add(new TreeSet<>());
        vars.add(new LinkedHashSet<>(somes(r, 12)));
        run(r, d, vars, JvmMaps::newSet, (r2, c) -> {
            if (!(c instanceof NavigableSet)) return "";
            NavigableSet<Integer> s = (NavigableSet<Integer>) c;
            int o = r2.below(16);
            Integer a = some(r2), b = some(r2);
            boolean i = r2.below(2) == 0, j = r2.below(2) == 0;
            return "t" + o + result(() -> {
                switch (o) {
                    case 0: return s.first();
                    case 1: return s.last();
                    case 2: return s.floor(a);
                    case 3: return s.ceiling(a);
                    case 4: return s.higher(a);
                    case 5: return s.lower(a);
                    case 6: return s.pollFirst();
                    case 7: return s.pollLast();
                    case 8: return s.descendingSet();
                    case 9: {
                        List<Integer> back = new ArrayList<>();
                        for (Iterator<Integer> it = s.descendingIterator(); it.hasNext(); ) back.add(it.next());
                        return back;
                    }
                    case 10: return s.headSet(a);
                    case 11: return s.tailSet(a);
                    case 12: return s.subSet(a, b);
                    case 13: return s.subSet(a, i, b, j) + " " + s.subSet(a, i, b, j).size();
                    default: return s.add(a);
                }
            });
        });
    }

    // ------------------------------ how a tree compares, and its shape

    /** A map whose keys record how they are compared, some by orders that
     *  break the rules. */
    static void treeRun(Rng r, Digest d) {
        int kind = r.pick(0, 1, 2, 3, 4, 5), range = r.pick(20, 200, 3000);
        int[] calls = {-1};
        long[] log = {0};
        IntFunction<Item> item = n -> new Item(n, kind, calls, log);
        TreeMap<Item, Integer> m = r.below(2) == 0 ? new TreeMap<>() : new TreeMap<>((x, y) -> x.compareTo(y));
        for (int step = 0; step < 60; step++) {
            int o = r.below(14), value = step;
            Item k = item.apply(r.below(range));
            Item[] some = new Item[r.below(12)];
            for (int i = 0; i < some.length; i++) some[i] = item.apply(r.below(range));
            calls[0] = r.below(12) == 0 ? r.below(6) : -1;
            TreeMap<Item, Integer> map = m;
            String got = result(() -> {
                switch (o) {
                    case 0: case 1: case 2: case 3: for (Item x : some) map.put(x, value); return "";
                    case 4: case 5: for (Item x : some) map.remove(x); return "";
                    case 6: return map.get(k);
                    case 7: return map.floorKey(k);
                    case 8: return map.higherEntry(k);
                    case 9: return map.merge(k, 1, Integer::sum);
                    case 10: return map.computeIfAbsent(k, x -> value);
                    case 11: return map.compute(k, (x, old) -> old == null ? value : null);
                    case 12: {
                        int[] left = {0};
                        map.keySet().removeIf(x -> left[0]++ % 3 == 0);
                        return "";
                    }
                    default: return map.pollFirstEntry();
                }
            });
            calls[0] = -1;
            if (r.below(12) == 0) m = new TreeMap<>(m);
            d.add(o + got + " " + Long.toHexString(log[0]) + " " + m);
        }
    }

    /** The same for the parts of a tree, all by orders that keep the
     *  rules. */
    static void partRun(Rng r, Digest d) {
        int kind = r.pick(0, 1, 2), range = r.pick(8, 20);
        int[] calls = {-1};
        long[] log = {0};
        TreeMap<Item, Integer> m = new TreeMap<>();
        NavigableMap<Item, Integer> part = m;
        for (int step = 0; step < 60; step++) {
            int o = r.below(37), value = step;
            Item k = new Item(r.below(range), kind, calls, log), k2 = new Item(r.below(range), kind, calls, log);
            boolean i = r.below(2) == 0, j = r.below(2) == 0;
            calls[0] = r.below(12) == 0 ? r.below(6) : -1;
            if (step % 3 == 0) result(() -> m.put(k2, value));
            NavigableMap<Item, Integer> p = part;
            NavigableMap<?, ?>[] next = {r.below(5) == 0 ? m : p};
            String got = result(() -> {
                switch (o) {
                    case 0: return p.size();
                    case 1: return p.isEmpty();
                    case 2: return p.get(k);
                    case 3: return p.getOrDefault(k, 99);
                    case 4: return p.containsKey(k);
                    case 5: return p.containsValue(value - 3);
                    case 6: return p.put(k, value);
                    case 7: return p.putIfAbsent(k, value);
                    case 8: return p.replace(k, value);
                    case 9: return p.remove(k);
                    case 10: return p.merge(k, 1, Integer::sum);
                    case 11: return p.compute(k, (x, old) -> old == null ? value : null);
                    case 12: return p.computeIfAbsent(k, x -> value);
                    case 13: return p.computeIfPresent(k, (x, old) -> old % 2 == 0 ? null : 1);
                    case 14: return p.firstKey();
                    case 15: return p.lastEntry();
                    case 16: return p.floorKey(k);
                    case 17: return p.ceilingEntry(k);
                    case 18: return p.lowerEntry(k);
                    case 19: return p.higherKey(k);
                    case 20: return p.pollFirstEntry();
                    case 21: return p.pollLastEntry();
                    case 22: next[0] = p.descendingMap(); return "";
                    case 23: next[0] = p.headMap(k, i); return "";
                    case 24: next[0] = p.tailMap(k, i); return "";
                    case 25: next[0] = p.subMap(k, i, k2, j); return "";
                    case 26: return p.keySet().remove(k);
                    case 27: return p.entrySet().remove(Map.entry(k, value - 2)) + " " + p.entrySet().contains(Map.entry(k, value - 2));
                    case 28: return p.keySet().removeAll(Arrays.asList(k, k2)) + " " + p.navigableKeySet().pollFirst();
                    case 29: return p.keySet().retainAll(m.tailMap(k, true).keySet());
                    case 30: return p.values().remove(value - 4);
                    case 31: return p.equals(m) + " " + m.equals(p);
                    case 32: return p.navigableKeySet().headSet(k, i) + " " + p.descendingKeySet().first();
                    case 33: if (value % 4 == 0) p.clear(); return "";
                    case 34: return new TreeMap<>(p).lastKey();
                    case 35: p.replaceAll((x, old) -> old + 1); return "";
                    default: return new HashSet<>(p.values()).size() + " " + new ArrayList<>(p.keySet());
                }
            });
            calls[0] = -1;
            @SuppressWarnings("unchecked") NavigableMap<Item, Integer> after = (NavigableMap<Item, Integer>) next[0];
            part = after;
            String logged = Long.toHexString(log[0]);
            d.add(o + got + " " + logged + " " + text(p) + m);
        }
    }

    // --------------------------------------------------------- enums

    enum Small { ONE, TWO, THREE, FOUR, FIVE, SIX }

    /** More than the 64 that fit into one word. */
    enum Big {
        B0, B1, B2, B3, B4, B5, B6, B7, B8, B9, B10, B11, B12, B13, B14, B15, B16, B17, B18, B19, B20, B21, B22, B23, B24, B25, B26,
        B27, B28, B29, B30, B31, B32, B33, B34, B35, B36, B37, B38, B39, B40, B41, B42, B43, B44, B45, B46, B47, B48, B49, B50, B51,
        B52, B53, B54, B55, B56, B57, B58, B59, B60, B61, B62, B63, B64, B65, B66, B67, B68, B69
    }

    static void enumRun(Rng r, Digest d) {
        if (r.below(2) == 0) enumRun(r, d, Small.class, Small.values(), 1);
        else enumRun(r, d, Big.class, Big.values(), 6);
    }

    static <E extends Enum<E>> void enumRun(Rng r, Digest d, Class<E> type, E[] all, int by) {
        EnumMap<E, Integer> m = new EnumMap<>(type);
        EnumSet<E> s = EnumSet.noneOf(type);
        List<Map.Entry<E, Integer>> kept = new ArrayList<>();
        for (int step = 0; step < 40; step++) {
            int o = r.below(28), at = r.below(all.length), value = step;
            E x = all[at], y = all[r.below(all.length)];
            List<E> some = new ArrayList<>();
            for (int n = r.below(5 * by); n > 0; n--) some.add(all[r.below(all.length)]);
            Side side = new Side(r.below(4), () -> {
                m.put(x, value);
                s.add(x);
                m.remove(y);
                s.remove(y);
            });
            StringBuilder seen = new StringBuilder();
            // The runtime does not know what is left of an entry that an
            // iterator removed.
            if (o >= 8 && o <= 10) kept.clear();
            String got = result(() -> {
                switch (o) {
                    case 0: return m.put(x, value);
                    case 1: for (E e : some) m.put(e, value); return "";
                    case 2: return m.remove(x);
                    case 3: return m.get(x) + " " + m.containsKey(y) + m.containsValue(value - 2);
                    case 4: return m.merge(x, 1, Integer::sum);
                    case 5: return m.computeIfAbsent(x, k -> value);
                    case 6: return m.compute(x, (k, old) -> old == null ? value : null);
                    case 7: for (Map.Entry<E, Integer> e : m.entrySet()) {
                        seen.append(e).append(',');
                        side.tick();
                        if (m.containsKey(e.getKey())) e.setValue(e.getValue() + 1);
                        if (at % 2 == 0) kept.add(e);
                    } return "";
                    case 8: m.keySet().removeIf(k -> k.ordinal() % 3 == 0); return "";
                    case 9: m.values().retainAll(Arrays.asList(value - 1, value - 2, value - 3, value - 4)); return "";
                    case 10: m.keySet().removeAll(some); return "";
                    case 11: return new EnumMap<>(m).equals(m) + " " + new EnumMap<>((Map<E, Integer>) new TreeMap<>(m)) + new TreeMap<>(m).equals(m);
                    case 12: s.addAll(some); return "";
                    case 13: return s.add(x) + " " + s.add(y);
                    case 14: return s.remove(x);
                    case 15: s.removeAll(some); return "";
                    case 16: s.retainAll(some); return "";
                    case 17: return s.contains(x) + " " + s.containsAll(some);
                    case 18: for (E e : s) {
                        seen.append(e).append(',');
                        side.tick();
                    } return "";
                    case 19: s.removeIf(e -> e.ordinal() % 3 == 1); return "";
                    case 20: s.addAll(EnumSet.range(x, y)); return "";
                    case 21: return EnumSet.copyOf(some) + " " + EnumSet.of(x, y) + new TreeSet<>(some).equals(EnumSet.copyOf(some));
                    case 22: s.addAll(EnumSet.allOf(type)); return s.size();
                    case 23: if (at % 3 == 0) s.clear(); else m.clear(); return "";
                    case 24: return s.addAll(m.keySet()) + " " + new PriorityQueue<>(some) + new HashSet<>(some).equals(EnumSet.copyOf(some)) + new HashSet<>(some).containsAll(s);
                    case 25: kept.clear(); if (at % 3 == 0) kept.addAll(m.entrySet()); else kept.addAll(new ArrayList<>(m.entrySet())); return "";
                    case 26: {
                        Iterator<Map.Entry<E, Integer>> it = m.entrySet().iterator();
                        Map.Entry<E, Integer> e = it.next();
                        kept.removeIf(k -> k.getKey() == e.getKey());
                        it.remove();
                        return e.equals(e);
                    }
                    default: s.retainAll(new HashSet<>(some)); return "" + Collections.max(some) + new TreeSet<>(new HashSet<>(some)) + EnumSet.copyOf(new HashSet<>(some));
                }
            });
            StringBuilder entries = new StringBuilder();
            for (Map.Entry<E, Integer> e : kept) entries.append(m.containsKey(e.getKey()) ? e.toString() : e.getKey().toString());
            d.add(o + got + " " + seen + m.size() + m + s.size() + s + entries);
        }
    }
}
