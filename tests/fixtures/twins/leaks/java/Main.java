import java.util.ArrayList;
import java.util.List;
import java.util.function.IntSupplier;

/** Reads and sets its own fields only, and calls what is not its own. */
class Quiet {
    int n;
    int m;

    Quiet(int n) {
        this.n = n;
        m = this.n + Main.twice(n);
        m += Math.max(n, m);
    }
}

class Two {
    String name = "x";

    Two() {
    }

    Two(int n) {
        show();
    }

    Two(String s) {
        this(1);
    }

    Two(boolean b) {
        this();
    }

    private void show() {
        System.out.println(name);
    }
}

class Mid {
    int n = 1;

    Mid(boolean b) {
    }

    Mid(int n) {
        Main.next(this);
    }
}

class Below extends Mid {
    Below() {
        super(true);
    }

    Below(int n) {
        super(n);
    }

    int read() {
        return n;
    }
}

/** What it calls does nothing with the object, but runs on it. */
class Idle {
    int n;

    Idle(int n) {
        nothing();
        this.n = n;
    }

    void nothing() {
    }
}

/** A method of the class above, and one of every object. */
class Upper {
    final int size;

    Upper() {
        size = toString().length() + n();
    }

    int n() {
        return 1;
    }

    @Override
    public String toString() {
        return "upper";
    }
}

class Later {
    int n;
    IntSupplier read;

    Later(int n) {
        read = () -> this.n;
    }

    Later(String s) {
        read = () -> 1;
    }
}

class Whole {
    int n = 1;

    class Part {
        int read() {
            return n;
        }
    }

    Whole() {
        Main.next(new Part());
    }
}

/** Another object of the same class is not this one. */
class Linked {
    final int size;

    Linked(Linked next) {
        size = next == null ? 1 : next.count() + 1;
    }

    int count() {
        return size;
    }
}

public class Main {
    static final List<Object> ALL = new ArrayList<>();

    static int next(Object of) {
        ALL.add(of);
        return ALL.size();
    }

    static int twice(int n) {
        return n * 2;
    }

    public static void main(String[] args) {
        System.out.println(new Quiet(1).m);
        new Two(1);
        new Two("a");
        new Two(true);
        System.out.println(new Below().read() + new Below(1).read());
        System.out.println(new Idle(1).n);
        System.out.println(new Upper().size);
        System.out.println(new Later(1).read.getAsInt() + new Later("a").read.getAsInt());
        new Whole();
        System.out.println(new Linked(null).count());
    }
}
