import java.util.ArrayList;
import java.util.List;
import java.util.Objects;

public class Main {
    static class Point {
        int x;
        int y;

        Point(int x, int y) {
            this.x = x;
            this.y = y;
        }

        int sum() {
            return x + y;
        }
    }

    static class Moved {
        int x;

        void move(int by) {
            x += by;
        }

        void twice(int by) {
            move(by);
            this.move(by);
        }
    }

    static class Open {
        int width;
        final int[] cells = new int[3];
        final List<String> names = new ArrayList<>();

        void name(String name) {
            names.add(name);
            cells[0]++;
        }
    }

    static class Bag {
        final List<String> names = new ArrayList<>();

        void add(String name) {
            names.add(name);
        }
    }

    static class Builder {
        final String text;
        int size;

        Builder(String text) {
            this.text = text;
            size = text.length();
            this.size += 1;
        }
    }

    static class Leaking {
        static final List<Leaking> ALL = new ArrayList<>();
        int number;

        Leaking() {
            ALL.add(this);
            number = ALL.size();
        }
    }

    static class Base {
        int level;
    }

    static class Derived extends Base {
        void raise() {
            level++;
        }
    }

    static class Beside extends Base {
        final int depth = 1;
    }

    static class Token {
        final String text;

        Token(String text) {
            this.text = text;
        }
    }

    static class Key {
        final String text;

        Key(String text) {
            this.text = text;
        }

        @Override
        public boolean equals(Object other) {
            return this == other || other instanceof Key key && key.text.equals(text);
        }

        @Override
        public int hashCode() {
            return text.hashCode();
        }
    }

    static class Item {
        final String name;

        Item(String name) {
            this.name = name;
        }
    }

    static class Same {
        final int value = 1;
    }

    record Holder(Same same, int count) {
    }

    enum Mode {
        ON, OFF
    }

    static int total;
    static int untouched = 4;

    public static void main(String[] args) {
        System.out.println(new Point(1, 2).sum());
        Moved moved = new Moved();
        moved.twice(2);
        Open open = new Open();
        open.width = 3;
        open.name("a");
        new Bag().add("b");
        System.out.println(new Builder("abc").size + new Leaking().number + untouched);
        new Derived().raise();
        System.out.println(new Beside().depth);
        Token token = new Token("t");
        System.out.println(token == new Token("t"));
        System.out.println(new Key("k").equals(new Key("k")));
        List<Item> items = new ArrayList<>();
        System.out.println(items.contains(new Item("i")));
        System.out.println(new Holder(new Same(), 1).equals(new Holder(new Same(), 1)));
        System.out.println(Objects.equals(Mode.ON, Mode.OFF));
        total++;
    }
}
