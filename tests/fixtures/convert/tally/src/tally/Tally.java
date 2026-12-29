package tally;

import java.util.HashMap;
import java.util.Map;

/** The sum of each name and of all of them. */
final class Tally {
    private final Map<String, Integer> counts = new HashMap<>();
    private int total;

    void add(String line) throws BadLine {
        int at = line.indexOf('=');
        if (at < 0) {
            throw new BadLine(line);
        }
        int n = Integer.parseInt(line.substring(at + 1));
        total += n;
        counts.merge(line.substring(0, at), n, Integer::sum);
    }

    Map<String, Integer> counts() {
        return counts;
    }

    int total() {
        return total;
    }
}
