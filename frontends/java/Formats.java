import com.sun.source.tree.BinaryTree;
import com.sun.source.tree.ExpressionTree;
import com.sun.source.tree.LiteralTree;
import com.sun.source.tree.ParenthesizedTree;
import com.sun.source.tree.Tree;
import com.sun.source.tree.TypeCastTree;
import java.util.List;
import java.util.Set;
import java.util.regex.Matcher;
import java.util.regex.Pattern;
import java.util.regex.PatternSyntaxException;
import javax.lang.model.element.VariableElement;
import javax.lang.model.type.TypeKind;
import javax.lang.model.type.TypeMirror;

/** Constants of the source, and format strings and regular expressions checked before anything runs. */
final class Formats {
    private static final Pattern SPECIFIER = Pattern.compile("%(\\d+\\$)?([-#+ 0,(<]*)(\\d+)?(\\.\\d+)?([tT]?[a-zA-Z%])");
    private static final Set<String> WHOLE = Set.of("byte", "short", "int", "long", "java.lang.Byte", "java.lang.Short",
            "java.lang.Integer", "java.lang.Long", "java.math.BigInteger");
    private static final Set<String> REAL = Set.of("float", "double", "java.lang.Float", "java.lang.Double", "java.math.BigDecimal");
    private static final Set<String> CHARACTER = Set.of("char", "byte", "short", "int", "java.lang.Character", "java.lang.Byte",
            "java.lang.Short", "java.lang.Integer");

    private Formats() {}

    /** The value of a compile-time constant; null for anything else. */
    static Object constant(Project project, Source.Unit unit, ExpressionTree tree) {
        if (tree instanceof LiteralTree literal) {
            return literal.getValue();
        }
        if (tree instanceof ParenthesizedTree inner) {
            return constant(project, unit, inner.getExpression());
        }
        if (tree instanceof TypeCastTree cast && project.typeOf(unit, tree).getKind() == TypeKind.CHAR) {
            Object value = constant(project, unit, cast.getExpression());
            return value instanceof Integer number ? (Object) (char) number.intValue() : value instanceof Character ? value : null;
        }
        if (tree instanceof BinaryTree both && tree.getKind() == Tree.Kind.PLUS) {
            Object left = constant(project, unit, both.getLeftOperand());
            Object right = constant(project, unit, both.getRightOperand());
            boolean text = left instanceof String || right instanceof String;
            return text && left != null && right != null ? left.toString() + right : null;
        }
        if (tree.getKind() == Tree.Kind.IDENTIFIER || tree.getKind() == Tree.Kind.MEMBER_SELECT) {
            return project.element(unit, tree) instanceof VariableElement variable ? variable.getConstantValue() : null;
        }
        return null;
    }

    /** What is wrong with the format for these arguments; null when nothing is. */
    static String problem(String format, List<TypeMirror> args) {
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

    private static boolean takes(char conversion, TypeMirror type) {
        String name = type.toString();
        return switch (conversion) {
            case 'd' -> WHOLE.contains(name);
            case 'x', 'X', 'o' -> WHOLE.contains(name) && !name.equals("java.math.BigInteger");
            case 'e', 'E', 'f', 'g', 'G' -> REAL.contains(name);
            case 'c', 'C' -> CHARACTER.contains(name);
            default -> type.getKind() != TypeKind.ARRAY && type.getKind() != TypeKind.NULL;
        };
    }

    /** Whether Java takes the text as a regular expression. */
    static boolean isRegex(String text) {
        try {
            Pattern.compile(text);
            return true;
        } catch (PatternSyntaxException e) {
            return false;
        }
    }
}
