package tabbook;

import java.util.Comparator;

/** The order of the tabs in a report. */
enum SortKey {
    NAME, OWED, OPENED;

    static SortKey of(String text) throws UsageException {
        for (SortKey key : values()) {
            if (key.name().equalsIgnoreCase(text)) {
                return key;
            }
        }
        throw new UsageException("cannot sort by " + text);
    }

    /** Tabs that compare equal stay in the order they were opened in. */
    Comparator<Tab> comparator() {
        return switch (this) {
            case NAME -> Comparator.comparing(Tab::title);
            case OWED -> Comparator.comparingDouble(Tab::owed).reversed();
            case OPENED -> (a, b) -> 0;
        };
    }
}
