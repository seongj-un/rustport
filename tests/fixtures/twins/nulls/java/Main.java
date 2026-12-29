import java.util.AbstractMap;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.List;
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

    static List<String> settings(List<String> names) {
        List<String> all = new ArrayList<>();
        for (String each : names) {
            all.add(System.getenv(each));
        }
        return all;
    }

    static Map<String, String> home() {
        Map<String, String> all = new HashMap<>();
        all.put("home", System.getenv("NOPE"));
        return all;
    }

    static List<Map.Entry<String, String>> pairs() {
        List<Map.Entry<String, String>> all = new ArrayList<>();
        all.add(new AbstractMap.SimpleEntry<>("a", System.getenv("NOPE")));
        return all;
    }

    static Box<String> boxed() {
        return new Box<>(System.getenv("NOPE"));
    }

    static String unboxed() {
        return boxed().held;
    }

    static List<String> certain(List<String> names) {
        List<String> all = new ArrayList<>();
        for (String each : names) {
            String value = System.getenv(each);
            all.add(value == null ? "none" : value);
        }
        return all;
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
        System.out.println(settings(List.of("NOPE")).size() + home().size() + pairs().size());
        System.out.println(unboxed());
        System.out.println(certain(List.of("NOPE")).size());
    }
}
