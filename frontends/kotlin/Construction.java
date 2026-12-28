import java.util.HashMap;
import java.util.HashSet;
import java.util.List;
import java.util.Map;
import java.util.Set;
import org.jetbrains.kotlin.ir.IrElement;
import org.jetbrains.kotlin.ir.declarations.IrClass;
import org.jetbrains.kotlin.ir.declarations.IrConstructor;
import org.jetbrains.kotlin.ir.declarations.IrFunction;
import org.jetbrains.kotlin.ir.expressions.IrDelegatingConstructorCall;
import org.jetbrains.kotlin.ir.expressions.IrExpression;
import org.jetbrains.kotlin.ir.expressions.IrFunctionAccessExpression;
import org.jetbrains.kotlin.ir.expressions.IrFunctionExpression;
import org.jetbrains.kotlin.ir.expressions.IrGetField;
import org.jetbrains.kotlin.ir.expressions.IrGetValue;
import org.jetbrains.kotlin.ir.expressions.IrInstanceInitializerCall;
import org.jetbrains.kotlin.ir.expressions.IrSetField;

/**
 * What happens while an object is made: which constructors give the object
 * out before it is done, which fields have their value whenever code reads
 * them, and which are set when other code may have seen the object.
 */
final class Construction {
    /** What code does with the object it runs on. */
    private static final class Effect {
        /** Fields it reads without having set them. */
        final Set<Project.FieldInfo> reads = new HashSet<>();
        final Set<Project.FieldInfo> sets = new HashSet<>();
        /** Fields set after others may have looked. */
        final Set<Project.FieldInfo> late = new HashSet<>();
        boolean gives;
    }

    private final Project project;
    private final Map<Project.MethodInfo, Effect> methods = new HashMap<>();

    Construction(Project project) {
        this.project = project;
    }

    /** The fields that code may read before they have their value: null, or 0. */
    Set<Project.FieldInfo> readEarly(Project.TypeInfo type) {
        Set<Project.FieldInfo> all = new HashSet<>();
        for (Project.MethodInfo each : type.methods) {
            if (each.isConstructor()) {
                Effect effect = effect(each);
                all.addAll(effect.reads);
                all.addAll(effect.late);
            }
        }
        all.removeIf(f -> f.owner != type || f.isStatic);
        return all;
    }

    /** The fields that get a value when code outside the constructors may have read them before. */
    Set<Project.FieldInfo> setLate(Project.TypeInfo type) {
        Set<Project.FieldInfo> all = new HashSet<>();
        type.methods.stream().filter(Project.MethodInfo::isConstructor).forEach(m -> all.addAll(effect(m).late));
        all.removeIf(f -> f.owner != type);
        return all;
    }

    /** Whether code outside the constructors can get the object before the constructor is done. */
    boolean givesOut(Project.MethodInfo constructor) {
        return effect(constructor).gives;
    }

    private Effect effect(Project.MethodInfo method) {
        Effect known = methods.get(method);
        if (known == null) {
            known = new Effect();
            // One that calls itself adds nothing.
            methods.put(method, known);
            new Run(method.owner, known).run(method.tree);
        }
        return known;
    }

    private final class Run extends Walk {
        private final Project.TypeInfo type;
        private final Effect effect;
        private final Set<Project.FieldInfo> ran = new HashSet<>();

        Run(Project.TypeInfo type, Effect effect) {
            this.type = type;
            this.effect = effect;
        }

        void run(IrFunction function) {
            scan(function.getBody());
        }

        private boolean isSelf(IrExpression tree) {
            return tree instanceof IrGetValue read && Code.selfOf(read.getSymbol().getOwner()) == type.tree && type.tree != null;
        }

        private void reads(Project.FieldInfo field) {
            if (!effect.sets.contains(field)) {
                effect.reads.add(field);
            }
        }

        private void sets(Project.FieldInfo field) {
            if (effect.gives || effect.reads.contains(field)) {
                effect.late.add(field);
            }
            effect.sets.add(field);
        }

        private void runs(Effect other) {
            other.reads.forEach(this::reads);
            other.sets.forEach(this::sets);
            effect.gives |= other.gives;
        }

        @Override
        public void visitGetValue(IrGetValue tree) {
            effect.gives |= isSelf(tree);
        }

        @Override
        public void visitClass(IrClass tree) {
            uses(tree);
        }

        @Override
        public void visitFunctionExpression(IrFunctionExpression tree) {
            uses(tree);
        }

        /** Code that runs later, or somewhere else: with the object in it, it is given out. */
        private void uses(IrElement code) {
            Walk finder = new Walk() {
                @Override
                public void visitGetValue(IrGetValue tree) {
                    effect.gives |= isSelf(tree);
                }
            };
            finder.children(code);
        }

        @Override
        public void visitInstanceInitializerCall(IrInstanceInitializerCall tree) {
            type.fields.stream().filter(f -> f.isParameter && !f.isStatic).forEach(this::sets);
            for (Project.Step step : type.makes) {
                if (step.field() == null || !step.field().isLazy()) {
                    scan(step.code());
                }
                if (step.field() != null) {
                    sets(step.field());
                }
            }
        }

        @Override
        public void visitGetField(IrGetField tree) {
            Project.FieldInfo field = project.field(tree.getSymbol().getOwner());
            if (field != null && isSelf(tree.getReceiver())) {
                reads(field);
            } else {
                scan(tree.getReceiver());
            }
        }

        @Override
        public void visitSetField(IrSetField tree) {
            scan(tree.getValue());
            Project.FieldInfo field = project.field(tree.getSymbol().getOwner());
            if (field != null && isSelf(tree.getReceiver())) {
                sets(field);
            } else {
                scan(tree.getReceiver());
            }
        }

        @Override
        public void visitFunctionAccess(IrFunctionAccessExpression tree) {
            IrFunction called = tree.getSymbol().getOwner();
            int self = called.getDispatchReceiverParameter() == null || tree.getArguments().isEmpty() || !isSelf(tree.getArguments().get(0)) ? -1 : 0;
            Project.Access access = project.access(tree);
            List<IrExpression> args = tree.getArguments();
            for (int i = self + 1; i < args.size(); i++) {
                if (Code.runsInPlace(called, i) && args.get(i) instanceof IrFunctionExpression function) {
                    scan(function.getFunction().getBody());
                } else {
                    scan(args.get(i));
                }
            }
            if (access != null && self == 0) {
                if (access.sets()) {
                    sets(access.field());
                } else {
                    reads(access.field());
                    lazily(access.field());
                }
                return;
            }
            if (called instanceof IrConstructor && self == 0 && !(tree instanceof IrDelegatingConstructorCall)) {
                // An object of an inner class holds this one.
                effect.gives = true;
                return;
            }
            Project.MethodInfo method = project.method(called);
            boolean above = tree instanceof IrDelegatingConstructorCall && called instanceof IrConstructor;
            if (method == null || self < 0 && !above) {
                return;
            }
            runs(effect(method));
            if (!project.isExact(tree, method)) {
                method.overriddenBy.forEach(m -> runs(effect(m)));
            }
        }

        /** The first read of a {@code by lazy} runs its function. */
        private void lazily(Project.FieldInfo field) {
            if (field.isLazy() && field.owner == type && ran.add(field) && Code.lazy(field.initializer()) instanceof IrFunctionExpression function) {
                scan(function.getFunction().getBody());
            }
        }
    }
}
