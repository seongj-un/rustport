import java.util.HashMap;
import java.util.HashSet;
import java.util.List;
import java.util.Map;
import java.util.Set;

class Bare {
    final int n = 1;
}

class Keyed {
    final int n;

    Keyed(int n) {
        this.n = n;
    }

    @Override
    public boolean equals(Object other) {
        return other instanceof Keyed && ((Keyed) other).n == n;
    }

    @Override
    public int hashCode() {
        return n;
    }

    @Override
    public String toString() {
        return "k" + n;
    }
}

enum Color {
    RED,
    BLUE
}

public class Main {
    static void bare() {
        System.out.println(new Bare());
    }

    static void keyed() {
        System.out.println(new Keyed(1));
    }

    static void hashed(Bare bare) {
        System.out.println(bare.hashCode());
    }

    static void walked(Set<Bare> all) {
        for (Bare each : all) {
            System.out.println(each.n);
        }
    }

    static void walkedKeys(Set<Keyed> all) {
        for (Keyed each : all) {
            System.out.println(each.n);
        }
    }

    static void colors(Map<Color, Integer> all) {
        for (Color each : all.keySet()) {
            System.out.println(each);
        }
    }

    static void words(Set<String> all) {
        for (String each : all) {
            System.out.println(each);
        }
    }

    static void fixed() {
        for (String each : Set.of("a", "b")) {
            System.out.println(each);
        }
    }

    static long now() {
        return System.currentTimeMillis();
    }

    static void thread() {
        new Thread(() -> System.out.println("x")).start();
    }

    static void half(String text) {
        System.out.println(text.charAt(0) + "");
    }

    public static void main(String[] args) {
        bare();
        keyed();
        hashed(new Bare());
        walked(new HashSet<>(List.of(new Bare())));
        walkedKeys(new HashSet<>(List.of(new Keyed(1))));
        colors(new HashMap<>(Map.of(Color.RED, 1)));
        words(new HashSet<>(List.of("a")));
        fixed();
        System.out.println(now());
        thread();
        half("a");
    }
}
