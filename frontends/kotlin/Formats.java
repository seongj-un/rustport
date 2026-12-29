import java.util.List;
import java.util.Set;
import java.util.regex.Matcher;
import java.util.regex.Pattern;
import java.util.regex.PatternSyntaxException;
import org.jetbrains.kotlin.ir.expressions.IrExpression;

/** Format strings and regular expressions of the source, checked before anything runs. */
final class Formats {
    private static final Pattern SPECIFIER = Pattern.compile("%(\\d+\\$)?([-#+ 0,(<]*)(\\d+)?(\\.\\d+)?([tT]?[a-zA-Z%])");
    private static final Set<String> WHOLE = Set.of("byte", "short", "int", "long", "java.lang.Byte", "java.lang.Short",
            "java.lang.Integer", "java.lang.Long", "java.math.BigInteger");
    private static final Set<String> REAL = Set.of("float", "double", "java.lang.Float", "java.lang.Double", "java.math.BigDecimal");
    private static final Set<String> CHARACTER = Set.of("char", "byte", "short", "int", "java.lang.Character", "java.lang.Byte",
            "java.lang.Short", "java.lang.Integer");

    private Formats() {}

    /** What is wrong with the format for arguments of these types, a null by {@code null}; null when nothing is. */
    static String problem(String format, List<String> args) {
        int next = 0;
        int last = -1;
        for (int at = format.indexOf('%'); at >= 0; at = format.indexOf('%', at)) {
            Matcher found = SPECIFIER.matcher(format).region(at, format.length());
            if (!found.lookingAt()) {
                return "a % that starts no format";
            }
            at = found.end();
            String text = found.group();
            String flags = found.group(2);
            char conversion = found.group(5).charAt(0);
            if (!allows(conversion, flags, found.group(3) != null, found.group(4) != null)) {
                return text;
            }
            if (conversion == '%' || conversion == 'n') {
                continue;
            }
            int index = flags.contains("<") ? last : found.group(1) == null ? next++ : place(found.group(1));
            if (index < 0 || index >= args.size()) {
                return text + " without an argument";
            }
            last = index;
            if (!takes(conversion, args.get(index))) {
                return text + " for " + args.get(index);
            }
        }
        return null;
    }

    private static int place(String index) {
        return index.length() > 6 ? -1 : Integer.parseInt(index.substring(0, index.length() - 1)) - 1;
    }

    /** Whether the parts go together, by the rules of java.util.Formatter. */
    private static boolean allows(char conversion, String flags, boolean width, boolean precision) {
        String own = switch (conversion) {
            case 's', 'S', 'b', 'B', 'c', 'C', '%' -> "-<";
            case 'd' -> "-+ 0,(<";
            case 'x', 'X', 'o' -> "-#0<";
            case 'e', 'E' -> "-#+ 0(<";
            case 'f' -> "-#+ 0,(<";
            case 'g', 'G' -> "-+ 0,(<";
            default -> "";
        };
        boolean known = "sSbBcC%dxXoeEfgGn".indexOf(conversion) >= 0;
        boolean each = flags.chars().allMatch(f -> own.indexOf(f) >= 0) && flags.chars().distinct().count() == flags.length();
        boolean padded = flags.contains("-") || flags.contains("0");
        boolean both = flags.contains("-") && flags.contains("0") || flags.contains("+") && flags.contains(" ");
        boolean exact = !precision || "sSbBeEfgG".indexOf(conversion) >= 0;
        return known && each && (width || !padded) && !both && exact && !(conversion == 'n' && width);
    }

    private static boolean takes(char conversion, String type) {
        return switch (conversion) {
            case 'd' -> WHOLE.contains(type);
            case 'x', 'X', 'o' -> WHOLE.contains(type) && !type.equals("java.math.BigInteger");
            case 'e', 'E', 'f', 'g', 'G' -> REAL.contains(type);
            case 'c', 'C' -> CHARACTER.contains(type);
            default -> !type.endsWith("[]") && !type.equals("null");
        };
    }

    /** Whether the expression is a text that can be taken as a regular expression. */
    static boolean isRegex(Project project, IrExpression tree) {
        return tree != null && Code.text(project, tree) != null && isRegex(Code.text(project, tree));
    }

    static boolean isRegex(String text) {
        try {
            Pattern.compile(text);
            return true;
        } catch (PatternSyntaxException e) {
            return false;
        }
    }
}
