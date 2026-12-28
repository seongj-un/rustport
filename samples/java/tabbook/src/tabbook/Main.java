package tabbook;

import java.io.IOException;
import java.nio.file.Files;
import java.nio.file.NoSuchFileException;
import java.nio.file.Path;
import java.util.List;
import java.util.stream.Collectors;

/** Reads a cafe's tab book and prints who owes what. */
public final class Main {
    public static void main(String[] args) {
        System.exit(run(args));
    }

    private static int run(String[] args) {
        try {
            Options options = Options.parse(args);
            TabBook book = new TabBook();
            BookReader reader = new BookReader(book, options.keepGoing());
            for (String file : options.files()) {
                reader.read(file);
            }
            print(book, options);
            return reader.problems() > 0 ? 1 : 0;
        } catch (UsageException e) {
            System.err.println("tabbook: " + e.getMessage());
            System.err.println(Options.USAGE);
            return 2;
        } catch (NoSuchFileException e) {
            System.err.println("tabbook: no such file or folder: " + e.getMessage());
            return 1;
        } catch (BookException | IOException e) {
            System.err.println("tabbook: " + e.getMessage());
            return 1;
        }
    }

    private static void print(TabBook book, Options options) throws IOException {
        List<Tab> tabs = book.tabs(options.by());
        String text = options.report().render(book, tabs);
        if (options.out() == null) {
            System.out.print(text);
        } else {
            Files.writeString(Path.of(options.out()), text);
            System.out.println("wrote " + options.out() + ": " + tabs.size() + " tabs");
        }
        String late = tabs.stream()
                .filter(tab -> tab.owed() > options.limit())
                .map(Tab::title)
                .collect(Collectors.joining(", "));
        if (!late.isEmpty()) {
            System.out.println("over " + options.limit() + ": " + late);
        }
        System.out.print("owed in all: ");
        System.out.println(book.owed());
    }
}
