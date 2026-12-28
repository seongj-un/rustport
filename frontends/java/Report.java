import com.sun.source.tree.Tree;
import java.util.ArrayList;
import java.util.Collections;
import java.util.HashMap;
import java.util.HashSet;
import java.util.List;
import java.util.Map;
import java.util.Set;

/** What the frontend could not represent, and what it only reports. */
final class Report {
    /** Entries of one construct in one file that are listed; the rest are counted. */
    private static final int LISTED = 5;

    /** The starts of constructs that src/ir.rs gives a meaning to. */
    static final String FILE_OPERATION = "file operation outside the v1 range";
    static final String LOCAL_TIME = "local time outside the v1 range";
    static final String NOT_IN_RUNTIME = "standard library function outside the v1 runtime";
    static final String REGEX = "regular expression outside the v1 range";
    static final String UNPAIRED_SURROGATE = "unpaired surrogate";

    record Entry(String file, int line, int column, String construct, String excerpt) {}

    private record Kind(String file, String construct) {}

    private final List<Entry> entries = new ArrayList<>();
    private final Set<String> notes = new HashSet<>();
    private final Map<Kind, Integer> counts = new HashMap<>();
    private final Set<Entry> seen = new HashSet<>();

    void unsupported(Source.Unit unit, Tree at, String construct) {
        unsupported(unit, unit.start(at), construct);
    }

    void unsupported(Source.Unit unit, long offset, String construct) {
        int line = unit.line(offset);
        if (isNew(unit.file(), line, construct)) {
            add(new Entry(unit.file(), line, unit.column(offset), construct, unit.excerpt(line)));
        }
    }

    /** For a file that is not read. */
    void unsupported(String file, String construct) {
        if (isNew(file, 0, construct)) {
            add(new Entry(file, 0, 0, construct, file));
        }
    }

    boolean isEmpty() {
        return entries.isEmpty();
    }

    void note(String text) {
        notes.add(text);
    }

    /** One construct counts once a line, wherever it stands on it. */
    private boolean isNew(String file, int line, String construct) {
        return seen.add(new Entry(file, line, 0, construct, ""));
    }

    private void add(Entry entry) {
        if (counts.merge(new Kind(entry.file(), entry.construct()), 1, Integer::sum) <= LISTED) {
            entries.add(entry);
        }
    }

    /** By file and place. */
    List<Entry> entries() {
        return entries.stream().sorted((a, b) -> {
            int byFile = a.file().compareTo(b.file());
            int byLine = byFile != 0 ? byFile : Integer.compare(a.line(), b.line());
            int byColumn = byLine != 0 ? byLine : Integer.compare(a.column(), b.column());
            return byColumn != 0 ? byColumn : a.construct().compareTo(b.construct());
        }).toList();
    }

    /** Sorted, with a note for the entries that are not listed. */
    List<String> notes() {
        List<String> all = new ArrayList<>(notes);
        counts.forEach((kind, count) -> {
            if (count > LISTED) {
                all.add(kind.file() + ": " + (count - LISTED) + " more of \"" + kind.construct() + "\" (the first " + LISTED + " are listed)");
            }
        });
        Collections.sort(all);
        return all;
    }
}
