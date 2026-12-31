import com.sun.source.tree.ArrayAccessTree;
import com.sun.source.tree.AssignmentTree;
import com.sun.source.tree.ClassTree;
import com.sun.source.tree.CompoundAssignmentTree;
import com.sun.source.tree.ConditionalExpressionTree;
import com.sun.source.tree.EnhancedForLoopTree;
import com.sun.source.tree.ExpressionTree;
import com.sun.source.tree.IdentifierTree;
import com.sun.source.tree.LambdaExpressionTree;
import com.sun.source.tree.MemberReferenceTree;
import com.sun.source.tree.MemberSelectTree;
import com.sun.source.tree.MethodInvocationTree;
import com.sun.source.tree.NewArrayTree;
import com.sun.source.tree.NewClassTree;
import com.sun.source.tree.ParenthesizedTree;
import com.sun.source.tree.Tree;
import com.sun.source.tree.TypeCastTree;
import com.sun.source.tree.UnaryTree;
import com.sun.source.tree.VariableTree;
import com.sun.source.util.TreeScanner;
import java.util.ArrayDeque;
import java.util.ArrayList;
import java.util.Deque;
import java.util.HashMap;
import java.util.HashSet;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.Set;
import javax.lang.model.element.Element;
import javax.lang.model.element.ElementKind;
import javax.lang.model.element.ExecutableElement;
import javax.lang.model.element.Modifier;
import javax.lang.model.element.TypeElement;
import javax.lang.model.type.TypeKind;
import javax.lang.model.type.TypeMirror;

/**
 * Whether the functions given to a stream show in which order they are called: one prints, or changes something that is
 * not known to be its own. Its own is what it makes, with {@code new} or as an array that the JDK makes for it, and the
 * element it is called with: that is changed the same way whenever its turn is. What a method of the program does that it
 * calls, or a function that a variable holds, is not followed.
 */
final class Loud extends TreeScanner<Void, Void> {
    /** Calls on an object of the JDK that can change and does not by these. All others count as a change. */
    private static final Set<String> LOOKS = Set.of("size", "length", "isEmpty", "empty", "contains", "containsAll", "containsKey",
            "containsValue", "get", "getOrDefault", "getFirst", "getLast", "getKey", "getValue", "indexOf", "lastIndexOf", "search",
            "peek", "peekFirst", "peekLast", "element", "first", "last", "firstKey", "lastKey", "firstEntry", "lastEntry", "floor",
            "floorKey", "floorEntry", "ceiling", "ceilingKey", "ceilingEntry", "higher", "higherKey", "higherEntry", "lower",
            "lowerKey", "lowerEntry", "keySet", "navigableKeySet", "descendingKeySet", "values", "entrySet", "subList", "subSet",
            "headSet", "tailSet", "descendingSet", "subMap", "headMap", "tailMap", "descendingMap", "reversed", "iterator",
            "descendingIterator", "hasNext", "stream", "forEach", "toArray", "charAt", "substring", "equals", "hashCode", "toString",
            "getenv", "lineSeparator", "exists", "notExists", "isFile", "isDirectory", "isRegularFile", "getName", "getPath",
            "getParent", "toPath", "readString", "readAllLines");

    private final Project project;
    private final Flow flow;
    /** How many functions are around: what is in none runs once, before the first element. */
    private int depth;
    /** The variables of the functions. */
    private final Set<Element> variables = new HashSet<>();
    /**
     * What each variable was given, besides the element for a parameter of a function that the stream calls. One that has
     * something from elsewhere, as that of a loop, is not here.
     */
    private final Map<Element, List<ExpressionTree>> given = new LinkedHashMap<>();
    /** The objects that change. */
    private final List<ExpressionTree> changed = new ArrayList<>();
    private boolean loud;

    private Loud(Project project, Flow flow) {
        this.project = project;
        this.flow = flow;
    }

    static boolean isLoud(Project project, Flow flow, List<? extends ExpressionTree> functions) {
        if (functions == null) {
            return false;
        }
        Loud all = new Loud(project, flow);
        all.scan(functions, null);
        return all.loud || !all.changed.isEmpty() && all.changesOthers();
    }

    @Override
    public Void visitLambdaExpression(LambdaExpressionTree tree, Void unused) {
        depth++;
        super.visitLambdaExpression(tree, null);
        depth--;
        return null;
    }

