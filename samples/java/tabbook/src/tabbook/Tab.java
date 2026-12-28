package tabbook;

import java.util.ArrayList;
import java.util.List;

/** One running tab. Several people may order on it. */
final class Tab {
    private static final int STAMP_EVERY = 5;

    private final List<String> people = new ArrayList<>();
    private final List<Line> lines = new ArrayList<>();
    private double paid;

    Tab(String first) {
        people.add(first);
    }

    void share(String name) {
        people.add(name);
    }

    void order(Line line) {
        lines.add(line);
    }

    void pay(double amount) throws BookException {
        if (!(amount > 0)) {
            throw new BookException("bad payment: " + amount);
        }
        if (amount > owed()) {
            throw new BookException(
                    String.format("%s owes %.2f, not %.2f", title(), owed(), amount));
        }
        paid += amount;
    }

    String title() {
        return String.join("+", people);
    }

    int orders() {
        return lines.size();
    }

    double charged() {
        return lines.stream().mapToDouble(Line::cost).sum();
    }

    double owed() {
        return charged() - paid;
    }

    /** Loyalty stamps: one for every full 5 charged. */
    int stamps() {
        return (int) charged() / STAMP_EVERY;
    }
}
