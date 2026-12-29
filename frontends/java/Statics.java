import com.sun.source.tree.AnnotatedTypeTree;
import com.sun.source.tree.ArrayTypeTree;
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
import com.sun.source.tree.ParameterizedTypeTree;
import com.sun.source.tree.ParenthesizedTree;
import com.sun.source.tree.StatementTree;
import com.sun.source.tree.Tree;
import com.sun.source.tree.TypeCastTree;
import com.sun.source.tree.UnaryTree;
import com.sun.source.tree.VariableTree;
import com.sun.source.util.TreeScanner;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.HashSet;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.Set;
import java.util.function.BooleanSupplier;
import javax.lang.model.element.Element;
import javax.lang.model.element.ElementKind;
import javax.lang.model.element.ExecutableElement;
import javax.lang.model.element.Modifier;
import javax.lang.model.element.TypeElement;
import javax.lang.model.element.VariableElement;
import javax.lang.model.type.TypeMirror;

/**
 * The static initialisation of each class: its steps, and whether it makes
 * no difference when they run. Java runs them at the first use of the class.
 */
final class Statics {
    /** Words of the library table that say a call may fail or run code of the program. */
    private static final Set<String> CALLS_BACK = Set.of("text", "equals", "hash", "order", "nonnull", "changes");

    private record Asked(Object of, long upTo) {}

    private final Project project;
    private final Construction construction;
    private final Map<Project.TypeInfo, Boolean> plain = new HashMap<>();
    private final Map<Asked, Boolean> answers = new HashMap<>();
    private final Map<Project.TypeInfo, Map<VariableElement, Long>> setAt = new HashMap<>();
    /** The static fields that have an object, and no null, from their own step; there once {@link #setAt} was asked. */
    private final Set<Element> filled = new HashSet<>();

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

