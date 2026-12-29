import java.util.HashMap;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.Set;
import java.util.function.BooleanSupplier;
import org.jetbrains.kotlin.ir.IrElement;
import org.jetbrains.kotlin.ir.declarations.IrClass;
import org.jetbrains.kotlin.ir.declarations.IrConstructor;
import org.jetbrains.kotlin.ir.declarations.IrFunction;
import org.jetbrains.kotlin.ir.declarations.IrVariable;
import org.jetbrains.kotlin.ir.expressions.IrBranch;
import org.jetbrains.kotlin.ir.expressions.IrConst;
import org.jetbrains.kotlin.ir.expressions.IrExpression;
import org.jetbrains.kotlin.ir.expressions.IrFunctionAccessExpression;
import org.jetbrains.kotlin.ir.expressions.IrFunctionExpression;
import org.jetbrains.kotlin.ir.expressions.IrGetValue;
import org.jetbrains.kotlin.ir.expressions.IrInstanceInitializerCall;
import org.jetbrains.kotlin.ir.expressions.IrRichFunctionReference;
import org.jetbrains.kotlin.ir.expressions.IrRichPropertyReference;
import org.jetbrains.kotlin.ir.expressions.IrSetField;
import org.jetbrains.kotlin.ir.expressions.IrStringConcatenation;
import org.jetbrains.kotlin.ir.expressions.IrVararg;
import org.jetbrains.kotlin.ir.expressions.IrVarargElement;
import org.jetbrains.kotlin.ir.expressions.IrWhen;
import org.jetbrains.kotlin.ir.types.IrType;
import org.jetbrains.kotlin.ir.util.IrUtilsKt;

/**
 * The static initialisation of each class: whether it makes no difference
 * when its steps run. The JVM runs them at the first use of the class, which
 * for what a file has outside of classes is the first use of any of it.
 */
final class Statics {
    /** Words of the library tables that say a call may fail or run code of the program. */
    private static final Set<String> CALLS_BACK = Set.of("text", "equals", "hash", "order", "nonnull", "changes", "outside");

    /**
     * By their owner the functions of the libraries that only make a value,
     * or keep a function they are given. Any other one may run that function,
     * or read and write: {@code run}, {@code map}, {@code readLine}.
     */
    private static final Map<String, Set<String>> MAKE = Map.ofEntries(
            Map.entry("kotlin", Set.of("to", "lazy", "emptyArray", "arrayOf", "intArrayOf", "longArrayOf", "doubleArrayOf", "floatArrayOf", "charArrayOf",
                    "booleanArrayOf", "byteArrayOf", "shortArrayOf")),
            Map.entry("kotlin.collections", Set.of("listOf", "listOfNotNull", "emptyList", "mutableListOf", "arrayListOf", "setOf", "setOfNotNull", "emptySet",
                    "mutableSetOf", "linkedSetOf", "hashSetOf", "mapOf", "emptyMap", "mutableMapOf", "linkedMapOf", "hashMapOf")),
            Map.entry("kotlin.sequences", Set.of("sequenceOf", "emptySequence")),
            Map.entry("kotlin.random", Set.of("Random")),
            Map.entry("kotlin.text", Set.of("trimIndent", "trimMargin", "trim", "lowercase", "uppercase", "lines", "split", "toRegex")),
            Map.entry("java.util.List", Set.of("of")), Map.entry("java.util.Set", Set.of("of")), Map.entry("java.util.Map", Set.of("of", "entry")),
            Map.entry("java.util.regex.Pattern", Set.of("compile")));
    /** The same for constructors, by their class. */
    private static final Set<String> MADE = Set.of("kotlin.Pair", "kotlin.Triple", "kotlin.text.Regex", "kotlin.collections.ArrayDeque", "kotlin.ranges.IntRange",
            "kotlin.ranges.LongRange", "kotlin.ranges.CharRange", "java.lang.Object", "java.lang.StringBuilder", "java.lang.StringBuffer", "java.util.ArrayList",
            "java.util.LinkedList", "java.util.ArrayDeque", "java.util.PriorityQueue", "java.util.HashMap", "java.util.LinkedHashMap", "java.util.TreeMap",
            "java.util.HashSet", "java.util.LinkedHashSet", "java.util.TreeSet", "java.util.Random", "java.util.StringJoiner",
            "java.util.concurrent.atomic.AtomicInteger", "java.util.concurrent.atomic.AtomicLong", "java.util.concurrent.atomic.AtomicBoolean",
            "java.util.concurrent.atomic.AtomicReference");