    @Override
    public Void visitClass(ClassTree tree, Void unused) {
        depth++;
        super.visitClass(tree, null);
        depth--;
        return null;
    }

    @Override
    public Void visitVariable(VariableTree tree, Void unused) {
        Element variable = flow.element(tree);
        if (depth > 0 && variable.getKind() != ElementKind.FIELD) {
            variables.add(variable);
            if (variable.getKind() == ElementKind.LOCAL_VARIABLE || variable.getKind() == ElementKind.PARAMETER && depth == 1) {
                given.put(variable, new ArrayList<>());
                gives(variable, tree.getInitializer());
            }
        }
        return super.visitVariable(tree, null);
    }

    @Override
    public Void visitEnhancedForLoop(EnhancedForLoopTree tree, Void unused) {
        super.visitEnhancedForLoop(tree, null);
        given.remove(flow.element(tree.getVariable()));
        return null;
    }

    private void gives(Element variable, ExpressionTree value) {
        if (value != null && given.containsKey(variable)) {
            given.get(variable).add(value);
        }
    }

    @Override
    public Void visitAssignment(AssignmentTree tree, Void unused) {
        assigned(tree.getVariable(), tree.getExpression());
        return super.visitAssignment(tree, null);
    }

    @Override
    public Void visitCompoundAssignment(CompoundAssignmentTree tree, Void unused) {
        assigned(tree.getVariable(), null);
        return super.visitCompoundAssignment(tree, null);
    }

    @Override
    public Void visitUnary(UnaryTree tree, Void unused) {
        if (tree.getKind().name().contains("CREMENT")) {
            assigned(tree.getExpression(), null);
        }
        return super.visitUnary(tree, null);
    }

    /** A variable, a field or an element gets another value. */
    private void assigned(ExpressionTree place, ExpressionTree value) {
        ExpressionTree at = bare(place);
        Element element = flow.element(at);
        if (at instanceof ArrayAccessTree array) {
            changes(array.getExpression());
        } else if (at instanceof MemberSelectTree select && !isStatic(element)) {
            changes(select.getExpression());
        } else if (variables.contains(element)) {
            gives(element, value);
        } else {
            loud |= depth > 0;
        }
    }

    @Override
    public Void visitMethodInvocation(MethodInvocationTree tree, Void unused) {
        ExpressionTree on = tree.getMethodSelect() instanceof MemberSelectTree select ? select.getExpression() : null;
        if (depth > 0 && flow.element(tree.getMethodSelect()) instanceof ExecutableElement called) {
            calls(called, on, tree.getArguments());
        }
        return super.visitMethodInvocation(tree, null);
    }

    @Override
    public Void visitMemberReference(MemberReferenceTree tree, Void unused) {
        super.visitMemberReference(tree, null);
        depth++;
        if (flow.element(tree) instanceof ExecutableElement called) {
            calls(called, tree.getQualifierExpression(), null);
        }
        depth--;
        return null;
    }

    /** A call on {@code on}, null for one of the class around; without {@code args} where it is a method reference. */
    private void calls(ExecutableElement called, ExpressionTree on, List<? extends ExpressionTree> args) {
        if (called.getKind() != ElementKind.METHOD || project.isProject(called)) {
            return;
        }
        TypeElement type = on == null ? null : Project.element(flow.type(on));
        TypeElement start = type != null ? type : Project.owner(called);
        Library.Member member = project.library.method(start, called);
        if (member == null) {
            // It is listed as one that the runtime does not have.
            return;
        }
        String name = called.getSimpleName().toString();
        boolean copies = name.equals("arraycopy");
        boolean isStatic = isStatic(called);
        if (isStatic ? called.getReturnType().getKind() != TypeKind.VOID && !member.is("changes") && !project.library.is(start, "outside")
                : !canChange(member.owner())) {
            return;
        }
        if (name.equals("toArray") && args != null && args.size() == 1 && flow.type(args.get(0)).getKind() == TypeKind.ARRAY) {
            changes(args.get(0));
        }
        if (LOOKS.contains(name)) {
            return;
        }
        if (project.library.is(start, "outside") && !copies) {
            loud = true;
        } else if (args == null && (isStatic || flow.element(on) instanceof TypeElement)) {
            // `StringBuilder::reverse`, `Arrays::sort`: the function's own argument.
            loud |= depth > 1;
        } else if (isStatic) {
            changes(args.get(copies ? 2 : 0));
            args.stream().filter(a -> isRandom(flow.type(a))).forEach(this::changes);
        } else if (on == null || args == null && depth == 1) {
            // `new Random(1)::nextInt`: made once, before the first element.
            loud = true;
        } else {
            changes(on);
        }
    }

