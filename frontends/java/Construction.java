import com.sun.source.tree.AssignmentTree;
import com.sun.source.tree.BlockTree;
import com.sun.source.tree.ClassTree;
import com.sun.source.tree.ExpressionStatementTree;
import com.sun.source.tree.ExpressionTree;
import com.sun.source.tree.IdentifierTree;
import com.sun.source.tree.IfTree;
import com.sun.source.tree.LambdaExpressionTree;
import com.sun.source.tree.MemberReferenceTree;
import com.sun.source.tree.MemberSelectTree;
import com.sun.source.tree.MethodInvocationTree;
import com.sun.source.tree.NewClassTree;
import com.sun.source.tree.StatementTree;
import com.sun.source.tree.Tree;
import com.sun.source.tree.VariableTree;
import com.sun.source.util.TreeScanner;
import java.util.HashMap;
import java.util.HashSet;
import java.util.Map;
import java.util.Set;
import javax.lang.model.element.Element;
import javax.lang.model.element.ElementKind;
import javax.lang.model.element.Modifier;
import javax.lang.model.element.VariableElement;

/**
 * What happens while an object is made: whether its constructor gives the
 * object out before it is done, and which fields are set before any other
 * code can read them.
 */
final class Construction {
    private final Project project;
    private final Map<Project.TypeInfo, Boolean> leaks = new HashMap<>();

    Construction(Project project) {
        this.project = project;
    }

    /** The fields every constructor sets before the object is given out. */
    Set<VariableElement> setFirst(Project.TypeInfo type) {
        Set<VariableElement> before = new HashSet<>();
        if (superLeaks(type)) {
            return before;
        }
        for (Tree member : type.tree.getMembers()) {
            if (member instanceof VariableTree field && isInstanceField(type, field)) {
                if (field.getInitializer() != null) {
                    if (leaks(type, field.getInitializer())) {
                        return before;
                    }
                    before.add((VariableElement) project.element(type.unit, field));
                }
            } else if (member instanceof BlockTree block && !block.isStatic()) {
                if (setBy(type, block, before)) {
                    return before;
                }
            }
        }
        Set<VariableElement> common = null;
        for (Project.MethodInfo method : type.methods) {
            if (method.isConstructor() && !callsThis(method)) {
                Set<VariableElement> set = new HashSet<>(before);
                if (type.isRecord() && (project.isImplicit(method) || project.isCompact(method))) {
                    set.addAll(type.components());
                } else if (method.tree.getBody() != null) {
                    setBy(type, method.tree.getBody(), set);
                }
                if (common == null) {
                    common = set;
                } else {
                    common.retainAll(set);
                }
            }
        }
        return common == null ? before : common;
    }

    private boolean isInstanceField(Project.TypeInfo type, VariableTree field) {
        return !project.element(type.unit, field).getModifiers().contains(Modifier.STATIC);
    }

    /** Whether the constructor starts with {@code this(..)}. */
    boolean callsThis(Project.MethodInfo constructor) {
        return constructor.tree.getBody() != null && constructor.tree.getBody().getStatements().stream()
                .anyMatch(s -> s instanceof ExpressionStatementTree e && e.getExpression() instanceof MethodInvocationTree call
                        && call.getMethodSelect() instanceof IdentifierTree name && name.getName().contentEquals("this"));
    }

    /** Adds the fields a statement always sets; true when it gives the object out. */
    private boolean setBy(Project.TypeInfo type, StatementTree statement, Set<VariableElement> set) {
        if (statement instanceof BlockTree block) {
            for (StatementTree inner : block.getStatements()) {
                if (setBy(type, inner, set)) {
                    return true;
                }
            }
            return false;
        }
        if (leaks(type, statement)) {
            return true;
        }
        if (statement instanceof IfTree choice && choice.getElseStatement() != null) {
            Set<VariableElement> then = new HashSet<>();
            Set<VariableElement> otherwise = new HashSet<>();
            setBy(type, choice.getThenStatement(), then);
            setBy(type, choice.getElseStatement(), otherwise);
            then.retainAll(otherwise);
            set.addAll(then);
        } else if (statement instanceof ExpressionStatementTree expression) {
            ExpressionTree at = expression.getExpression();
            while (at instanceof AssignmentTree assignment) {
                VariableElement field = ownField(type.unit, assignment.getVariable());
                if (field != null) {
                    set.add(field);
                }
                at = assignment.getExpression();
            }
        }
        return false;
    }

