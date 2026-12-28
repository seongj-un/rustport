package tabbook;

import java.util.List;
import java.util.Map;

/** Tables for people to read. */
final class TextReport implements Report {
    @Override
    public String render(TabBook book, List<Tab> tabs) {
        StringBuilder out = new StringBuilder();
        out.append(String.format("%-16s %6s %10s %10s %6s%n",
                "tab", "orders", "charged", "owed", "stamps"));
        for (Tab tab : tabs) {
            out.append(String.format("%-16s %6d %10.2f %10.2f %6d%n",
                    tab.title(), tab.orders(), tab.charged(), tab.owed(), tab.stamps()));
        }
        out.append("people:\n");
        for (Map.Entry<String, Tab> entry : book.people().entrySet()) {
            out.append("  ").append(entry.getKey())
                    .append(" -> ").append(entry.getValue().title()).append('\n');
        }
        out.append("sold: ").append(book.sold()).append('\n');
        return out.toString();
    }
}
