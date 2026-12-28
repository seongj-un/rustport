import java.io.BufferedWriter;
import java.io.File;
import java.io.FileOutputStream;
import java.io.FileWriter;
import java.io.IOException;
import java.io.PrintWriter;
import java.io.UncheckedIOException;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.StandardOpenOption;
import java.util.List;

public class Main {
    static final PrintWriter LOG;

    static {
        try {
            LOG = new PrintWriter("log.txt");
        } catch (IOException e) {
            throw new UncheckedIOException(e);
        }
    }

    static void save(Path out, String text) throws IOException {
        Files.writeString(out, text, StandardOpenOption.CREATE, StandardOpenOption.APPEND);
        Files.createDirectories(out.resolve("a")
                .resolve("b"));
        try (BufferedWriter writer = Files.newBufferedWriter(out, StandardCharsets.UTF_8)) {
            writer.write(text);
        }
        new File("made").mkdirs();
        new FileOutputStream(new File("bytes"), true).close();
    }

    static void each(List<String> names) {
        names.forEach(name -> {
            try (FileWriter writer = new FileWriter(name + ".txt")) {
                writer.write(name);
            } catch (IOException e) {
                throw new UncheckedIOException(e);
            }
        });
    }

    static String unread(Path in) throws IOException {
        new PrintWriter(System.out, true).println(Files.exists(in));
        return Files.readString(in);
    }

    public static void main(String[] args) throws IOException {
        save(Path.of(args[0]), "x");
        each(List.of("a", "b"));
        System.out.println(unread(Path.of(args[0])));
    }
}
