import java.util.List;

public class Main {
    sealed interface Shape permits Circle, Box, Dot {
    }

    record Point(int x, int y) {
    }

    record Circle(Point at, double radius) implements Shape {
    }

    record Box(Point from, Point to) implements Shape {
    }

    enum Dot implements Shape {
        SMALL, LARGE
    }

    record Named(String name) {
        public String name() {
            return null;
        }
    }

    static double area(Shape shape) {
        return switch (shape) {
            case Circle(Point(var x, int y), double radius) when radius > 0 -> 3 * radius * radius + x + y;
            case Circle circle -> 0;
            case Box(Point from, Point to) -> Math.abs(from.x() - to.x()) * (double) Math.abs(from.y() - to.y());
            case Dot.SMALL -> 1;
            case Dot.LARGE -> 2;
        };
    }

    static String text(Object any) {
        return switch (any) {
            case null -> "none";
            case String text when text.isEmpty() -> "empty";
            case String text -> text;
            case Integer number -> "n" + number;
            default -> "other";
        };
    }

    static String strict(Object any) {
        return switch (any) {
            case String text -> text;
            default -> "other";
        };
    }

    static int ends(List<Integer> all) {
        return all.getFirst() + all.reversed().getLast();
    }

    static String named(Object any) {
        return any instanceof Named(String name) ? name : "";
    }

    public static void main(String[] args) {
        System.out.println(area(new Circle(new Point(1, 2), 3)) + text(null) + strict(args.length > 0 ? args : null));
        System.out.println(ends(List.of(1, 2)) + named(new Named("x")));
    }
}
