import java.util.ArrayList;
import java.util.List;
import java.util.function.IntUnaryOperator;

class Bad extends RuntimeException {
    Bad(String message) {
        super(message);
    }
}

interface Step {
    int run(int x);
}

class Failing implements Step {
    public int run(int x) {
        throw new Bad("no " + x);
    }
}

class Row implements Comparable<Row> {
    final int rank;

    Row(int rank) {
        this.rank = rank;
    }

    public int compareTo(Row other) {
        if (other.rank < 0) {
            throw new Bad("rank");
        }
        return Integer.compare(rank, other.rank);
    }

    public String toString() {
        if (rank == 7) {
            throw new IllegalStateException();
        }
        return "row " + rank;
    }
}

public class Main {
    static int unnoticed(int[] all, int i) {
        return all[i];
    }

    static int noticed(int[] all, int i) {
        return all[i];
    }

    static int catching(int[] all, int i) {
        try {
            return noticed(all, i);
        } catch (IndexOutOfBoundsException e) {
            return -1;
        }
    }

    static int under(int a, int b) {
        return a / b;
    }

    static void cleaning() {
        try {
            under(1, 2);
        } finally {
            System.out.println("done");
        }
    }

    static int divided(int a) {
        return a / 2 + a % 3;
    }

    static int parsed(String text) {
        try {
            return Integer.parseInt(text);
        } catch (NumberFormatException e) {
            throw new Bad("bad " + text);
        }
    }

    static int applied(IntUnaryOperator f, int x) {
        return f.applyAsInt(x);
    }

    static int stepped(Step step, int x) {
        return step.run(x);
    }

    static void rethrown(String text) {
        try {
            parsed(text);
        } catch (Bad e) {
            throw e;
        }
    }

    static void swallowed() {
        try {
            throw new IllegalStateException();
        } catch (RuntimeException e) {
            System.out.println(e.getMessage());
        }
    }

    static void ordered(List<Row> rows) {
        java.util.Collections.sort(rows);
    }

    static void shown(Row row) {
        System.out.println("row: " + row);
    }

    static String asText(Object any) {
        return (String) any;
    }

    static void removing(List<Integer> all) {
        for (Integer each : all) {
            if (each == 3) {
                all.remove(each);
            }
        }
    }

    static String at(List<String> all, int i) {
        return all.get(i);
    }

    static int down(int n) {
        if (n == 0) {
            throw new Bad("zero");
        }
        return down(n - 1);
    }

    public static void main(String[] args) {
        int[] all = {1};
        System.out.println(unnoticed(all, 0) + catching(all, 0) + divided(3));
        cleaning();
        System.out.println(stepped(new Failing(), 1) + applied(x -> parsed("1") + x, 1));
        rethrown("1");
        swallowed();
        ordered(new ArrayList<>());
        shown(new Row(1));
        System.out.println(asText("x") + at(List.of("a"), 0) + down(3));
        removing(new ArrayList<>(List.of(3)));
    }
}
