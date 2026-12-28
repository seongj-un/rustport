import java.util.HashMap;
import java.util.Map;

interface Rule {
    String note();
}

class Fixed implements Rule {
    final String note;

    Fixed(String note) {
        this.note = note;
    }

    public String note() {
        return note;
    }
}

class Box<T> {
    final T held;

    Box(T held) {
        this.held = held;
    }

    T get() {
        return held;
    }
}

class NoText extends Box<String> {
    NoText() {
        super(null);
    }
}

class Early {
    final String before = text();
    final String name = "x".trim();

    private String text() {
        return name;
    }
}

public class Main {
    static String found(Map<String, String> all, String key) {
        return all.get(key);
    }

    static int length(String text) {
        return text == null ? 0 : text.length();
    }

    static int plain(String text) {
        return text.length();
    }

    static Integer count(boolean any) {
        return any ? 1 : null;
    }

    public static void main(String[] args) {
        Map<String, String> all = new HashMap<>();
        System.out.println(length(found(all, "a")) + plain("a"));
        System.out.println(count(true));
        Rule rule = new Fixed(null);
        System.out.println(rule.note());
        System.out.println(new NoText().get());
        System.out.println(new Box<>("x").get());
        System.out.println(new Early().before);
    }
}
