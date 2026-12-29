import java.util.ArrayList;
import java.util.HashSet;
import java.util.List;
import java.util.Set;

class Counter {
    int n = 0;

    int next() {
        n++;
        return n;
    }

    int twice() {
        next();
        return next();
    }

    int seen() {
        return n;
    }
}

class Bag {
    final List<String> all = new ArrayList<>();

    void add(String one) {
        all.add(one);
    }
}

class Built {
    final String name;
    final int size;

    Built(String name) {
        this.name = name.trim();
        size = name.length();
    }
}

class Leaking {
    static final List<Leaking> ALL = new ArrayList<>();
    final String name;

    Leaking() {
        ALL.add(this);
        name = "x".trim();
    }
}

class InSet {
    final int n;

    InSet(int n) {
        this.n = n;
    }
}

class Compared {
    final int n;

    Compared(int n) {
        this.n = n;
    }
}

class Plain {
    final int n;

    Plain(int n) {
        this.n = n;
    }
}

enum Level {
    LOW(1),
    HIGH(5);

    final int weight;

    Level(int weight) {
        this.weight = weight;
    }
}

abstract class Shape {
    abstract double area();
}

class Square extends Shape {
    final double side;

    Square(double side) {
        this.side = side;
    }

    double area() {
        return side * side;
    }
}

class List2 {
    int size = 0;

    class Walk {
        int at = 0;

        boolean more() {
            return at < size;
        }

        void step() {
            at++;
        }
    }

    Walk walk() {
        return new Walk();
    }

    void grow() {
        size++;
    }
}

public class Main {
    static int total = 0;
    static final int LIMIT = 10;
    static final List<String> NAMES = List.of("a");
    static final int PARSED = Integer.parseInt("12");

    static void add(int n) {
        total += n;
    }

    public static void main(String[] args) {
        Counter counter = new Counter();
        System.out.println(counter.twice() + counter.seen());
        new Bag().add("x");
        System.out.println(new Built("a").name);
        new Leaking();
        Set<InSet> set = new HashSet<>();
        set.add(new InSet(1));
        System.out.println(set.size());
        System.out.println(new Compared(1) == new Compared(1));
        System.out.println(new Plain(1).n);
        System.out.println(Level.HIGH.weight);
        Shape shape = new Square(2);
        System.out.println(shape.area());
        List2 list = new List2();
        list.grow();
        List2.Walk walk = list.walk();
        while (walk.more()) {
            walk.step();
        }
        add(LIMIT + PARSED);
        System.out.println(total + NAMES.get(0));
    }
}
