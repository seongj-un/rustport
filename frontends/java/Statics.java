import com.sun.source.tree.AssignmentTree;
import com.sun.source.tree.BinaryTree;
import com.sun.source.tree.BlockTree;
import com.sun.source.tree.ConditionalExpressionTree;
import com.sun.source.tree.ExpressionStatementTree;
import com.sun.source.tree.ExpressionTree;
import com.sun.source.tree.IdentifierTree;
import com.sun.source.tree.LambdaExpressionTree;
import com.sun.source.tree.LiteralTree;
import com.sun.source.tree.MemberReferenceTree;
import com.sun.source.tree.MemberSelectTree;
import com.sun.source.tree.MethodInvocationTree;
import com.sun.source.tree.NewArrayTree;
import com.sun.source.tree.NewClassTree;
import com.sun.source.tree.ParenthesizedTree;
import com.sun.source.tree.StatementTree;
import com.sun.source.tree.Tree;
import com.sun.source.tree.TypeCastTree;
import com.sun.source.tree.UnaryTree;
import com.sun.source.tree.VariableTree;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import java.util.Set;
import javax.lang.model.element.Element;
import javax.lang.model.element.ElementKind;
import javax.lang.model.element.ExecutableElement;
import javax.lang.model.element.Modifier;
import javax.lang.model.element.TypeElement;
import javax.lang.model.element.VariableElement;

/**
 * The static initialisation of each class: its steps, and whether it makes
 * no difference when they run. Java runs them at the first use of the class.
 */
final class Statics {
    /** Words of the library table that say a call may fail or run code of the program. */
    private static final Set<String> CALLS_BACK = Set.of("text", "equals", "hash", "order", "nonnull", "changes");

    private final Project project;
    private final Construction construction;
    private final Map<Project.TypeInfo, Boolean> plain = new HashMap<>();

    Statics(Project project, Construction construction) {
        this.project = project;
        this.construction = construction;
    }

    /** The members that run when the class is first used, constants left out. */
    List<Tree> steps(Project.TypeInfo type) {
        List<Tree> steps = new ArrayList<>();
        for (Tree member : type.tree.getMembers()) {
            if (member instanceof BlockTree block && block.isStatic()) {
                steps.add(member);
            } else if (member instanceof VariableTree field && field.getInitializer() != null) {
                VariableElement element = (VariableElement) project.element(type.unit, field);
                if (element.getModifiers().contains(Modifier.STATIC) && element.getConstantValue() == null) {
                    steps.add(member);
                }
            }
        }
        return steps;
    }

    /** Whether the steps give the same whenever they run, and cannot fail. */
    boolean isPlain(Project.TypeInfo type) {
        Boolean known = plain.get(type);
        if (known == null) {
            // While it is being asked, a class that needs itself is not plain.
            plain.put(type, false);
            Project.TypeInfo above = project.type(Project.element(type.element.getSuperclass()));
            known = above == null || isPlain(above);
            for (Tree step : steps(type)) {
                known = known && step instanceof VariableTree field && isPlain(type, field.getInitializer());
            }
            plain.put(type, known);
        }
        return known;
    }

    private boolean isPlain(Project.TypeInfo in, ExpressionTree tree) {
        if (tree == null || tree instanceof LiteralTree || tree instanceof LambdaExpressionTree || tree instanceof MemberReferenceTree
                || Formats.constant(project, in.unit, tree) != null) {
            return true;
        }
        if (tree instanceof ParenthesizedTree inner) {
            return isPlain(in, inner.getExpression());
        }
        if (tree instanceof IdentifierTree || tree instanceof MemberSelectTree) {
            return isPlainName(in, project.element(in.unit, tree));
        }
        if (tree instanceof UnaryTree unary) {
            return isPlain(in, unary.getExpression()) && !tree.getKind().name().contains("CREMENT");
        }
        if (tree instanceof BinaryTree both) {
            boolean fails = tree.getKind() == Tree.Kind.DIVIDE || tree.getKind() == Tree.Kind.REMAINDER;
            return !fails && isPlain(in, both.getLeftOperand()) && isPlain(in, both.getRightOperand());
        }
        if (tree instanceof ConditionalExpressionTree choice) {
            return isPlain(in, choice.getCondition()) && isPlain(in, choice.getTrueExpression()) && isPlain(in, choice.getFalseExpression());
        }
        if (tree instanceof TypeCastTree cast) {
            return project.typeOf(in.unit, tree).getKind().isPrimitive() && isPlain(in, cast.getExpression());
        }
        if (tree instanceof NewArrayTree array) {
            return array.getDimensions().stream().allMatch(d -> d instanceof LiteralTree)
                    && (array.getInitializers() == null || array.getInitializers().stream().allMatch(e -> isPlain(in, e)));
        }
        if (tree instanceof NewClassTree made) {
            return isPlainMade(in, made);
        }
        return tree instanceof MethodInvocationTree call && isPlainCall(in, call);
    }

