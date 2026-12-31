package tally;

/** A line without a number. */
final class BadLine extends Exception {
    private static final long serialVersionUID = 1L;

    BadLine(String line) {
        super("no number: " + line);
    }
}
