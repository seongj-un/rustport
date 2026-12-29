import java.util.ArrayList;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import org.jetbrains.kotlin.descriptors.DescriptorVisibilities;
import org.jetbrains.kotlin.ir.IrStatement;
import org.jetbrains.kotlin.ir.declarations.IrFunction;
import org.jetbrains.kotlin.ir.expressions.IrBranch;
import org.jetbrains.kotlin.ir.expressions.IrCatch;
import org.jetbrains.kotlin.ir.expressions.IrContainerExpression;
import org.jetbrains.kotlin.ir.expressions.IrExpression;
import org.jetbrains.kotlin.ir.expressions.IrFunctionAccessExpression;
import org.jetbrains.kotlin.ir.expressions.IrGetField;
import org.jetbrains.kotlin.ir.expressions.IrGetValue;
import org.jetbrains.kotlin.ir.expressions.IrTry;
import org.jetbrains.kotlin.ir.expressions.IrWhen;
import org.jetbrains.kotlin.ir.types.IrType;

/**
 * The values that are null although their type has no null: of a property
 * read before its initialiser has run. They go on through variables, results
 * and other properties, up to where a null is noticed.
 */
final class Early {
    /** Where the value of a place ends in a NullPointerException when it is null, and the node that stands for that. */
    private record Use(int from, int node) {}

    private final Project project;
    private final Graph graph = new Graph();
    /** By a property, a variable, or a function for its result. */
    private final Map<Object, Integer> places = new HashMap<>();
    private final List<Use> uses = new ArrayList<>();

    Early(Project project) {
        this.project = project;
    }

    private int node(Object place) {
        return places.computeIfAbsent(place, p -> graph.node());
    }

    /** The value of the expression becomes that of the place. */
    void goes(IrExpression from, Object to) {
        from(from).forEach(f -> graph.edge(node(f), node(to)));
    }

    /** A method and one that overrides it. */
    void overrides(Object one, Object other) {
        graph.edge(node(one), node(other));
    }

    /** A null of the expression is noticed; {@code node}: of another graph, gets a null then. */
    boolean ends(IrExpression from, int node) {
        List<Object> all = from(from);
        all.forEach(f -> uses.add(new Use(node(f), node)));
        return !all.isEmpty();
    }

    /** Functions others can call check their arguments when they start. */
    static boolean checks(IrFunction function) {
        return !Project.isPrivate(function.getVisibility()) && function.getVisibility() != DescriptorVisibilities.LOCAL;
    }

    void isEarly(Project.FieldInfo field) {
        if (Types.primitive(field.type) == null) {
            graph.mark(node(field), Graph.NULL);
        }
    }

    boolean isNull(Object place) {
        return places.containsKey(place) && graph.has(places.get(place), Graph.NULL);
    }

    /** Marks the ends a null comes to. */
    void show(Graph to) {
        uses.stream().filter(u -> graph.has(u.from(), Graph.NULL)).forEach(u -> to.mark(u.node(), Graph.NULL));
    }

    /** The places the value may come from as it is. */
    private List<Object> from(IrExpression tree) {
        List<Object> all = new ArrayList<>();
        from(tree, all);
        return all;
    }

    private void from(IrExpression given, List<Object> all) {
        IrExpression tree = given == null ? null : Code.bare(given);
        IrType type = tree == null ? null : tree.getType();
        if (type == null || Types.isNullable(type) || Types.isFlexible(type) || Types.primitive(type) != null) {
            // One with a null is looked at before it goes where there is none.
            return;
        }
        if (tree instanceof IrGetValue read) {
            if (Code.selfOf(read.getSymbol().getOwner()) == null) {
                all.add(read.getSymbol().getOwner());
            }
        } else if (tree instanceof IrGetField read) {
            if (project.field(read.getSymbol().getOwner()) != null) {
                all.add(project.field(read.getSymbol().getOwner()));
            }
        } else if (tree instanceof IrFunctionAccessExpression call) {
            Project.Access access = project.access(call);
            if (access != null && !access.field().isLate() && !access.field().isLazy()) {
                all.add(access.field());
            } else if (access == null && project.isProject(call.getSymbol().getOwner())) {
                all.add(Project.target(call.getSymbol().getOwner()));
            }
        } else if (tree instanceof IrWhen choice) {
            for (IrBranch each : choice.getBranches()) {
                from(each.getResult(), all);
            }
        } else if (tree instanceof IrTry attempt) {
            from(attempt.getTryResult(), all);
            for (IrCatch each : attempt.getCatches()) {
                from(each.getResult(), all);
            }
        } else if (tree instanceof IrContainerExpression block && !block.getStatements().isEmpty()) {
            IrStatement last = block.getStatements().get(block.getStatements().size() - 1);
            from(last instanceof IrExpression end ? end : null, all);
        }
    }
}
