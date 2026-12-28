import java.util.ArrayList;
import java.util.Arrays;
import java.util.Collections;
import java.util.EnumMap;
import java.util.HashMap;
import java.util.HashSet;
import java.util.LinkedHashSet;
import java.util.List;
import java.util.Map;
import java.util.Set;
import java.util.TreeMap;
import java.util.stream.Collectors;

public class Main {
    enum Color {
        RED, GREEN
    }

    static class Plain {
        int x;
    }

    static class Own {
        int x;

        @Override
        public int hashCode() {
            return x;
        }

        @Override
        public boolean equals(Object other) {
            return other instanceof Own own && own.x == x;
        }
    }

    record Mixed(String name, Color color) {
    }

    record Good(String name, int number) {
    }

    static Map<Color, Integer> colors() {
        Map<Color, Integer> colors = new HashMap<>();
        colors.put(Color.RED, 1);
        return colors;
    }

    static <T> Set<T> with(Set<T> set, T value) {
        set.add(value);
        return set;
    }

    static void differs() {
        Map<Color, Integer> colors = colors();
        for (String each : Set.of("a", "b")) {
            System.out.println(each);
        }
        for (Color each : colors.keySet()) {
            System.out.println(each);
        }
        System.out.println(colors);
        String joined = colors.keySet().stream().map(Color::name).collect(Collectors.joining(","));
        List<Color> listed = new ArrayList<>(colors.keySet());
        for (Mixed each : with(new HashSet<>(), new Mixed("m", Color.RED))) {
            System.out.println(each.name());
        }
        System.out.println(List.copyOf(Map.of("a", 1, "b", 2).keySet()));
        colors.forEach((color, number) -> System.out.println(color));
    }

    static void stays() {
        Map<Color, Integer> colors = colors();
        for (String each : Set.of("a")) {
            System.out.println(each);
        }
        for (Color each : new EnumMap<>(colors).keySet()) {
            System.out.println(each);
        }
        new TreeMap<>(colors).forEach((color, number) -> System.out.println(color));
        List<Color> sorted = new ArrayList<>(colors.keySet());
        Collections.sort(sorted);
        int sum = colors.values().stream().mapToInt(Integer::intValue).sum();
        String joined = colors.keySet().stream().map(Color::name).sorted().collect(Collectors.joining(","));
        for (Own each : keptOwn()) {
            System.out.println(each.x);
        }
        for (Good each : keptGood()) {
            System.out.println(each);
        }
        for (String each : keptText()) {
            System.out.println(each);
        }
        for (Plain each : keptPlain()) {
            System.out.println(each.x);
        }
        System.out.println(colors.containsKey(Color.RED) + " " + colors.size() + Map.of("a", 1, "b", 2).get("a"));
    }

    static Set<Own> keptOwn() {
        Set<Own> all = new HashSet<>();
        all.add(new Own());
        return all;
    }

    static Set<Good> keptGood() {
        Set<Good> all = new HashSet<>();
        all.add(new Good("g", 1));
        return all;
    }

    static Set<String> keptText() {
        return new HashSet<>(List.of("t", "u"));
    }

    static Set<Plain> keptPlain() {
        Set<Plain> all = new LinkedHashSet<>();
        all.add(new Plain());
        return all;
    }

    static <T> void show(T value) {
        System.out.println(value);
    }

    static <T> void quiet(T value) {
        System.out.println(value);
    }

    static void texts(Object text) {
        Plain plain = new Plain();
        int[] numbers = {1};
        Runnable action = () -> { };
        System.out.println("x" + plain);
        String made = String.valueOf(plain);
        System.out.println(List.of(plain));
        System.out.println(numbers);
        System.out.println(action);
        System.out.println(String.format("%s", plain));
        show(plain);
        System.out.println(plain.hashCode());
        System.out.println(Color.RED.hashCode());
        quiet("s");
        System.out.println(Arrays.toString(numbers) + new Good("a", 1) + Color.RED + text + "abc".hashCode() + new Own().hashCode());
    }

    public static void main(String[] args) {
        differs();
        stays();
        texts("text");
    }
}
