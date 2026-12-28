import java.util.Iterator;
import java.util.function.Supplier;

interface Visitor<R> {
    R visit(int n);
}

class Eval implements Visitor<String> {
    @Override
    public String visit(int n) {
        return n > 0 ? "n" : null;
    }
}

class Show implements Visitor<String> {
    @Override
    public String visit(int n) {
        return "s" + n;
    }
}

abstract class Expr {
    abstract <R> R accept(Visitor<R> visitor);
}

class Num extends Expr {
    final int n;

    Num(int n) {
        this.n = n;
    }

    @Override
    <R> R accept(Visitor<R> visitor) {
        return visitor.visit(n);
    }
}

class Base<T> {
    T held;

    Base(T held) {
        this.held = held;
    }

    T get() {
        return held;
    }

    void put(T value) {
        held = value;
    }
}

class Sub extends Base<String> {
    Sub() {
        super(null);
    }
}

class Full extends Base<String> {
    Full() {
        super("x");
    }
}

class Mid extends Base<String> {
    Mid(String text) {
        super(text);
    }
}

class Leaf extends Mid {
    Leaf() {
        super(null);
    }
}

class Outside extends Base<String> {
    Outside() {
        super("x");
    }
}

class Handed<T> extends Base<T> {
    Handed(T value) {
        super(value);
    }

    void clear() {
        put(null);
    }
}

interface Named extends Supplier<String> {
}

interface Sure extends Supplier<String> {
}

class Chain<T> implements Iterable<T> {
    class Node {
        final T value;
        Node next = null;

        Node(T value) {
            this.value = value;
        }
    }

    Node head = null;

    void add(T value) {
        Node node = new Node(value);
        node.next = head;
        head = node;
    }

    @Override
    public Iterator<T> iterator() {
        return new Iterator<T>() {
            Node at = head;

            @Override
            public boolean hasNext() {
                return at != null;
            }

            @Override
            public T next() {
                T value = at.value;
                at = at.next;
                return value;
            }
        };
    }
}

public class Main {
    static <B extends Base<String>> String take(B base) {
        return base.get();
    }

    static <V extends Visitor<String>> String ask(V visitor) {
        return visitor.visit(1);
    }

    static String said(Expr expr) {
        return expr.accept(new Show());
    }

    static String each(Chain<String> chain) {
        String last = "x";
        for (String text : chain) {
            last = text;
        }
        return last;
    }

    public static void main(String[] args) {
        new Outside().put(args.length > 9 ? "x" : null);
        Named named = () -> null;
        Sure sure = () -> "x";
        Chain<String> chain = new Chain<>();
        chain.add("a");
        System.out.println(named.get() + sure.get() + take(new Sub()) + ask(new Show()) + new Eval().visit(0));
        System.out.println(new Leaf().get() + new Full().get() + new Mid("x").get() + said(new Num(1)) + each(chain));
    }
}
