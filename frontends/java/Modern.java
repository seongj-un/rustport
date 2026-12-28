import com.sun.source.tree.CaseTree;
import com.sun.source.tree.ExpressionTree;
import com.sun.source.tree.ImportTree;
import com.sun.source.tree.Tree;
import java.lang.reflect.InvocationTargetException;
import java.util.List;

/**
 * Parts of the tree API that JDK 17 does not have (record patterns and
 * patterns in switch, JDK 21; module imports, JDK 25), so that the frontend
 * compiles there. Without them a program cannot use what they describe.
 */
final class Modern {
    private Modern() {}

    /** The patterns a case names. */
    static List<Tree> patterns(CaseTree tree) {
        return trees(tree, "CaseTree", "getLabels").stream()
                .filter(label -> label.getKind().name().equals("PATTERN_CASE_LABEL"))
                .map(label -> (Tree) call(label, "PatternCaseLabelTree", "getPattern")).toList();
    }

    /** {@code default} and {@code case null, default}. */
    static boolean isDefault(CaseTree tree) {
        List<Tree> labels = trees(tree, "CaseTree", "getLabels");
        return labels.stream().anyMatch(label -> label.getKind().name().equals("DEFAULT_CASE_LABEL"))
                || labels.isEmpty() && tree.getExpressions().isEmpty();
    }

    /** The condition after {@code when}; null without one. */
    static ExpressionTree guard(CaseTree tree) {
        return (ExpressionTree) call(tree, "CaseTree", "getGuard");
    }

    static boolean isRecordPattern(Tree pattern) {
        return pattern.getKind().name().equals("DECONSTRUCTION_PATTERN");
    }

    /** The patterns of a record pattern's components. */
    static List<Tree> components(Tree pattern) {
        return trees(pattern, "DeconstructionPatternTree", "getNestedPatterns");
    }

    /** The record type a record pattern names. */
    static Tree recordType(Tree pattern) {
        return (Tree) call(pattern, "DeconstructionPatternTree", "getDeconstructor");
    }

    /** {@code import module java.base;} */
    static boolean isModule(ImportTree tree) {
        return Boolean.TRUE.equals(call(tree, "ImportTree", "isModule"));
    }

    @SuppressWarnings("unchecked")
    private static List<Tree> trees(Tree tree, String type, String method) {
        Object found = call(tree, type, method);
        return found == null ? List.of() : (List<Tree>) found;
    }

    private static Object call(Tree tree, String type, String method) {
        try {
            return Class.forName("com.sun.source.tree." + type).getMethod(method).invoke(tree);
        } catch (ClassNotFoundException | NoSuchMethodException e) {
            return null;
        } catch (IllegalAccessException | InvocationTargetException e) {
            throw new IllegalStateException(type + "." + method, e);
        }
    }
}
