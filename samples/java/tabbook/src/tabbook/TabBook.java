package tabbook;

import java.util.ArrayList;
import java.util.Collections;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import java.util.TreeMap;

/** Every tab, by the people on it and in the order they were opened. */
final class TabBook {
    private final Map<String, Tab> byPerson = new HashMap<>();
    private final List<Tab> opened = new ArrayList<>();
    private final Map<String, Integer> sold = new TreeMap<>();

    void order(String person, Line line) {
        Tab tab = byPerson.get(person);
        if (tab == null) {
            tab = new Tab(person);
            byPerson.put(person, tab);
            opened.add(tab);
        }
        tab.order(line);
        sold.merge(line.item(), line.quantity(), Integer::sum);
    }

    /** From here on {@code guest} orders and pays on the tab of {@code host}. */
    void join(String host, String guest) throws BookException {
        Tab tab = find(host);
        if (byPerson.putIfAbsent(guest, tab) != null) {
            throw new BookException(guest + " already has a tab");
        }
        tab.share(guest);
    }

    void pay(String person, double amount) throws BookException {
        find(person).pay(amount);
    }

    private Tab find(String person) throws BookException {
        Tab tab = byPerson.get(person);
        if (tab == null) {
            throw new BookException("no tab for " + person);
        }
        return tab;
    }

    List<Tab> tabs(SortKey by) {
        List<Tab> sorted = new ArrayList<>(opened);
        sorted.sort(by.comparator());
        return sorted;
    }

    Map<String, Tab> people() {
        return Collections.unmodifiableMap(byPerson);
    }

    Map<String, Integer> sold() {
        return Collections.unmodifiableMap(sold);
    }

    double owed() {
        double total = 0;
        for (Tab tab : opened) {
            total += tab.owed();
        }
        return total;
    }
}
