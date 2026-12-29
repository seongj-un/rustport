import java.util.ArrayDeque;
import java.util.ArrayList;
import java.util.Deque;
import java.util.HashMap;
import java.util.HashSet;
import java.util.LinkedHashSet;
import java.util.List;
import java.util.Map;
import java.util.Set;
import org.jetbrains.kotlin.ir.declarations.IrClass;
import org.jetbrains.kotlin.ir.declarations.IrValueDeclaration;
import org.jetbrains.kotlin.ir.declarations.IrValueParameter;
import org.jetbrains.kotlin.ir.declarations.IrVariable;
import org.jetbrains.kotlin.ir.expressions.IrFunctionAccessExpression;
import org.jetbrains.kotlin.ir.expressions.IrGetValue;
import org.jetbrains.kotlin.ir.expressions.IrSetValue;
import org.jetbrains.kotlin.ir.expressions.IrValueAccessExpression;
import org.jetbrains.kotlin.ir.util.IrUtilsKt;

/** What a nested class takes from around it: the object of the class it is in, and variables of a function. */
final class Nesting extends Walk {
    private record Made(Project.TypeInfo by, Project.TypeInfo made) {}

    private final Project project;
    private final Set<Project.TypeInfo> holdsOuter = new HashSet<>();
    private final Map<Project.TypeInfo, Set<IrValueDeclaration>> captures = new HashMap<>();
    /** The class whose code declares a variable or parameter. */
    private final Map<IrValueDeclaration, Project.TypeInfo> places = new HashMap<>();
    private final Set<IrValueDeclaration> set = new HashSet<>();
    private final List<Made> made = new ArrayList<>();
    /** The nearest first. */
    private final Deque<Project.TypeInfo> open = new ArrayDeque<>();

    Nesting(Project project) {
        this.project = project;
    }

    void run() {
        project.units.forEach(u -> scan(u.tree));
        // Who makes an object of a local class gives it what it takes.
        boolean more = true;
        while (more) {
            more = false;
            for (Made each : made) {
                if (each.made().depth <= each.by().depth && holdsOuter.contains(each.made())) {
                    more |= holdsOuter.add(each.by());
                }
                for (IrValueDeclaration variable : List.copyOf(captures(each.made()))) {
                    if (depth(places.get(variable)) < each.by().depth) {
                        more |= captures.computeIfAbsent(each.by(), t -> new LinkedHashSet<>()).add(variable);
                    }
                }
            }
        }
    }

    private static int depth(Project.TypeInfo place) {
        return place == null ? -1 : place.depth;
    }

    boolean holdsOuter(Project.TypeInfo type) {
        return holdsOuter.contains(type);
    }

    Set<IrValueDeclaration> captures(Project.TypeInfo type) {
        return captures.getOrDefault(type, Set.of());
    }

    /** Whether the variable gets another value after its first: all who take it see one variable. */
    boolean isSet(IrValueDeclaration variable) {
        return set.contains(variable);
    }

    @Override
    public void visitClass(IrClass tree) {
        Project.TypeInfo info = project.type(tree);
        if (info == null) {
            return;
        }
        open.push(info);
        children(tree);
        open.pop();
    }

    @Override
    public void visitVariable(IrVariable tree) {
        places.put(tree, open.peek());
        children(tree);
    }

    @Override
    public void visitValueParameter(IrValueParameter tree) {
        places.put(tree, open.peek());
        children(tree);
    }

    @Override
    public void visitGetValue(IrGetValue tree) {
        uses(tree);
    }

    @Override
    public void visitSetValue(IrSetValue tree) {
        set.add(tree.getSymbol().getOwner());
        uses(tree);
        children(tree);
    }

    private void uses(IrValueAccessExpression tree) {
        IrValueDeclaration variable = tree.getSymbol().getOwner();
        IrClass self = Code.selfOf(variable);
        if (self != null) {
            Project.TypeInfo type = project.type(self);
            if (type != null && !type.isName) {
                reaches(type);
            }
            return;
        }
        Project.TypeInfo place = places.get(variable);
        for (Project.TypeInfo type : open) {
            if (type == place) {
                break;
            }
            captures.computeIfAbsent(type, t -> new LinkedHashSet<>()).add(variable);
        }
    }

    /** The object of a class around is used. */
    private void reaches(Project.TypeInfo owner) {
        List<Project.TypeInfo> between = new ArrayList<>();
        for (Project.TypeInfo type : open) {
            if (type == owner) {
                holdsOuter.addAll(between);
                return;
            }
            between.add(type);
        }
    }

    @Override
    public void visitFunctionAccess(IrFunctionAccessExpression tree) {
        if (tree.getSymbol().getOwner() instanceof org.jetbrains.kotlin.ir.declarations.IrConstructor constructor) {
            Project.TypeInfo type = project.type(IrUtilsKt.getParentAsClass(constructor));
            if (type != null && type.isLocal()) {
                open.stream().filter(t -> t != type && t.depth >= type.depth).forEach(t -> made.add(new Made(t, type)));
            }
        }
        children(tree);
    }
}