    /** Whether the JDK's type with this name in {@link LibraryTable} has objects that change. */
    private static boolean canChange(String type) {
        return type.equals("java.lang.StringBuilder") || type.startsWith("java.io.") || type.startsWith("java.util.")
                && !type.startsWith("java.util.function.") && !type.startsWith("java.util.stream.") && !type.startsWith("java.util.Optional")
                && !type.endsWith("SummaryStatistics") && !type.equals("java.util.Comparator");
    }

    private static boolean isRandom(TypeMirror type) {
        TypeElement element = Project.element(type);
        return element != null && element.getQualifiedName().contentEquals("java.util.Random");
    }

    private static boolean isStatic(Element element) {
        return element != null && element.getModifiers().contains(Modifier.STATIC);
    }

    private static ExpressionTree bare(ExpressionTree tree) {
        ExpressionTree at = tree;
        while (at instanceof ParenthesizedTree || at instanceof TypeCastTree) {
            at = at instanceof ParenthesizedTree inner ? inner.getExpression() : ((TypeCastTree) at).getExpression();
        }
        return at;
    }

    private void changes(ExpressionTree object) {
        if (depth > 0) {
            changed.add(object);
        }
    }

    /** Whether an object that changes can be another than the function's own. */
    private boolean changesOthers() {
        Set<Element> others = new HashSet<>();
        Deque<Element> next = new ArrayDeque<>();
        Map<Element, List<Element>> passed = new HashMap<>();
        given.forEach((variable, values) -> {
            for (ExpressionTree value : values) {
                List<Element> from = new ArrayList<>();
                if (!comesFrom(value, from) && others.add(variable)) {
                    next.add(variable);
                }
                from.forEach(f -> passed.computeIfAbsent(f, k -> new ArrayList<>()).add(variable));
            }
        });
        while (!next.isEmpty()) {
            for (Element variable : passed.getOrDefault(next.remove(), List.of())) {
                if (others.add(variable)) {
                    next.add(variable);
                }
            }
        }
        for (ExpressionTree object : changed) {
            List<Element> from = new ArrayList<>();
            if (!comesFrom(object, from) || from.stream().anyMatch(others::contains)) {
                return true;
            }
        }
        return false;
    }

    /** Whether an object is the function's own if what the variables {@code from} were given is. */
    private boolean comesFrom(ExpressionTree object, List<Element> from) {
        ExpressionTree at = bare(object);
        // `new StringBuilder().append(x).append(y)`, `made.keySet()`: the object itself, or a part that changes with it.
        while (at instanceof MethodInvocationTree call) {
            if (!(flow.element(call.getMethodSelect()) instanceof ExecutableElement called) || project.isProject(called)
                    || !(call.getMethodSelect() instanceof MemberSelectTree select)) {
                return false;
            }
            TypeMirror cloned = called.getSimpleName().contentEquals("clone") ? flow.type(select.getExpression()) : null;
            TypeKind gives = cloned != null ? cloned.getKind() : called.getReturnType().getKind();
            boolean fills = called.getParameters().stream().anyMatch(p -> p.asType().getKind() == TypeKind.ARRAY);
            if (gives == TypeKind.ARRAY && (isStatic(called) || !fills)) {
                // `text.toCharArray()`, `Arrays.copyOf(a, 2)`, `a.clone()`.
                return true;
            }
            if (isStatic(called) || gives != TypeKind.DECLARED && gives != TypeKind.ARRAY) {
                return false;
            }
            // `list.toArray(a)` can give `a`.
            at = bare(gives == TypeKind.ARRAY ? call.getArguments().get(0) : select.getExpression());
        }
        if (at instanceof ConditionalExpressionTree either) {
            return comesFrom(either.getTrueExpression(), from) && comesFrom(either.getFalseExpression(), from);
        }
        if (at instanceof AssignmentTree assignment) {
            return comesFrom(assignment.getExpression(), from);
        }
        if (at instanceof IdentifierTree) {
            Element variable = flow.element(at);
            from.add(variable);
            return given.containsKey(variable);
        }
        return at instanceof NewClassTree || at instanceof NewArrayTree || at.getKind() == Tree.Kind.NULL_LITERAL;
    }
}
