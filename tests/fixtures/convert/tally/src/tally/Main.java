package tally;

import java.io.BufferedReader;
import java.io.IOException;
import java.io.InputStreamReader;

/** Adds up lines of NAME=NUMBER from stdin. */
public final class Main {
    private static int lines;

    public static void main(String[] args) throws IOException {
        Tally tally = new Tally();
        BufferedReader in = new BufferedReader(new InputStreamReader(System.in));
        try {
            String line;
            while ((line = in.readLine()) != null) {
                lines++;
                tally.add(line.trim());
            }
        } catch (BadLine | NumberFormatException e) {
            System.err.println("line " + lines + ": " + e.getMessage());
            System.exit(2);
        } finally {
            in.close();
        }
        System.out.println(tally.counts() + " " + tally.total());
    }
}
