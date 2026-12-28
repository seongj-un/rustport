import java.io.BufferedReader;
import java.io.IOException;
import java.nio.file.Files;
import java.nio.file.NoSuchFileException;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.Collections;
import java.util.List;
import java.util.Optional;

public class Main {
    static class Bad extends RuntimeException {
        Bad(String message) {
            super(message);
        }
    }

    static class Worse extends Bad {
        Worse() {
            super("worse");
        }
    }

    static class Checked extends Exception {
        Checked(String message, Throwable cause) {
            super(message, cause);
        }
    }

    interface Step {
        int run(int x) throws Checked;
    }

    static class Failing implements Step {
        @Override
        public int run(int x) throws Checked {
            throw new Checked("no " + x, null);
        }
    }

    static class Row implements Comparable<Row> {
        final int rank;

        Row(int rank) {
            this.rank = rank;
        }

        @Override
        public int compareTo(Row other) {
            if (other.rank < 0) {
                throw new Bad("rank");
            }
            return Integer.compare(rank, other.rank);
        }

        @Override
        public String toString() {
            if (rank == 7) {
                throw new Worse();
            }
            return "row " + rank;
        }
    }

    static class Table {
        static final int[] DATA = {Integer.parseInt("12"), 5};

        static int first() {
            return DATA[0];
        }
    }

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

    static int underFinally(int a, int b) {
        return a / b;
    }

    static int between(int a, int b) {
        return underFinally(a, b);
    }

    static void cleaning() {
        try {
            between(1, 2);
        } finally {
            System.out.println("done");
        }
    }

    static int divided(int a) {
        return a / 2 + a % 3;
    }

    static double real(double a) {
        return a / 0;
    }

    static int parsed(String text) {
        try {
            return Integer.parseInt(text);
        } catch (NumberFormatException e) {
            throw new Bad("bad " + text);
        }
    }

    static int summed(List<String> all) {
        return all.stream().mapToInt(s -> parsed(s)).sum();
    }

    static int referred(List<String> all) {
        return all.stream().mapToInt(Main::parsed).sum();
    }

    static int stepped(Step step, int x) throws Checked {
        return step.run(x);
    }

    static void rethrown(String text) throws Exception {
        try {
            parsed(text);
        } catch (Bad e) {
            throw e;
        }
    }

    static String read(Path path) throws IOException {
        try (BufferedReader reader = Files.newBufferedReader(path)) {
            return reader.readLine();
        }
    }

    static void missing(Path path) {
        try {
            read(path);
        } catch (NoSuchFileException e) {
            System.out.println("missing");
        } catch (IOException e) {
            System.out.println("unread");
        }
    }

    static void swallowed() {
        try {
            throw new Worse();
        } catch (Bad e) {
            System.out.println(e.getMessage());
        }
    }

    static void ordered(List<Row> rows) {
        Collections.sort(rows);
    }

    static void shown(Row row) {
        System.out.println("row: " + row);
    }

    static String asText(Object any) {
        return (String) any;
    }

    static String checkedText(Object any) {
        return any instanceof String ? (String) any : "";
    }

    static void fixed() {
        List.of(1).add(2);
    }

    static void removing(List<Integer> all) {
        for (Integer each : all) {
            if (each == 3) {
                all.remove(each);
            }
        }
    }

    static String needed(Optional<String> name) {
        return name.orElseThrow(() -> new Bad("none"));
    }

    static int down(int n) {
        if (n == 0) {
            throw new Bad("zero");
        }
        return down(n - 1);
    }

    static int loaded() {
        return Table.first();
    }

    public static void main(String[] args) throws Exception {
        int[] all = {1};
        System.out.println(unnoticed(all, 0) + catching(all, 0) + divided(3) + real(1) + summed(List.of("1")) + referred(List.of("2")));
        cleaning();
        System.out.println(stepped(new Failing(), 1) + stepped(x -> x + 1, 1));
        rethrown("1");
        missing(Path.of("x"));
        swallowed();
        ordered(new ArrayList<>());
        shown(new Row(1));
        System.out.println(asText("x") + checkedText("y") + needed(Optional.empty()) + down(3) + loaded());
        fixed();
        removing(new ArrayList<>(List.of(3)));
    }
}
