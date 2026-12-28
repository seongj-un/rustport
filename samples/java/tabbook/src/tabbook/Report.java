package tabbook;

import java.util.List;

/** One way to write the book down. */
interface Report {
    String render(TabBook book, List<Tab> tabs);
}