    private record Asked(Object of, long upTo) {}

    private final Project project;
    private final Map<Project.TypeInfo, Boolean> plain = new HashMap<>();
    private final Map<Asked, Boolean> answers = new HashMap<>();
    private final Map<Project.TypeInfo, Map<Project.FieldInfo, Long>> setAt = new HashMap<>();

    Statics(Project project) {
        this.project = project;
    }

    /** The place in the text where each static field the steps set has its value: the end of the last step that sets it. */
    Map<Project.FieldInfo, Long> setAt(Project.TypeInfo type) {
        return setAt.computeIfAbsent(type, t -> {
            Map<Project.FieldInfo, Long> all = new LinkedHashMap<>();
            for (Project.Step step : t.starts) {
                if (step.field() != null) {
                    all.put(step.field(), (long) step.tree().getEndOffset());
                    continue;
                }
                new Walk() {
                    @Override
                    public void visitSetField(IrSetField tree) {
                        sets(project.field(tree.getSymbol().getOwner()), tree);
                        children(tree);
                    }

                    @Override
                    public void visitFunctionAccess(IrFunctionAccessExpression tree) {
                        Project.Access access = project.access(tree);
                        sets(access != null && access.sets() ? access.field() : null, tree);
                        children(tree);
                    }

                    private void sets(Project.FieldInfo field, IrElement at) {
                        if (field != null && field.owner == t && field.isStatic) {
                            all.merge(field, (long) at.getEndOffset(), Math::max);
                        }
                    }
                }.scan(step.code());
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
            known = type.superclass() == null || isPlain(type.superclass());
            for (Project.Step step : type.starts) {
                known = known && step.field() != null && isPlain(type, constantOf(step), step.tree().getStartOffset());
            }
            known = known && (type.instance == null || makesPlain(type));
            plain.put(type, known);
        }
        return known;
    }

    /** The only object of an object's class. */
    private boolean makesPlain(Project.TypeInfo type) {
        return type.methods.stream().filter(Project.MethodInfo::isConstructor)
                .allMatch(m -> setsPlainFields(type, Long.MIN_VALUE) && onlySets(type, m, Long.MIN_VALUE)) && isPlainAbove(type);
    }

    private static boolean isPlainAbove(Project.TypeInfo type) {
        return type.superclass() == null;
    }

    private static IrExpression constantOf(Project.Step step) {
        return step.code() instanceof org.jetbrains.kotlin.ir.expressions.IrExpressionBody body ? body.getExpression()
                : step.code() instanceof IrExpression expression ? expression : null;
    }

    /** The same for an expression; its class has set the static fields up to the place {@code upTo}. */
    private boolean isPlain(Project.TypeInfo in, IrExpression tree, long upTo) {
        IrExpression at = Code.bare(tree);
        if (at == null || at instanceof IrConst || at instanceof IrFunctionExpression || Code.constant(project, at) != null) {
            return true;
        }
        if (at instanceof IrRichFunctionReference named) {
            // What stands before the :: is made here.
            return named.getBoundValues().stream().allMatch(b -> isPlain(in, b, upTo));
        }
        if (at instanceof IrRichPropertyReference named) {
            return named.getBoundValues().stream().allMatch(b -> isPlain(in, b, upTo));
        }
        if (at instanceof IrGetValue read) {
            // A variable of an expression would have to be followed.
            return Code.selfOf(read.getSymbol().getOwner()) == null && !(read.getSymbol().getOwner() instanceof IrVariable) && !isBoxed(at.getType());
        }
        if (at instanceof IrStringConcatenation parts) {
            return parts.getArguments().stream().allMatch(p -> isPlainPart(in, p, upTo));
        }
        if (at instanceof IrVararg all) {
            for (IrVarargElement each : all.getElements()) {
                if (!(each instanceof IrExpression part) || !isPlain(in, part, upTo)) {
                    return false;
                }
            }
            return true;
        }
        if (at instanceof IrWhen choice) {
            for (IrBranch each : choice.getBranches()) {
                if (!isPlainPart(in, each.getCondition(), upTo) || !isPlain(in, each.getResult(), upTo)) {
                    return false;
                }
            }
            return true;
        }
        return at instanceof IrFunctionAccessExpression call && isPlainCall(in, call, upTo);
    }

    /** An operand: the text of an object runs its code. */
    private boolean isPlainPart(Project.TypeInfo in, IrExpression tree, long upTo) {
        IrType type = tree.getType();
        return (Types.unboxed(type) != null || Types.isString(type)) && isPlain(in, tree, upTo);
    }

    private static boolean isBoxed(IrType type) {
        return Types.unboxed(type) != null && Types.primitive(type) == null;
    }

    private boolean isPlainCall(Project.TypeInfo in, IrFunctionAccessExpression tree, long upTo) {
        Project.Access access = project.access(tree);
        if (access != null) {
            Project.FieldInfo field = access.field();
            boolean own = field.owner == in && field.isFinal() && !field.isLazy() && !isBoxed(field.type) && !access.sets();
            boolean onOwn = access.on() == null || field.isStatic || Code.selfOf(access.on()) == in.tree;
            return own && onOwn && (!field.isStatic || setAt(in).getOrDefault(field, Long.MAX_VALUE) <= upTo);
        }
        IrFunction called = tree.getSymbol().getOwner();
        if (called instanceof IrConstructor constructor && project.isProject(called)) {
            return arePlain(in, tree, upTo) && isPlainMade(in, constructor, upTo);
        }
        String operation = Code.intrinsic(tree);
        if (project.library.isOperator(called) || !operation.isEmpty()) {
            String name = called.getName().asString();
            boolean fails = name.equals("div") || name.equals("rem") || operation.equals("CHECK_NOT_NULL");
            return !fails && tree.getArguments().stream().allMatch(a -> isPlainPart(in, a, upTo));
        }
        if (project.isProject(called) || called.getDispatchReceiverParameter() != null || !arePlain(in, tree, upTo)) {
            return false;
        }
        Library.Member member = project.library.method(null, called);
        if (member == null || !(called instanceof IrConstructor ? MADE.contains(member.owner())
                : MAKE.getOrDefault(member.owner(), Set.of()).contains(member.name()))) {
            return false;
        }
        List<IrExpression> args = tree.getArguments();
        // List.of(1, 2): only a null could make it fail; Regex("a+"): only a wrong pattern.
        boolean given = args.stream().allMatch(a -> a == null || Code.constant(project, a) != null);
        boolean fine = member.is("nonnull") && given && !member.is("salted") || member.is("regex") && given && Formats.isRegex(project, args.get(0));
        return fine || member.raises().isEmpty() && CALLS_BACK.stream().noneMatch(member::is) && !project.library.is(member.owner(), "outside");
    }

    private boolean arePlain(Project.TypeInfo in, IrFunctionAccessExpression tree, long upTo) {
        return tree.getArguments().stream().allMatch(a -> isPlain(in, a, upTo));
    }

    private boolean isPlainMade(Project.TypeInfo in, IrConstructor constructor, long upTo) {
        IrClass type = IrUtilsKt.getParentAsClass(constructor);
        Project.TypeInfo made = project.type(type);
        Project.MethodInfo method = project.method(constructor);
        if (made == null || method == null || made != in && !isPlain(made) || made.superclass() != null && !made.isConstant()
                || made.isThrowable(project)) {
            return false;
        }
        // Another class has all its fields: its steps are done.
        long there = made == in ? upTo : Long.MAX_VALUE - 1;
        return setsPlainFields(made, there) && onlySets(made, method, there);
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

    /** Whether the fields start with plain values, and no other code runs for an object. */
    private boolean setsPlainFields(Project.TypeInfo made, long upTo) {
        return once(made, upTo, () -> made.makes.stream().allMatch(s -> s.field() != null && isPlain(made, constantOf(s), upTo)));
    }

    /** A constructor that does no more than to set the fields. */
    private boolean onlySets(Project.TypeInfo made, Project.MethodInfo constructor, long upTo) {
        return once(constructor, upTo, () -> {
            for (IrElement each : IrUtilsKt.getStatements(constructor.tree.getBody())) {
                boolean above = each instanceof IrFunctionAccessExpression call && call == Project.constructorCall((IrConstructor) constructor.tree)
                        && arePlain(made, call, upTo) && (project.method(call.getSymbol().getOwner()) == null
                                || onlySets(made, project.method(call.getSymbol().getOwner()), upTo));
                if (!above && !(each instanceof IrInstanceInitializerCall)) {
                    return false;
                }
            }
            return true;
        });
    }
}
