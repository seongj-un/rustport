import com.sun.source.tree.AnnotationTree;
import com.sun.source.tree.AssignmentTree;
import com.sun.source.tree.BinaryTree;
import com.sun.source.tree.BlockTree;
import com.sun.source.tree.ClassTree;
import com.sun.source.tree.CompoundAssignmentTree;
import com.sun.source.tree.ExpressionTree;
import com.sun.source.tree.IdentifierTree;
import com.sun.source.tree.ImportTree;
import com.sun.source.tree.LambdaExpressionTree;
import com.sun.source.tree.MemberReferenceTree;
import com.sun.source.tree.MemberSelectTree;
import com.sun.source.tree.MethodInvocationTree;
import com.sun.source.tree.MethodTree;
import com.sun.source.tree.NewClassTree;
import com.sun.source.tree.ParenthesizedTree;
import com.sun.source.tree.Tree;
import com.sun.source.tree.UnaryTree;
import com.sun.source.tree.VariableTree;
import com.sun.source.util.TreePathScanner;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.HashSet;
import java.util.LinkedHashMap;
import java.util.LinkedHashSet;
import java.util.List;
import java.util.Map;
import java.util.Set;
import javax.lang.model.element.Element;
import javax.lang.model.element.ElementKind;
import javax.lang.model.element.ExecutableElement;
import javax.lang.model.element.Modifier;
import javax.lang.model.element.TypeElement;
import javax.lang.model.element.VariableElement;
import javax.lang.model.type.ArrayType;
import javax.lang.model.type.DeclaredType;
import javax.lang.model.type.TypeKind;
import javax.lang.model.type.TypeMirror;
import javax.lang.model.type.TypeVariable;
import javax.lang.model.type.WildcardType;

/**
 * Which objects change after they are made, and which are told apart by
 * which object they are rather than by what they hold.
 */
final class Changes extends TreePathScanner<Void, Void> {
    /** Reasons kept for one class. */
    private static final int REASONS = 5;

    /** A field set where the object is still being made. */
    private record Setting(VariableElement field, String because) {}

    private final Project project;
    private final Construction construction;
    /** Static fields that code can read before they are set: it sees them change. */
    private final Set<VariableElement> readEarly;
    private final Map<Project.TypeInfo, Set<String>> changed = new LinkedHashMap<>();
    private final Map<Project.TypeInfo, List<Setting>> made = new LinkedHashMap<>();
    private final Set<VariableElement> mutated = new HashSet<>();
    private final Set<ExecutableElement> setsOwn = new HashSet<>();
    /** For a method, those that change their object when it does: they call it on theirs, or it overrides them. */
    private final Map<ExecutableElement, List<ExecutableElement>> follow = new HashMap<>();
    private final Set<Project.TypeInfo> compared = new HashSet<>();
    private boolean allCompared;
    private final Set<Project.TypeInfo> equalled = new HashSet<>();
    private boolean allEqualled;

    private Source.Unit unit;
    private Project.TypeInfo type;
    private Project.MethodInfo method;
    /** Whether the code makes the object (or the class, for static code) and nothing has run yet. */
    private boolean making;
    private boolean isStatic;

    Changes(Project project, Construction construction, Set<VariableElement> readEarly) {
        this.project = project;
        this.construction = construction;
        this.readEarly = readEarly;
    }

    void run() {
        for (Source.Unit each : project.source.units) {
            unit = each;
            scan(each.tree(), null);
        }
        project.declared.stream().filter(t -> !t.isInterface()).forEach(this::settle);
        mutated.addAll(readEarly);
        spread();
        followCalls();
        List.copyOf(compared).forEach(t -> below(t, compared));
        List.copyOf(equalled).forEach(t -> below(t, equalled));
    }

    /** Why objects of the type change; empty when none does. */
    Set<String> because(Project.TypeInfo of) {
        return changed.getOrDefault(of, Set.of());
    }

    /** Set outside its initialiser and the constructors. */
    boolean isMutated(VariableElement field) {
        return mutated.contains(field);
    }

