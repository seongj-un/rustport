package tabbook;

import java.io.BufferedReader;
import java.io.IOException;
import java.io.InputStreamReader;
import java.nio.file.Files;
import java.nio.file.Path;

/** Enters the lines of book files into a {@link TabBook}. */
final class BookReader {
    private final TabBook book;
    private final boolean keepGoing;
    private int problems;

    BookReader(TabBook book, boolean keepGoing) {
        this.book = book;
        this.keepGoing = keepGoing;
    }

    /** How many bad lines were skipped. */
    int problems() {
        return problems;
    }

    /** Reads one file, or stdin for "-". */
    void read(String file) throws BookException, IOException {
        try (BufferedReader in = file.equals("-")
                ? new BufferedReader(new InputStreamReader(System.in))
                : Files.newBufferedReader(Path.of(file))) {
            int number = 0;
            String text;
            while ((text = in.readLine()) != null) {
                number++;
                try {
                    enter(text.strip());
                } catch (BookException | IllegalArgumentException e) {
                    String problem = file + ":" + number + ": " + e.getMessage();
                    if (!keepGoing) {
                        throw new BookException(problem);
                    }
                    problems++;
                    System.err.println("skipped " + problem);
                }
            }
        }
    }

    private void enter(String text) throws BookException {
        if (text.isEmpty() || text.charAt(0) == '#') {
            return;
        }
        String[] words = text.split("\\s+");
        switch (words[0]) {
            case "order" -> {
                need(words, 5, "order PERSON ITEM QUANTITY PRICE");
                int quantity = Integer.parseInt(words[3]);
                double price = Double.parseDouble(words[4]);
                book.order(words[1], new Line(words[2], quantity, price));
            }
            case "join" -> {
                need(words, 3, "join HOST GUEST");
                book.join(words[1], words[2]);
            }
            case "pay" -> {
                need(words, 3, "pay PERSON AMOUNT");
                book.pay(words[1], Double.parseDouble(words[2]));
            }
            default -> throw new BookException("unknown entry: " + words[0]);
        }
    }

    private static void need(String[] words, int count, String form) throws BookException {
        if (words.length != count) {
            throw new BookException("expected " + form + ", got " + words.length + " words");
        }
    }
}
