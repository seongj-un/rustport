package tabbook;

import java.util.List;

/** One row per tab for a spreadsheet, amounts unrounded. */
final class CsvReport implements Report {
    @Override
    public String render(TabBook book, List<Tab> tabs) {
        StringBuilder out = new StringBuilder("tab,orders,charged,owed\n");
        for (Tab tab : tabs) {
            out.append(quoted(tab.title())).append(',')
                    .append(tab.orders()).append(',')
                    .append(tab.charged()).append(',')
                    .append(tab.owed()).append('\n');
        }
        return out.toString();
    }

    private static String quoted(String text) {
        if (text.indexOf(',') < 0 && text.indexOf('"') < 0) {
            return text;
        }
        return '"' + text.replace("\"", "\"\"") + '"';
    }
}