    boolean setsOwnField(Project.MethodInfo of) {
        return setsOwn.contains(of.element);
    }

    /** Whether the program can tell two objects of the type with the same fields apart. */
    boolean hasIdentity(Project.TypeInfo of) {
        if (of.is(ElementKind.ENUM)) {
            return false;
        }
        boolean own = of.isRecord();
        for (Project.TypeInfo at = of; at != null && !own; at = project.type(Project.element(at.element.getSuperclass()))) {
            own = at.methods.stream().anyMatch(m -> m.element.getSimpleName().contentEquals("equals") && m.element.getParameters().size() == 1
                    && m.overrides.stream().anyMatch(o -> !project.isProject(o)));
        }
        return allCompared || compared.contains(of) || !own && (allEqualled || equalled.contains(of));
    }

    private void followCalls() {
        for (Project.TypeInfo each : project.declared) {
            for (Project.MethodInfo over : each.methods) {
                over.overrides.stream().filter(project::isProject).forEach(o -> follows(o, over.element));
            }
        }
        List<ExecutableElement> queue = new ArrayList<>(setsOwn);
        for (int i = 0; i < queue.size(); i++) {
            for (ExecutableElement next : follow.getOrDefault(queue.get(i), List.of())) {
                if (setsOwn.add(next)) {
                    queue.add(next);
                }
            }
        }
    }

    private void follows(ExecutableElement one, ExecutableElement other) {
        follow.computeIfAbsent(other, m -> new ArrayList<>()).add(one);
    }

    /** Whether {@code f}, {@code this.f} or {@code super.f} is a member of the object the code runs on, not of one around it. */
    private boolean isOwn(ExpressionTree tree, Element member) {
        boolean named = tree instanceof IdentifierTree || tree instanceof MemberSelectTree select
                && select.getExpression() instanceof IdentifierTree on
                && (on.getName().contentEquals("this") || on.getName().contentEquals("super"));
        return named && project.types.isSubtype(project.types.erasure(type.element.asType()),
                project.types.erasure(member.getEnclosingElement().asType()));
    }

    /** Fields set while the object is made count when the object was given out before. */
    private void settle(Project.TypeInfo of) {
        Set<VariableElement> late = construction.setLate(of);
        if (late.isEmpty()) {
            return;
        }
        for (Setting each : made.getOrDefault(of, List.of())) {
            if (late.contains(each.field())) {
                changes(of, each.because());
            }
        }
        for (VariableElement field : of.components()) {
            // By its initialiser, or by the end of a record's constructor.
            if (late.contains(field) && mutated.add(field) && changed.getOrDefault(of, Set.of()).isEmpty()) {
                changes(of, "sets " + field.getSimpleName() + " in " + of.name + ".new (line " + of.unit.line(of.tree) + ")");
            }
        }
    }

    private void changes(Project.TypeInfo of, String because) {
        Set<String> all = changed.computeIfAbsent(of, t -> new LinkedHashSet<>());
        if (all.size() < REASONS) {
            all.add(because);
        }
    }

    /** An object of a subclass has the field too, and a variable of a type above may hold it. */
    private void spread() {
        for (Project.TypeInfo of : List.copyOf(changed.keySet())) {
            Set<Project.TypeInfo> all = new HashSet<>();
            below(of, all);
            for (Project.TypeInfo each : List.copyOf(all)) {
                above(each, all);
            }
            String because = changed.get(of).iterator().next();
            all.stream().filter(t -> !changed.containsKey(t)).forEach(t -> changes(t, because));
        }
    }

    private static void below(Project.TypeInfo of, Set<Project.TypeInfo> all) {
        all.add(of);
        for (Project.TypeInfo each : of.below) {
            if (!all.contains(each)) {
                below(each, all);
            }
        }
    }

    private static void above(Project.TypeInfo of, Set<Project.TypeInfo> all) {
        for (Project.TypeInfo each : of.above) {
            if (all.add(each)) {
                above(each, all);
            }
        }
    }

