import java.util.HashMap;
import java.util.HashSet;
import java.util.List;
import java.util.Map;
import java.util.Set;
import org.jetbrains.kotlin.ir.IrElement;
import org.jetbrains.kotlin.ir.declarations.IrClass;
import org.jetbrains.kotlin.ir.declarations.IrConstructor;
import org.jetbrains.kotlin.ir.declarations.IrFunction;
import org.jetbrains.kotlin.ir.expressions.IrBranch;
import org.jetbrains.kotlin.ir.expressions.IrCatch;
import org.jetbrains.kotlin.ir.expressions.IrConst;
import org.jetbrains.kotlin.ir.expressions.IrDelegatingConstructorCall;
import org.jetbrains.kotlin.ir.expressions.IrExpression;
import org.jetbrains.kotlin.ir.expressions.IrFunctionAccessExpression;
import org.jetbrains.kotlin.ir.expressions.IrFunctionExpression;
import org.jetbrains.kotlin.ir.expressions.IrGetField;
import org.jetbrains.kotlin.ir.expressions.IrGetValue;
import org.jetbrains.kotlin.ir.expressions.IrInstanceInitializerCall;
import org.jetbrains.kotlin.ir.expressions.IrLoop;
import org.jetbrains.kotlin.ir.expressions.IrSetField;
import org.jetbrains.kotlin.ir.expressions.IrTry;
import org.jetbrains.kotlin.ir.expressions.IrWhen;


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
        /** Fields that every way to this place has set. */
        Set<Project.FieldInfo> sets = new HashSet<>();
        /** Fields that some way sets. */
        final Set<Project.FieldInfo> touches = new HashSet<>();
        /** Fields set after others may have looked. */
        final Set<Project.FieldInfo> late = new HashSet<>();
        /** Fields set when other code has run on the object. */
        final Set<Project.FieldInfo> after = new HashSet<>();
        /** It hands the object on: anything may have seen it from there on. */
        boolean gives;
        /** It calls a method of the object. What that one does with it counts above. */
        boolean calls;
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
        type.methods.stream().filter(Project.MethodInfo::isConstructor).forEach(m -> all.addAll(effect(m).after));
        all.removeIf(f -> f.owner != type);
        return all;
    }

    /** Whether code outside the constructors runs on the object, or can get it, before the constructor is done. */
    boolean givesOut(Project.MethodInfo constructor) {
        Effect effect = effect(constructor);
        return effect.gives || effect.calls;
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
            return type.tree != null && Code.selfOf(tree) == type.tree;
        }

        private void reads(Project.FieldInfo field) {
            if (!effect.sets.contains(field)) {
                effect.reads.add(field);
            }
        }

        private void sets(Project.FieldInfo field) {
            touches(field);
            effect.sets.add(field);
        }

        private void touches(Project.FieldInfo field) {
            if (effect.gives || effect.reads.contains(field)) {
                effect.late.add(field);
            }
            if (effect.gives || effect.calls || effect.reads.contains(field)) {
                effect.after.add(field);
            }
            effect.touches.add(field);
        }

        private void runs(Effect other) {
            other.reads.forEach(this::reads);
            other.touches.forEach(this::touches);
            effect.sets.addAll(other.sets);
            effect.gives |= other.gives;
            effect.calls |= other.calls;
        }

        /** Runs code that may not run at all: what it sets counts for the code in it only. */
        private void perhaps(Runnable code) {
            Set<Project.FieldInfo> before = new HashSet<>(effect.sets);
            code.run();
            effect.sets = before;
        }

        /** Runs one of several ways and gives what is set behind all of them so far; one that never ends adds nothing. */
        private Set<Project.FieldInfo> way(IrExpression code, Set<Project.FieldInfo> all) {
            Set<Project.FieldInfo> before = new HashSet<>(effect.sets);
            scan(code);
            Set<Project.FieldInfo> after = effect.sets;
            effect.sets = before;
            if (Types.isNothing(code.getType())) {
                return all;
            }
            if (all != null) {
                after.retainAll(all);
            }
            return after;
        }

        @Override
        public void visitWhen(IrWhen tree) {
            Set<Project.FieldInfo> all = null;
            boolean isWhole = false;
            for (IrBranch branch : tree.getBranches()) {
                scan(branch.getCondition());
                isWhole |= branch.getCondition() instanceof IrConst constant && Boolean.TRUE.equals(constant.getValue());
                all = way(branch.getResult(), all);
            }
            if (isWhole && all != null) {
                effect.sets = all;
            }
        }

        @Override
        public void visitTry(IrTry tree) {
            Set<Project.FieldInfo> all = way(tree.getTryResult(), null);
            for (IrCatch each : tree.getCatches()) {
                all = way(each.getResult(), all);
            }
            scan(tree.getFinallyExpression());
            if (all != null) {
                effect.sets.addAll(all);
            }
        }

        @Override
        public void visitLoop(IrLoop tree) {
            scan(tree.getCondition());
            perhaps(() -> scan(tree.getBody()));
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
            effect.gives |= names(code);
        }

        /** Whether the object is anywhere in the code. */
        private boolean names(IrElement code) {
            boolean[] found = {false};
            new Walk() {
                @Override
                public void visitGetValue(IrGetValue tree) {
                    found[0] |= isSelf(tree);
                }
            }.children(code);
            return found[0];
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
                    // Kotlin lets no such function give a field its first value.
                    perhaps(() -> scan(function.getFunction().getBody()));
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
            effect.calls |= self == 0 && !above;
            if (method == null || self < 0 && !above) {
                return;
            }
            runs(effect(method));
            if (!project.isExact(tree, method)) {
                method.overriddenBy.forEach(m -> runs(effect(m)));
            }
        }

        /** The first read of a {@code by lazy} runs its function, which is a method of the object when it uses that. */
        private void lazily(Project.FieldInfo field) {
            if (!field.isLazy()) {
                return;
            }
            effect.calls |= field.owner != type || names(field.initializer());
            if (field.owner == type && ran.add(field) && Code.lazy(field.initializer()) instanceof IrFunctionExpression function) {
                scan(function.getFunction().getBody());
            }
        }
    }
}
