import java.io.File;
import java.io.FileWriter;
import java.io.IOException;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.StandardOpenOption;

public class Main {
    static void text(Path path) throws IOException {
        Files.writeString(path, "x");
    }

    static void added(Path path) throws IOException {
        Files.writeString(path, "x", StandardOpenOption.APPEND);
    }

    static void writer(File file, boolean more) throws IOException {
        try (FileWriter out = new FileWriter(file, more)) {
            out.write("x");
        }
    }

    static void folder(File file) {
        System.out.println(file.mkdirs());
    }

    static void folders(Path path) throws IOException {
        Files.createDirectories(path);
    }

    static String read(Path path) throws IOException {
        return Files.readString(path);
    }

    public static void main(String[] args) throws IOException {
        text(Path.of("a"));
        added(Path.of("a"));
        writer(new File("b"), true);
        folder(new File("c"));
        folders(Path.of("d"));
        System.out.println(read(Path.of("a")));
    }
}