    /** The field {@code f} or {@code this.f} names; null for anything else. */
    VariableElement ownField(Source.Unit unit, ExpressionTree target) {
        boolean own = target instanceof IdentifierTree
                || target instanceof MemberSelectTree select && select.getExpression() instanceof IdentifierTree name
                && name.getName().contentEquals("this");
        Element element = own ? project.element(unit, target) : null;
        return element != null && element.getKind() == ElementKind.FIELD && !element.getModifiers().contains(Modifier.STATIC)
                ? (VariableElement) element : null;
    }

    /** Whether code outside the constructors can get the object before it is done. */
    boolean givesOut(Project.TypeInfo type) {
        return superLeaks(type) || leaks.computeIfAbsent(type, this::anyLeak);
    }

    private boolean superLeaks(Project.TypeInfo type) {
        Project.TypeInfo above = project.type(Project.element(type.element.getSuperclass()));
        return above != null && givesOut(above);
    }

    private boolean anyLeak(Project.TypeInfo type) {
        for (Tree member : type.tree.getMembers()) {
            Tree code = member instanceof VariableTree field && isInstanceField(type, field) ? field.getInitializer()
                    : member instanceof BlockTree block && !block.isStatic() ? block : null;
            if (code != null && leaks(type, code)) {
                return true;
            }
        }
        for (Project.MethodInfo method : type.methods) {
            if (method.isConstructor() && method.tree.getBody() != null && leaks(type, method.tree.getBody())) {
                return true;
            }
        }
        return false;
    }

    /** Whether code of a constructor hands the object to other code, or runs other code of the object. */
    boolean leaks(Project.TypeInfo type, Tree code) {
        return Boolean.TRUE.equals(new Leak(type).scan(code, null));
    }

    private class Leak extends TreeScanner<Boolean, Void> {
        private final Project.TypeInfo type;

        Leak(Project.TypeInfo type) {
            this.type = type;
        }

        @Override
        public Boolean reduce(Boolean a, Boolean b) {
            return Boolean.TRUE.equals(a) || Boolean.TRUE.equals(b);
        }

        @Override
        public Boolean visitIdentifier(IdentifierTree tree, Void unused) {
            return tree.getName().contentEquals("this");
        }

        @Override
        public Boolean visitMemberSelect(MemberSelectTree tree, Void unused) {
            Element element = project.element(type.unit, tree);
            boolean ownField = tree.getExpression() instanceof IdentifierTree && element != null && element.getKind().isField();
            return !ownField && Boolean.TRUE.equals(scan(tree.getExpression(), null));
        }

        @Override
        public Boolean visitMethodInvocation(MethodInvocationTree tree, Void unused) {
            Element method = project.element(type.unit, tree);
            if (tree.getMethodSelect() instanceof IdentifierTree name) {
                boolean construct = name.getName().contentEquals("super") || name.getName().contentEquals("this");
                if (!construct && !method.getModifiers().contains(Modifier.STATIC)) {
                    return true;
                }
                return scan(tree.getArguments(), null);
            }
            return super.visitMethodInvocation(tree, null);
        }

        @Override
        public Boolean visitNewClass(NewClassTree tree, Void unused) {
            Project.TypeInfo made = project.type(project.element(type.unit, tree).getEnclosingElement());
            boolean inner = made != null && !made.element.getModifiers().contains(Modifier.STATIC) && made.outer != null
                    && !made.isRecord() && !made.isInterface();
            return inner || Boolean.TRUE.equals(super.visitNewClass(tree, null));
        }

        @Override
        public Boolean visitMemberReference(MemberReferenceTree tree, Void unused) {
            return scan(tree.getQualifierExpression(), null);
        }

        /** Its code runs when it is called; that it names the object is what counts. */
        @Override
        public Boolean visitLambdaExpression(LambdaExpressionTree tree, Void unused) {
            return namesObject(tree.getBody());
        }

        @Override
        public Boolean visitClass(ClassTree tree, Void unused) {
            return false;
        }

        private boolean namesObject(Tree body) {
            return Boolean.TRUE.equals(new Leak(type) {
                @Override
                public Boolean visitIdentifier(IdentifierTree tree, Void unused) {
                    Element element = project.element(type.unit, tree);
                    return tree.getName().contentEquals("this") || element != null
                            && (element.getKind() == ElementKind.FIELD || element.getKind() == ElementKind.METHOD)
                            && !element.getModifiers().contains(Modifier.STATIC);
                }
            }.scan(body, null));
        }
    }
}
