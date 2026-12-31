import java.util.BitSet;

/**
 * Places where the source as it is written has other words than Java reads.
 * Java puts the character of a Unicode escape in its place before it splits
 * the source into words (JLS 3.3), and leaves some invisible characters out of
 * names. The skeleton rules read the source as it is written.
 *
 * An escape that stands for a letter of a text, or of a comment, is read alike:
 * also a quote, a backslash or a line break where it is no more than that.
 */
final class Escapes {
    private static final String OUTSIDE = "Unicode escape outside of a literal and a comment";
    private static final String MARK = "Unicode escape of a quote, a backslash or a line break";
    private static final String COMMENT_END = "Unicode escape in the end of a comment";
    private static final String OCTAL = "Unicode escape that goes on with an octal escape";
    private static final String INVISIBLE = "character that Java leaves out of a name";

    private final Source.Unit unit;
    private final Report report;
    /** The source as Java reads it, and where each character is written. */
    private final StringBuilder read;
    private final int[] places;
    /** Those written as an escape. */
    private final BitSet escaped = new BitSet();
    /** Of these, a quote, a backslash or a line break that is a letter like any other where it stands. */
    private final BitSet letters = new BitSet();

    private Escapes(Source.Unit unit, Report report) {
        this.unit = unit;
        this.report = report;
        this.read = new StringBuilder(unit.text().length());
        this.places = new int[unit.text().length()];
    }

    static void check(Source.Unit unit, Report report) {
        String text = unit.text();
        if (text.contains("\\u") || text.codePoints().anyMatch(Character::isIdentifierIgnorable)) {
            Escapes all = new Escapes(unit, report);
            all.decode();
            all.scan();
        }
    }

    /** The source compiles, so that every escape is whole. */
    private void decode() {
        String text = unit.text();
        // An escape starts with a backslash after an even number of others.
        boolean odd = false;
        for (int at = 0; at < text.length(); at++) {
            char c = text.charAt(at);
            places[read.length()] = at;
            if (c == '\\' && !odd && at + 1 < text.length() && text.charAt(at + 1) == 'u') {
                int digits = at + 1;
                while (text.charAt(digits) == 'u') {
                    digits++;
                }
                c = (char) Integer.parseInt(text, digits, digits + 4, 16);
                escaped.set(read.length());
                at = digits + 3;
            } else {
                odd = c == '\\' && !odd;
            }
            read.append(c);
        }
    }

    private void scan() {
        int at = 0;
        while (at < read.length()) {
            char c = read.charAt(at);
            int start = at;
            if (starts("//", at)) {
                written(at, at + 2, OUTSIDE);
                while (at < read.length() && read.charAt(at) != '\n' && read.charAt(at) != '\r') {
                    at++;
                }
                letters.set(start, at);
            } else if (starts("/*", at)) {
                written(at, at + 2, OUTSIDE);
                at = read.indexOf("*/", at + 2) + 2;
                written(at - 2, at, COMMENT_END);
                letters.set(start, at);
            } else if (starts("\"\"\"", at)) {
                at = literal("\"\"\"", at + 3);
            } else if (c == '"' || c == '\'') {
                at = literal(String.valueOf(c), at + 1);
            } else {
                int point = read.codePointAt(at);
                int end = at + Character.charCount(point);
                written(at, end, OUTSIDE);
                // The last character of a file may be the end mark of DOS.
                if (Character.isIdentifierIgnorable(point) && end < read.length()) {
                    report.unsupported(unit, places[at], INVISIBLE + String.format(" (U+%04X)", point));
                }
                at = end;
            }
        }
        for (int mark = escaped.nextSetBit(0); mark >= 0; mark = escaped.nextSetBit(mark + 1)) {
            if (isMark(mark) && !letters.get(mark)) {
                report.unsupported(unit, places[mark], MARK);
            }
        }
    }

    private boolean isMark(int at) {
        return "\"'\\\n\r".indexOf(read.charAt(at)) >= 0;
    }

    /** The end of a literal whose text starts at {@code at}. */
    private int literal(String quote, int at) {
        while (!starts(quote, at)) {
            // The other quote: a " in a '"', and a ' in a text.
            letters.set(at, quote.equals("'") ? read.charAt(at) == '"' : read.charAt(at) == '\'');
            if (read.charAt(at++) == '\\') {
                int first = at++;
                int most = read.charAt(first) <= '3' ? 3 : 2;
                if (isOctal(first)) {
                    while (at < first + most && isOctal(at)) {
                        at++;
                    }
                    written(first, at, OCTAL);
                }
            }
        }
        return at + quote.length();
    }

    private boolean isOctal(int at) {
        return read.charAt(at) >= '0' && read.charAt(at) <= '7';
    }

    private boolean starts(String mark, int at) {
        for (int i = 0; i < mark.length(); i++) {
            if (at + i >= read.length() || read.charAt(at + i) != mark.charAt(i)) {
                return false;
            }
        }
        return true;
    }

    /** Tells of the escapes from {@code from} to {@code to}, which Java reads as something else. */
    private void written(int from, int to, String construct) {
        for (int at = escaped.nextSetBit(from); at >= 0 && at < to; at = escaped.nextSetBit(at + 1)) {
            if (!isMark(at)) {
                report.unsupported(unit, places[at], construct);
            }
        }
    }
}
