package tabbook;

import java.util.ArrayList;
import java.util.List;

/** The command line. {@code out} is null when the report goes to stdout. */
record Options(List<String> files, Report report, SortKey by, double limit, String out,
        boolean keepGoing) {
    static final String USAGE =
            "usage: tabbook [--csv] [--by name|owed|opened] [--limit AMOUNT] [-o FILE] [-k] [FILE ...]";

    static Options parse(String[] args) throws UsageException {
        List<String> files = new ArrayList<>();
        Report report = new TextReport();
        SortKey by = SortKey.OPENED;
        double limit = 20;
        String out = null;
        boolean keepGoing = false;
        int i = 0;
        while (i < args.length) {
            String arg = args[i++];
            switch (arg) {
                case "--csv" -> report = new CsvReport();
                case "-k" -> keepGoing = true;
                case "--by" -> by = SortKey.of(value(args, i++, arg));
                case "--limit" -> limit = amount(value(args, i++, arg));
                case "-o" -> out = value(args, i++, arg);
                default -> {
                    if (arg.startsWith("-") && arg.length() > 1) {
                        throw new UsageException("unknown option: " + arg);
                    }
                    files.add(arg);
                }
            }
        }
        if (files.isEmpty()) {
            files.add("-");
        }
        return new Options(files, report, by, limit, out, keepGoing);
    }

    private static String value(String[] args, int at, String option) throws UsageException {
        if (at >= args.length) {
            throw new UsageException(option + " needs a value");
        }
        return args[at];
    }

    private static double amount(String text) throws UsageException {
        try {
            return Double.parseDouble(text);
        } catch (NumberFormatException e) {
            throw new UsageException("not an amount: " + text);
        }
    }
}