    @Override
    public Void visitImport(ImportTree tree, Void unused) {
        return null;
    }

    @Override
    public Void visitAnnotation(AnnotationTree tree, Void unused) {
        return null;
    }

    @Override
    public Void visitClass(ClassTree tree, Void unused) {
        Project.TypeInfo info = project.type(project.element(unit, tree));
        if (info == null) {
            return null;
        }
        Project.TypeInfo outer = type;
        Project.MethodInfo around = method;
        boolean wasMaking = making;
        boolean wasStatic = isStatic;
        type = info;
        method = null;
        for (Tree member : tree.getMembers()) {
            making = true;
            isStatic = member instanceof BlockTree block ? block.isStatic() : member instanceof VariableTree field
                    && project.element(unit, field).getModifiers().contains(Modifier.STATIC);
            scan(member, null);
        }
        type = outer;
        method = around;
        making = wasMaking;
        isStatic = wasStatic;
        return null;
    }

    @Override
    public Void visitMethod(MethodTree tree, Void unused) {
        method = project.method(project.element(unit, tree));
        making = method != null && method.isConstructor();
        isStatic = false;
        scan(tree.getBody(), null);
        method = null;
        return null;
    }

    @Override
    public Void visitLambdaExpression(LambdaExpressionTree tree, Void unused) {
        boolean before = making;
        making = false;
        super.visitLambdaExpression(tree, null);
        making = before;
        return null;
    }

    @Override
    public Void visitAssignment(AssignmentTree tree, Void unused) {
        sets(tree, tree.getVariable());
        return super.visitAssignment(tree, null);
    }

    @Override
    public Void visitCompoundAssignment(CompoundAssignmentTree tree, Void unused) {
        sets(tree, tree.getVariable());
        return super.visitCompoundAssignment(tree, null);
    }

    @Override
    public Void visitUnary(UnaryTree tree, Void unused) {
        if (tree.getKind().name().contains("CREMENT")) {
            sets(tree, tree.getExpression());
        }
        return super.visitUnary(tree, null);
    }

    private void sets(Tree at, ExpressionTree target) {
        ExpressionTree bare = target;
        while (bare instanceof ParenthesizedTree inner) {
            bare = inner.getExpression();
        }
        if (!(project.element(unit, bare) instanceof VariableElement field) || field.getKind() != ElementKind.FIELD) {
            return;
        }
        Project.TypeInfo owner = project.type(field.getEnclosingElement());
        if (owner == null) {
            return;
        }
        if (field.getModifiers().contains(Modifier.STATIC)) {
            if (!(making && isStatic && owner == type)) {
                mutated.add(field);
            }
            return;
        }
        boolean own = construction.ownField(unit, bare) != null;
        String place = method == null ? type.name : method.place();
        String because = "sets " + field.getSimpleName() + " in " + place + " (line " + unit.line(at) + ")";
        if (making && !isStatic && own && owner == type) {
            made.computeIfAbsent(owner, t -> new ArrayList<>()).add(new Setting(field, because));
            return;
        }
        if (method != null && isOwn(bare, field)) {
            setsOwn.add(method.element);
        }
        mutated.add(field);
        changes(owner, because);
    }

    // Identity.

    @Override
    public Void visitBinary(BinaryTree tree, Void unused) {
        if (tree.getKind() == Tree.Kind.EQUAL_TO || tree.getKind() == Tree.Kind.NOT_EQUAL_TO) {
            TypeMirror left = project.typeOf(unit, tree.getLeftOperand());
            TypeMirror right = project.typeOf(unit, tree.getRightOperand());
            if (isObject(left) && isObject(right)) {
                Project.TypeInfo a = project.type(Project.element(left));
                Project.TypeInfo b = project.type(Project.element(right));
                if (a != null) {
                    compared.add(a);
                }
                if (b != null) {
                    compared.add(b);
                }
                allCompared |= a == null && b == null && left.getKind() != TypeKind.ARRAY && right.getKind() != TypeKind.ARRAY;
            }
        }
        return super.visitBinary(tree, null);
    }