    /** The place in the text where each static field the steps set has its value: the end of the last step that sets it. */
    Map<VariableElement, Long> setAt(Project.TypeInfo type) {
        return setAt.computeIfAbsent(type, t -> {
            Map<VariableElement, Long> all = new LinkedHashMap<>();
            for (Tree step : steps(t)) {
                if (step instanceof VariableTree field) {
                    VariableElement element = (VariableElement) project.element(t.unit, field);
                    all.put(element, t.unit.end(field));
                    if (isMade(t, field.getInitializer())) {
                        filled.add(element);
                    }
                    continue;
                }
                new TreeScanner<Void, Void>() {
                    @Override
                    public Void visitAssignment(AssignmentTree tree, Void unused) {
                        if (project.element(t.unit, tree.getVariable()) instanceof VariableElement field && field.getEnclosingElement() == t.element
                                && field.getModifiers().contains(Modifier.STATIC)) {
                            all.merge(field, t.unit.end(tree), Math::max);
                        }
                        return super.visitAssignment(tree, null);
                    }
                }.scan(step, null);
            }
            return all;
        });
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
                known = known && step instanceof VariableTree field && isPlain(type, field.getInitializer(), type.unit.start(step));
            }
            plain.put(type, known);
        }
        return known;
    }

    /** The same for an expression; its class has set the static fields up to the place {@code upTo}. */
    private boolean isPlain(Project.TypeInfo in, ExpressionTree tree, long upTo) {
        if (tree == null || tree instanceof LiteralTree || tree instanceof LambdaExpressionTree
                || Formats.constant(project, in.unit, tree) != null) {
            return true;
        }
        if (tree instanceof MemberReferenceTree named) {
            return isPlainReceiver(in, named.getQualifierExpression(), upTo);
        }
        if (tree instanceof ParenthesizedTree inner) {
            return isPlain(in, inner.getExpression(), upTo);
        }
        if (tree instanceof IdentifierTree || tree instanceof MemberSelectTree) {
            return isPlainName(in, tree, upTo);
        }
        if (tree instanceof UnaryTree unary) {
            return isPlainPart(in, unary.getExpression(), upTo) && !tree.getKind().name().contains("CREMENT");
        }
        if (tree instanceof BinaryTree both) {
            boolean fails = tree.getKind() == Tree.Kind.DIVIDE || tree.getKind() == Tree.Kind.REMAINDER;
            return !fails && isPlainPart(in, both.getLeftOperand(), upTo) && isPlainPart(in, both.getRightOperand(), upTo);
        }
        if (tree instanceof ConditionalExpressionTree choice) {
            return isPlainPart(in, choice.getCondition(), upTo) && isPlain(in, choice.getTrueExpression(), upTo)
                    && isPlain(in, choice.getFalseExpression(), upTo);
        }
        if (tree instanceof TypeCastTree cast) {
            return project.typeOf(in.unit, tree).getKind().isPrimitive() && isPlainPart(in, cast.getExpression(), upTo);
        }
        if (tree instanceof NewArrayTree array) {
            return array.getDimensions().stream().allMatch(d -> d instanceof LiteralTree)
                    && (array.getInitializers() == null || array.getInitializers().stream().allMatch(e -> isPlain(in, e, upTo)));
        }
        if (tree instanceof NewClassTree made) {
            return isPlainMade(in, made, upTo);
        }
        return tree instanceof MethodInvocationTree call && isPlainCall(in, call, upTo);
    }

    /** What stands before a {@code ::}: a type, or a value that is made where the reference is, and fails there when it is null. */
    private boolean isPlainReceiver(Project.TypeInfo in, ExpressionTree tree, long upTo) {
        if (tree instanceof ParenthesizedTree inner) {
            return isPlainReceiver(in, inner.getExpression(), upTo);
        }
        if (tree instanceof ParameterizedTypeTree || tree instanceof ArrayTypeTree || tree instanceof AnnotatedTypeTree || Construction.isSelf(tree)) {
            return true;
        }
        if (Formats.constant(project, in.unit, tree) != null) {
            return true;
        }
        if (tree instanceof IdentifierTree || tree instanceof MemberSelectTree) {
            Element named = project.element(in.unit, tree);
            // System.out is there from the start.
            boolean given = named instanceof VariableElement && !project.isProject(named) && named.getModifiers().contains(Modifier.STATIC);
            return named instanceof TypeElement || given || isPlainName(in, tree, upTo) && filled.contains(named);
        }
        return isMade(in, tree) && isPlain(in, tree, upTo);
    }

    /** An expression that is no null as it is written. */
    private boolean isMade(Project.TypeInfo in, ExpressionTree tree) {
        if (tree instanceof MethodInvocationTree call) {
            ExecutableElement called = (ExecutableElement) project.element(in.unit, call);
            Library.Member member = project.isProject(called) ? null : project.library.method(Project.owner(called), called);
            return member != null && !member.is("null");
        }
        return tree instanceof NewClassTree || tree instanceof NewArrayTree || tree instanceof LambdaExpressionTree
                || tree instanceof MemberReferenceTree || Formats.constant(project, in.unit, tree) != null;
    }

    /** An operand: a null in a boxed one would fail, and the text of an object runs its code. */
    private boolean isPlainPart(Project.TypeInfo in, ExpressionTree tree, long upTo) {
        TypeMirror type = project.typeOf(in.unit, tree);
        TypeElement element = Project.element(type);
        boolean simple = type.getKind().isPrimitive() || element != null && element.getQualifiedName().contentEquals("java.lang.String");
        return simple && isPlain(in, tree, upTo);
    }

    /** A constant, a parameter, or a field of the same class; a static one only when it is set before. */
    private boolean isPlainName(Project.TypeInfo in, ExpressionTree tree, long upTo) {
        if (!(project.element(in.unit, tree) instanceof VariableElement variable)) {
            return false;
        }
        boolean onObject = tree instanceof MemberSelectTree select && !Construction.isSelf(select.getExpression())
                && project.element(in.unit, select.getExpression()) instanceof VariableElement;
        if (onObject || isBoxed(variable.asType())) {
            return false;
        }
        if (variable.getConstantValue() != null || !variable.getKind().isField()) {
            return true;
        }
        boolean own = variable.getEnclosingElement() == in.element && variable.getModifiers().contains(Modifier.FINAL);
        return own && (!variable.getModifiers().contains(Modifier.STATIC) || setAt(in).getOrDefault(variable, Long.MAX_VALUE) <= upTo);
    }

    /** It may go where a number is expected, and be null. */
    private boolean isBoxed(TypeMirror type) {
        try {
            return !type.getKind().isPrimitive() && project.types.unboxedType(type) != null;
        } catch (IllegalArgumentException e) {
            return false;
        }
    }

    private boolean isPlainMade(Project.TypeInfo in, NewClassTree tree, long upTo) {
        ExecutableElement constructor = (ExecutableElement) project.element(in.unit, tree);
        TypeElement type = Project.owner(constructor);
        if (tree.getEnclosingExpression() != null || !tree.getArguments().stream().allMatch(a -> isPlain(in, a, upTo))) {
            return false;
        }
        Project.TypeInfo made = project.type(type);
        if (made == null) {
            Library.Member member = project.library.method(type, constructor);
            return member != null && isQuiet(type, member);
        }
        if (made.is(ElementKind.ENUM) && !made.isEnum()) {
            // A constant with a body: any constructor of the enum.
            return setsPlainFields(made, Long.MIN_VALUE) && setsPlainFields(in, upTo)
                    && in.methods.stream().allMatch(m -> !m.isConstructor() || project.isImplicit(m) || onlySets(in, m, upTo));
        }
        if (made != in && !isPlain(made) || !Project.isNone(made.element.getSuperclass()) && !made.isEnum() && !made.isRecord()) {
            return false;
        }
        Project.MethodInfo method = project.method(constructor);
        // Another class has all its fields: its steps are done.
        long there = made == in ? upTo : Long.MAX_VALUE - 1;
        return setsPlainFields(made, there) && (method == null || project.isImplicit(method) || onlySets(made, method, there));
    }

    /** Whether the fields start with plain values, and no other code runs for an object. */
    private boolean setsPlainFields(Project.TypeInfo made, long upTo) {
        return once(made, upTo, () -> findsPlainFields(made, upTo));
    }

    /** One answer for each class or constructor: two objects of it in each of its users would double the work. */
    private boolean once(Object of, long upTo, BooleanSupplier find) {
        Asked asked = new Asked(of, upTo);
        Boolean known = answers.get(asked);
        if (known == null) {
            // One that makes itself is not plain.
            answers.put(asked, false);
            known = find.getAsBoolean();
            answers.put(asked, known);
        }
        return known;
    }

    private boolean findsPlainFields(Project.TypeInfo made, long upTo) {
        return made.tree.getMembers().stream().noneMatch(m -> m instanceof BlockTree block && !block.isStatic()
                || m instanceof VariableTree field && !project.element(made.unit, m).getModifiers().contains(Modifier.STATIC)
                && !isPlain(made, field.getInitializer(), upTo));
    }

    /** A constructor that only sets fields to plain values. */
    private boolean onlySets(Project.TypeInfo made, Project.MethodInfo constructor, long upTo) {
        return once(constructor, upTo, () -> findsOnlySets(made, constructor, upTo));
    }

    private boolean findsOnlySets(Project.TypeInfo made, Project.MethodInfo constructor, long upTo) {
        for (StatementTree statement : constructor.tree.getBody().getStatements()) {
            ExpressionTree at = statement instanceof ExpressionStatementTree expression ? expression.getExpression() : null;
            boolean above = at instanceof MethodInvocationTree call && call.getMethodSelect().toString().equals("super")
                    && call.getArguments().isEmpty();
            boolean sets = at instanceof AssignmentTree set && construction.ownField(made.unit, set.getVariable()) != null
                    && isPlain(made, set.getExpression(), upTo);
            if (!above && !sets) {
                return false;
            }
        }
        return true;
    }

    private boolean isPlainCall(Project.TypeInfo in, MethodInvocationTree tree, long upTo) {
        ExecutableElement called = (ExecutableElement) project.element(in.unit, tree);
        if (project.isProject(called) || !called.getModifiers().contains(Modifier.STATIC)
                || !tree.getArguments().stream().allMatch(a -> isPlain(in, a, upTo))) {
            return false;
        }
        TypeElement owner = Project.owner(called);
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
