import java.io.File;
import java.io.IOException;
import java.lang.reflect.Method;
import java.net.URI;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.List;
import java.util.Random;
import java.util.concurrent.atomic.AtomicInteger;

public class Main {
    @interface Mark {
    }

    @Mark
    static volatile int flag;

    static synchronized void locked() {
    }

    static native int foreign();

    static void block(Object lock) {
        synchronized (lock) {
            flag = 1;
        }
    }

    static void threads() {
        new Thread(() -> flag = 2).start();
        Runtime.getRuntime().addShutdownHook(null);
    }

    static Object reflected(Object any) throws Exception {
        Method method = any.getClass().getMethod("run");
        return String.class;
    }

    static List raw(Object any) {
        List<String> all = (List<String>) any;
        return all;
    }

    static long clock() {
        return System.currentTimeMillis();
    }

    static void files(Path path) throws IOException {
        Files.delete(path);
        new File("x").renameTo(new File("y"));
    }

    static double chance() {
        return new Random().nextDouble() + new Random(7).nextInt(3);
    }

    static AtomicInteger counter = new AtomicInteger();
    static URI address;

    static boolean same(String a, String b, Integer c, Integer d, int e) {
        return a == b || c != d || c == e || a == null || "x" == "x";
    }

    static String formatted(String pattern, int number) {
        return String.format(pattern, number) + String.format("%d", "s") + String.format("%05d|%-3s|%.2f", 1, "x", 1.5)
                + String.format("%tY", 1L);
    }

    static String[] split(String text, String by) {
        return text.isEmpty() ? text.split(by) : text.contains("[") ? text.split("[") : text.split("\\s+");
    }

    static String half() {
        return "\ud800";
    }

    static class Many extends ArrayList<String> {
    }

    static class Copied implements Cloneable {
        @Override
        protected Object clone() throws CloneNotSupportedException {
            return super.clone();
        }
    }

    static void traced(Exception problem, int number) {
        assert number > 0;
        problem.printStackTrace();
    }

    static class Six {
        synchronized void a() { }
        synchronized void b() { }
        synchronized void c() { }
        synchronized void d() { }
        synchronized void e() { }
        synchronized void f() { }
    }

    public static void main(String[] args) {
        System.exit(args.length);
    }
}
