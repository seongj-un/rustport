package tabbook;

/** The book says something that cannot be. */
final class BookException extends Exception {
    private static final long serialVersionUID = 1L;

    BookException(String message) {
        super(message);
    }
}
