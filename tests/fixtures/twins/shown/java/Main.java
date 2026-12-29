import java.util.ArrayList;
import java.util.Collection;
import java.util.HashMap;
import java.util.HashSet;
import java.util.List;
import java.util.Map;

interface Val {
}

class InWith implements Val {
}

class InUp implements Val {
}

class InNode implements Val {
}

class InLow implements Val {
}

class InCast implements Val {
}

class InList implements Val {
}

class InDeep implements Val {
}

class InFull implements Val {
}

class InMap implements Val {
}

class Sure implements Val {
    @Override
    public String toString() {
        return "sure";
    }
}

enum Color {
    RED, GREEN
}

/** A value of a type below its own goes in. */
class Box<T> {
    T v;

    Box(T v) {
        this.v = v;
    }

    <U extends T> void with(U u) {
        v = u;
    }
}

class Chain<T> {
    Node first;

    Chain(T t) {
        first = new Node(t);
    }

    class Node {
        T v;

        Node(T v) {
            this.v = v;
        }

        void set(T t) {
            v = t;
        }
    }
}

class Base<T> {
    T v;

    Base(T v) {
        this.v = v;
    }
}

/** What it holds is in its declaration only. */
class Low extends Base<Val> {
    Low() {
        super(new InLow());
    }

    @Override
    public String toString() {
        return "low";
    }
}

class Case<T> {
    T v;

    Case(T v) {
        this.v = v;
    }
}

class Shelf<T> {
    T v;

    Shelf(T v) {
        this.v = v;
    }
}

record Full<T>(T held) {
}

/** It holds nothing but what has a text of its own. */
class Plain<T> {
    T v;

    Plain(T v) {
        this.v = v;
    }
}

public class Main {
    static <T, U extends T> T up(U u) {
        return u;
    }

    static void with() {
        Box<Val> b = new Box<>(new Sure());
        b.with(new InWith());
        System.out.println(b.v);
    }

    static void inner() {
        Chain<Val> c = new Chain<>(new Sure());
        c.first.set(new InNode());
        System.out.println(c.first.v);
    }

    static void found(Object o) {
        if (o instanceof Base<?> b) {
            System.out.println(b.v);
        }
    }

    static void cast() {
        Object o = new Case<Val>(new InCast());
        System.out.println(((Case<?>) o).v);
    }

    static void listed() {
        List<Val> in = new ArrayList<>();
        in.add(new InList());
        Object o = in;
        if (o instanceof List<?> all) {
            System.out.println(all.get(0));
        }
    }

    static void deeper() {
        Object o = List.of(List.of(new InDeep()));
        if (o instanceof List<?> all && all.get(0) instanceof List<?> in) {
            System.out.println(in.get(0));
        }
    }

    static void taken() {
        Object o = new Full<Val>(new InFull());
        if (o instanceof Full<?> full) {
            Object held = full.held();
            System.out.println(held);
        }
    }

    static void entries() {
        Map<String, Val> in = new HashMap<>();
        in.put("k", new InMap());
        Object o = in;
        if (o instanceof Map<?, ?> all) {
            System.out.println(all.get("k"));
        }
    }

    static void order() {
        Object o = new Shelf<Collection<Color>>(new HashSet<>(List.of(Color.RED, Color.GREEN)));
        if (o instanceof Shelf<?> b) {
            System.out.println(b.v);
        }
    }

    static void sure() {
        Object o = new Plain<>(new Sure());
        if (o instanceof Plain<?> b) {
            System.out.println(b.v);
        }
        Object p = List.of(new Sure());
        if (p instanceof List<?> all) {
            System.out.println(all.get(0));
        }
        Object q = Map.of("k", List.of(Color.RED));
        if (q instanceof Map<?, ?> all) {
            System.out.println(all.get("k"));
        }
    }

    /** Another box: what the first one holds is not in it. */
    static void mixed() {
        Box<String> a = new Box<>("a");
        System.out.println(a.v);
        Box<Sure> b = new Box<>(new Sure());
        System.out.println(b.v);
    }

    static String withNull() {
        Box<String> b = new Box<>("x");
        b.with(null);
        return b.v;
    }

    static String withText() {
        Box<String> b = new Box<>("x");
        b.with("y");
        return b.v;
    }

    static Object foundNull() {
        List<String> in = new ArrayList<>();
        in.add(null);
        Object o = in;
        return o instanceof List<?> all ? all.get(0) : "x";
    }

    public static void main(String[] args) {
        with();
        System.out.println(Main.<Val, InUp>up(new InUp()));
        inner();
        found(new Low());
        cast();
        listed();
        deeper();
        taken();
        entries();
        order();
        sure();
        mixed();
        System.out.println(withNull() + withText() + (foundNull() == null));
    }
}
