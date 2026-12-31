import java.util.ArrayList;
import java.util.List;
import java.util.stream.Collectors;
import org.jetbrains.kotlin.ir.IrElement;
import org.jetbrains.kotlin.ir.declarations.IrClass;
import org.jetbrains.kotlin.ir.expressions.IrExpression;
import org.jetbrains.kotlin.ir.expressions.IrFunctionAccessExpression;
import org.jetbrains.kotlin.ir.expressions.IrFunctionExpression;
import org.jetbrains.kotlin.ir.expressions.IrRichFunctionReference;
import org.jetbrains.kotlin.ir.types.IrType;

/** The calls in a piece of code that make files or folders, with every permission bit they can give. */
final class FileWrites extends Walk {
    private static final int SHOWN = 120;
    private static final int FILE = 0666;
    private static final int FOLDER = 0777;

    /**
     * {@code target}: the path as written; {@code options}: what says how the
     * file is opened, as written; null when nothing does.
     */
    record Write(String call, int line, String target, String options, boolean folder, boolean inFunction) {
        int bound() {
            return folder ? FOLDER : FILE;
        }
    }

    private final Project project;
    private final Unit unit;
    private final List<Write> found = new ArrayList<>();
    private int functions;
    /** Of a reference to a function, whose own call has no place in the text. */
    private IrElement reference;

    private FileWrites(Project project, Unit unit) {
        this.project = project;
        this.unit = unit;
    }

    static List<Write> in(Project project, Unit unit, IrElement code) {
        FileWrites scanner = new FileWrites(project, unit);
        scanner.scan(code);
        return scanner.found;
    }

    /** A class in the code has its own list. */
    @Override
    public void visitClass(IrClass tree) {}

    @Override
    public void visitFunctionExpression(IrFunctionExpression tree) {
        functions++;
        children(tree);
        functions--;
    }

    @Override
    public void visitRichFunctionReference(IrRichFunctionReference tree) {
        functions++;
        reference = tree;
        children(tree);
        reference = null;
        functions--;
    }

    @Override
    public void visitFunctionAccess(IrFunctionAccessExpression tree) {
        children(tree);
        Library.Member member = project.isProject(tree.getSymbol().getOwner()) ? null : project.library.member(tree);
        if (member == null || !member.is("file") && !member.is("folder")) {
            return;
        }
        List<IrExpression> args = tree.getArguments();
        String target = args.isEmpty() || args.get(0) == null || reference != null ? null : shown(args.get(0));
        String options = args.stream().filter(a -> a != null && isOption(a.getType())).map(this::shown).collect(Collectors.joining(", "));
        if (member.is("appends")) {
            // The name says how.
            options = member.name();
        } else if (reference != null && tree.getSymbol().getOwner().getParameters().stream().anyMatch(p -> isOption(p.getType()))) {
            // Who calls it gives the options.
            options = shown(reference);
        }
        IrElement at = reference != null ? reference : tree;
        found.add(new Write(member.path(), unit.line(at), target, options.isEmpty() ? null : options, member.is("folder"), functions > 0));
    }

    /** An open option, an array of them, or whether to append: {@code FileWriter(name, true)}. */
    private boolean isOption(IrType type) {
        if (Types.isArray(type)) {
            return Types.element(type) != null && isOption(Types.element(type));
        }
        return "boolean".equals(Types.unboxed(type)) || project.types.isSubtype(type, "java.nio.file.OpenOption");
    }

    private String shown(IrElement tree) {
        String text = unit.text(tree).replaceAll("\\s+", " ");
        return text.length() <= SHOWN ? text : text.substring(0, Character.isHighSurrogate(text.charAt(SHOWN - 1)) ? SHOWN - 1 : SHOWN);
    }
}
