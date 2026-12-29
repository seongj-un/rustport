package shop;

import static shop.model.Money.zero;

import java.util.ArrayList;
import java.util.List;
import java.util.function.Function;
import shop.model.Money;
import shop.model.Price;
import shop.model.Unit;

public class Main {
    static final int LIMIT = 4 * 1024;
    private static final String GREETING = "안녕 " + LIMIT;
    static final char MARK = 'x';
    static final double NONE = 0.0 / 0.0;
    static final int[] SQUARES;
    static int made = 1;
    static final List<String> NAMES = new ArrayList<>();

    static {
        SQUARES = new int[4];
        SQUARES[1] = made;
    }

    private final long id = made++;
    private String label;

    {
        label = "no " + id;
    }

    Main() {
        this("plain");
    }

    Main(String label) {
        this.label = label;
    }

    class Counter {
        int seen;

        void see() {
            seen++;
            label = label + seen;
        }
    }

    class Idle {
        byte small;
        short middle;
        float real;
    }

    static class Pair<A extends Comparable<A>, B> {
        final A first;
        final B second;

        Pair(A first, B second) {
            this.first = first;
            this.second = second;
        }

        <C> Pair<A, C> with(C other) {
            return new Pair<>(first, other);
        }
    }

    interface Rule {
        int DEPTH = 3;

        boolean allows(String name);

        default boolean both(String a, String b) {
            return allows(a) && allows(b);
        }

        static Rule any() {
            return name -> true;
        }
    }

    Rule limit(int most) {
        final int spare = 1;
        class Longest implements Rule {
            int longest;

            @Override
            public boolean allows(String name) {
                longest = Math.max(longest, name.length());
                return longest <= most + spare + id;
            }
        }
        return new Longest();
    }

    static Rule starting(String prefix) {
        return new Rule() {
            @Override
            public boolean allows(String name) {
                return name.startsWith(prefix);
            }
        };
    }

    static <T extends Comparable<T>> T largest(List<? extends T> all, Function<? super T, String> show, T first) {
        T best = first;
        for (T each : all) {
            if (each.compareTo(best) > 0) {
                best = each;
            }
        }
        System.out.println(show.apply(best));
        return best;
    }

    static long total(Price... prices) {
        long sum = zero().cents();
        for (Price price : prices) {
            sum += price.cents();
        }
        return sum;
    }

    public static void main(String[] args) {
        Main main = new Main();
        main.new Counter().see();
        System.out.println(main.label + main.new Idle().small);
        System.out.println(new Pair<>("a", 1).with('c').second + GREETING + MARK + NONE + SQUARES[1] + NAMES.size());
        System.out.println(main.limit(3).both("ab", "abc") + " " + starting("a").allows("b") + Rule.any().allows("") + Rule.DEPTH);
        System.out.println(largest(List.of(1, 2), n -> "n" + n, 0));
        System.out.println(total(new Money(5), Unit.PIECE.price()) + Unit.valueOf("KILO").factor(2));
    }
}