    private static boolean isObject(TypeMirror type) {
        return !type.getKind().isPrimitive() && type.getKind() != TypeKind.NULL;
    }

    @Override
    public Void visitMethodInvocation(MethodInvocationTree tree, Void unused) {
        ExpressionTree on = tree.getMethodSelect() instanceof MemberSelectTree select ? select.getExpression() : null;
        ExecutableElement called = (ExecutableElement) project.element(unit, tree);
        if (method != null && project.isProject(called) && isOwn(tree.getMethodSelect(), called)) {
            follows(method.element, called);
        }
        if (on instanceof IdentifierTree name && name.getName().contentEquals("super") && !project.isProject(called)) {
            if (called.getSimpleName().contentEquals("equals") || called.getSimpleName().contentEquals("hashCode")) {
                // The one of Object, whatever the class has for itself.
                compared.add(type);
            }
        } else {
            calls(called, on == null ? null : project.typeOf(unit, on), types(tree.getArguments()), project.typeOf(unit, tree));
        }
        return super.visitMethodInvocation(tree, null);
    }

    @Override
    public Void visitNewClass(NewClassTree tree, Void unused) {
        calls((ExecutableElement) project.element(unit, tree), project.typeOf(unit, tree), types(tree.getArguments()), null);
        return super.visitNewClass(tree, null);
    }

    private List<TypeMirror> types(List<? extends ExpressionTree> trees) {
        List<TypeMirror> all = new ArrayList<>();
        trees.forEach(t -> all.add(project.typeOf(unit, t)));
        return all;
    }

    @Override
    public Void visitMemberReference(MemberReferenceTree tree, Void unused) {
        if (project.element(unit, tree) instanceof ExecutableElement called) {
            calls(called, project.typeOf(unit, tree.getQualifierExpression()), project.exchanged(project.typeOf(unit, tree)), null);
        }
        return super.visitMemberReference(tree, null);
    }

    /** The JDK compares what it gets or holds by equals or a hash code. */
    private void calls(ExecutableElement called, TypeMirror on, List<TypeMirror> given, TypeMirror result) {
        if (project.isProject(called)) {
            String name = called.getSimpleName().toString();
            if (project.type(called.getEnclosingElement()).isRecord() && (name.equals("equals") || name.equals("hashCode"))) {
                equalled(called.getEnclosingElement().asType(), 0);
            }
            return;
        }
        TypeElement start = Project.element(on);
        Library.Member member = project.library.method(start != null ? start : Project.owner(called), called);
        if (member != null && (member.is("equals") || member.is("hash"))) {
            String name = called.getSimpleName().toString();
            project.compared(name, on != null ? on : type.element.asType(), given, result).forEach(t -> equalled(t, 0));
        }
    }

    private void equalled(TypeMirror of, int depth) {
        if (of == null || depth > 8) {
            return;
        }
        switch (of.getKind()) {
            case ARRAY -> equalled(((ArrayType) of).getComponentType(), depth + 1);
            case TYPEVAR -> equalled(((TypeVariable) of).getUpperBound(), depth + 1);
            case WILDCARD -> {
                TypeMirror bound = ((WildcardType) of).getExtendsBound();
                allEqualled |= bound == null;
                equalled(bound, depth + 1);
            }
            case INTERSECTION -> allEqualled = true;
            case DECLARED -> {
                TypeElement element = Project.element(of);
                Project.TypeInfo info = project.type(element);
                if (info != null) {
                    if (equalled.add(info) && info.isRecord()) {
                        info.components().forEach(c -> equalled(c.asType(), 0));
                    }
                    return;
                }
                allEqualled |= element.getQualifiedName().contentEquals("java.lang.Object")
                        || project.library.is(element, "implement") || project.library.is(element, "extend");
                ((DeclaredType) of).getTypeArguments().forEach(a -> equalled(a, depth + 1));
            }
            default -> { }
        }
    }
}