    /** A constant, a parameter, or a static field of the same class that is set before. */
    private static boolean isPlainName(Project.TypeInfo in, Element element) {
        return element instanceof VariableElement variable && (variable.getConstantValue() != null || !variable.getKind().isField()
                || variable.getEnclosingElement() == in.element && variable.getModifiers().contains(Modifier.FINAL));
    }

    private boolean isPlainMade(Project.TypeInfo in, NewClassTree tree) {
        ExecutableElement constructor = (ExecutableElement) project.element(in.unit, tree);
        TypeElement type = (TypeElement) constructor.getEnclosingElement();
        if (tree.getEnclosingExpression() != null || !tree.getArguments().stream().allMatch(a -> isPlain(in, a))) {
            return false;
        }
        Project.TypeInfo made = project.type(type);
        if (made == null) {
            Library.Member member = project.library.method(type, constructor);
            return member != null && isQuiet(type, member);
        }
        if (made.is(ElementKind.ENUM) && !made.isEnum()) {
            // A constant with a body: any constructor of the enum.
            return setsPlainFields(made) && setsPlainFields(in)
                    && in.methods.stream().allMatch(m -> !m.isConstructor() || project.isImplicit(m) || onlySets(in, m));
        }
        if (made != in && !isPlain(made) || !Project.isNone(made.element.getSuperclass()) && !made.isEnum() && !made.isRecord()) {
            return false;
        }
        Project.MethodInfo method = project.method(constructor);
        return setsPlainFields(made) && (method == null || project.isImplicit(method) || onlySets(made, method));
    }

    /** Whether the fields start with plain values, and no other code runs for an object. */
    private boolean setsPlainFields(Project.TypeInfo made) {
        return made.tree.getMembers().stream().noneMatch(m -> m instanceof BlockTree block && !block.isStatic()
                || m instanceof VariableTree field && !project.element(made.unit, m).getModifiers().contains(Modifier.STATIC)
                && !isPlain(made, field.getInitializer()));
    }

    /** A constructor that only sets fields to plain values. */
    private boolean onlySets(Project.TypeInfo made, Project.MethodInfo constructor) {
        for (StatementTree statement : constructor.tree.getBody().getStatements()) {
            ExpressionTree at = statement instanceof ExpressionStatementTree expression ? expression.getExpression() : null;
            boolean above = at instanceof MethodInvocationTree call && call.getMethodSelect().toString().equals("super")
                    && call.getArguments().isEmpty();
            boolean sets = at instanceof AssignmentTree set && construction.ownField(made.unit, set.getVariable()) != null
                    && isPlain(made, set.getExpression());
            if (!above && !sets) {
                return false;
            }
        }
        return true;
    }

    private boolean isPlainCall(Project.TypeInfo in, MethodInvocationTree tree) {
        ExecutableElement called = (ExecutableElement) project.element(in.unit, tree);
        if (project.isProject(called) || !called.getModifiers().contains(Modifier.STATIC)
                || !tree.getArguments().stream().allMatch(a -> isPlain(in, a))) {
            return false;
        }
        TypeElement owner = (TypeElement) called.getEnclosingElement();
        Library.Member member = project.library.method(owner, called);
        // List.of(1, 2): only a null could make it fail.
        boolean given = member != null && member.is("nonnull") && tree.getArguments().stream()
                .allMatch(a -> Formats.constant(project, in.unit, a) != null);
        return member != null && (isQuiet(owner, member) || given && !member.is("salted"));
    }

    private boolean isQuiet(TypeElement owner, Library.Member member) {
        return member.raises().isEmpty() && !project.library.is(owner, "outside") && CALLS_BACK.stream().noneMatch(member::is);
    }
}
