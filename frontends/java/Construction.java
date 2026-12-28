import com.sun.source.tree.BlockTree;
import com.sun.source.tree.ExpressionStatementTree;
import com.sun.source.tree.ExpressionTree;
import com.sun.source.tree.IdentifierTree;
import com.sun.source.tree.MemberSelectTree;
import com.sun.source.tree.MethodInvocationTree;
import com.sun.source.tree.StatementTree;
import com.sun.source.tree.Tree;
import com.sun.source.tree.VariableTree;
import java.util.BitSet;
import java.util.HashMap;
import java.util.HashSet;
import java.util.List;
import java.util.Map;
import java.util.Set;
import javax.lang.model.element.Element;
import javax.lang.model.element.ElementKind;
import javax.lang.model.element.Modifier;
import javax.lang.model.element.VariableElement;

/**
 * What happens while an object is made: which constructors give the object
 * out before it is done, which fields have their value whenever code reads
 * them, and which are set when other code may have seen the object.
 */
final class Construction {
    /** What {@link Filling} finds of one class. */
    private static final class Made {
        final Set<VariableElement> first = new HashSet<>();
        final Set<VariableElement> late = new HashSet<>();
        final Map<Project.MethodInfo, Boolean> gives = new HashMap<>();
        boolean givesAny;
    }

    private final Project project;
    private final Map<Project.TypeInfo, Made> made = new HashMap<>();

    Construction(Project project) {
        this.project = project;
    }

    /** The fields that have their value whenever anything reads them, whichever constructor runs. */
    Set<VariableElement> setFirst(Project.TypeInfo type) {
        return made(type).first;
    }

    /** The fields that get a value when code outside the constructors may have read them before. */
    Set<VariableElement> setLate(Project.TypeInfo type) {
        return made(type).late;
    }

    /** Whether code outside the constructors can get the object before the constructor is done. */
    boolean givesOut(Project.MethodInfo constructor) {
        return made(constructor.owner).gives.getOrDefault(constructor, false);
    }

    private Made made(Project.TypeInfo type) {
        Made known = made.get(type);
        if (known == null) {
            known = make(type);
            made.put(type, known);
        }
        return known;
    }

    private Made make(Project.TypeInfo type) {
        Made result = new Made();
        List<VariableElement> fields = type.components();
        Filling start = new Filling(project, type, fields, null, false);
        for (Tree member : type.tree.getMembers()) {
            if (member instanceof VariableTree field && !project.element(type.unit, field).getModifiers().contains(Modifier.STATIC)
                    || member instanceof BlockTree block && !block.isStatic()) {
                start.scan(member, null);
            }
        }
        Map<Project.MethodInfo, Filling> all = new HashMap<>();
        BitSet first = null;
        BitSet late = new BitSet();
        for (Project.MethodInfo method : type.methods) {
            if (method.isConstructor()) {
                Filling filling = construct(method, fields, start, all);
                result.gives.put(method, filling.isGiven());
                result.givesAny |= filling.isGiven();
                late.or(filling.late());
                first = Filling.both(first, filling.first());
            }
        }
        for (int i = 0; i < fields.size(); i++) {
            if (first != null && first.get(i)) {
                result.first.add(fields.get(i));
            }
            if (late.get(i)) {
                result.late.add(fields.get(i));
            }
        }
        return result;
    }

    private Filling construct(Project.MethodInfo constructor, List<VariableElement> fields, Filling start, Map<Project.MethodInfo, Filling> all) {
        Filling known = all.get(constructor);
        if (known != null) {
            return known;
        }
        Project.TypeInfo type = constructor.owner;
        MethodInvocationTree call = constructorCall(constructor.tree.getBody());
        Project.MethodInfo called = call == null ? null : project.method(project.element(type.unit, call));
        Project.TypeInfo above = project.type(Project.element(type.element.getSuperclass()));
        boolean given = called == null ? call != null && above != null && made(above).givesAny
                : called.owner == type ? construct(called, fields, start, all).isGiven() : givesOut(called);
        Filling filling = new Filling(project, type, fields, start, given);
        if (call == null) {
            filling.start();
        }
        filling.scan(constructor.tree.getBody(), null);
        if (type.isRecord() && (project.isImplicit(constructor) || project.isCompact(constructor))) {
            // The parameters go to the fields at the end.
            fields.forEach(filling::sets);
        }
        filling.end();
        all.put(constructor, filling);
        return filling;
    }

    /** {@code super(..)}, {@code outer.super(..)} or {@code this(..)} in the body of a constructor; null when it has none. */
    static MethodInvocationTree constructorCall(BlockTree body) {
        for (StatementTree statement : body.getStatements()) {
            if (statement instanceof ExpressionStatementTree expression && expression.getExpression() instanceof MethodInvocationTree call
                    && constructor(call) != null) {
                return call;
            }
        }
        return null;
    }

    /** {@code super} or {@code this} when the call is one of that constructor; null for any other. */
    static String constructor(MethodInvocationTree call) {
        ExpressionTree select = call.getMethodSelect();
        boolean onOuter = select instanceof MemberSelectTree outer && outer.getIdentifier().contentEquals("super");
        return onOuter ? "super" : isSelf(select) ? select.toString() : null;
    }

    static boolean isSelf(ExpressionTree tree) {
        return tree instanceof IdentifierTree name && (name.getName().contentEquals("this") || name.getName().contentEquals("super"));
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
}
