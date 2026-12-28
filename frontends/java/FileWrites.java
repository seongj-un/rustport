import com.sun.source.tree.ClassTree;
import com.sun.source.tree.ExpressionTree;
import com.sun.source.tree.LambdaExpressionTree;
import com.sun.source.tree.MemberReferenceTree;
import com.sun.source.tree.MemberSelectTree;
import com.sun.source.tree.MethodInvocationTree;
import com.sun.source.tree.NewClassTree;
import com.sun.source.tree.Tree;
import com.sun.source.util.TreeScanner;
import java.util.ArrayList;
import java.util.List;
import java.util.stream.Collectors;
import java.util.stream.IntStream;
import javax.lang.model.element.ExecutableElement;
import javax.lang.model.element.TypeElement;
import javax.lang.model.element.VariableElement;
import javax.lang.model.type.ArrayType;
import javax.lang.model.type.TypeKind;
import javax.lang.model.type.TypeMirror;

/** The calls in a piece of code that make files or folders, with every permission bit they can give. */
final class FileWrites extends TreeScanner<Void, Void> {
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
    private final Source.Unit unit;
    private final List<Write> found = new ArrayList<>();
    private int functions;

    private FileWrites(Project project, Source.Unit unit) {
        this.project = project;
        this.unit = unit;
    }

    static List<Write> in(Project project, Source.Unit unit, Tree code) {
        FileWrites scanner = new FileWrites(project, unit);
        scanner.scan(code, null);
        return scanner.found;
    }

    /** A class in the code has its own list. */
    @Override
    public Void visitClass(ClassTree tree, Void unused) {
        return null;
    }

    @Override
    public Void visitLambdaExpression(LambdaExpressionTree tree, Void unused) {
        functions++;
        super.visitLambdaExpression(tree, null);
        functions--;
        return null;
    }

    @Override
    public Void visitMethodInvocation(MethodInvocationTree tree, Void unused) {
        ExpressionTree on = tree.getMethodSelect() instanceof MemberSelectTree select ? select.getExpression() : null;
        add(tree, on, tree.getArguments());
        return super.visitMethodInvocation(tree, null);
    }

    @Override
    public Void visitNewClass(NewClassTree tree, Void unused) {
        add(tree, null, tree.getArguments());
        return super.visitNewClass(tree, null);
    }

    @Override
    public Void visitMemberReference(MemberReferenceTree tree, Void unused) {
        functions++;
        add(tree, null, List.of());
        functions--;
        return super.visitMemberReference(tree, null);
    }

    private void add(Tree at, ExpressionTree on, List<? extends ExpressionTree> args) {
        if (!(project.element(unit, at) instanceof ExecutableElement called) || project.isProject(called)) {
            return;
        }
        TypeMirror type = on == null ? null : project.typeOf(unit, on);
        TypeElement start = Project.element(type);
        Library.Member member = project.library.method(start != null ? start : (TypeElement) called.getEnclosingElement(), called);
        if (member == null || !member.is("file") && !member.is("folder")) {
            return;
        }
        boolean isFile = member.owner().equals("java.io.File");
        String target = isFile ? on == null ? null : shown(on) : args.isEmpty() ? null : shown(args.get(0));
        // By what the method asks for: a Boolean and a T are options where it takes one.
        List<? extends VariableElement> params = called.getParameters();
        String options = IntStream.range(0, args.size()).filter(i -> isOption(params.get(Math.min(i, params.size() - 1)).asType()))
                .mapToObj(i -> shown(args.get(i))).collect(Collectors.joining(", "));
        if (at instanceof MemberReferenceTree && takesOption(called, Project.element(project.typeOf(unit, at)))) {
            // Who calls it gives the options.
            options = shown(at);
        }
        found.add(new Write(member.path(), unit.line(at), target, options.isEmpty() ? null : cut(options), member.is("folder"), functions > 0));
    }

    /** The type of a parameter for an open option, for some of them, or for whether to append: {@code new FileWriter(name, true)}. */
    private boolean isOption(TypeMirror type) {
        if (type instanceof ArrayType array) {
            return isOption(array.getComponentType());
        }
        TypeElement element = Project.element(type);
        return type.getKind() == TypeKind.BOOLEAN || element != null && project.isSubtype(element, "java.nio.file.OpenOption");
    }

    /** Whether a method of {@code function} hands on an option; null is a reference cast to several types, which may. */
    private boolean takesOption(ExecutableElement called, TypeElement function) {
        ExecutableElement asked = function == null ? null : project.functionalMethod(function);
        List<? extends VariableElement> params = called.getParameters();
        return function == null || asked != null && asked.getParameters().size() >= params.size() && params.stream().anyMatch(p -> isOption(p.asType()));
    }

    private String shown(Tree tree) {
        return cut(unit.text(tree).replaceAll("\\s+", " "));
    }

    private static String cut(String text) {
        return text.length() <= SHOWN ? text : text.substring(0, Character.isHighSurrogate(text.charAt(SHOWN - 1)) ? SHOWN - 1 : SHOWN);
    }
}
