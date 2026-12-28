import java.util.ArrayList;
import java.util.HashMap;
import java.util.HashSet;
import java.util.LinkedHashMap;
import java.util.LinkedHashSet;
import java.util.List;
import java.util.Map;
import java.util.Set;
import org.jetbrains.kotlin.descriptors.ClassKind;
import org.jetbrains.kotlin.ir.IrElement;
import org.jetbrains.kotlin.ir.declarations.IrAnonymousInitializer;
import org.jetbrains.kotlin.ir.declarations.IrClass;
import org.jetbrains.kotlin.ir.declarations.IrFile;
import org.jetbrains.kotlin.ir.declarations.IrFunction;
import org.jetbrains.kotlin.ir.declarations.IrProperty;
import org.jetbrains.kotlin.ir.declarations.IrSimpleFunction;
import org.jetbrains.kotlin.ir.expressions.IrCall;
import org.jetbrains.kotlin.ir.expressions.IrExpression;
import org.jetbrains.kotlin.ir.expressions.IrFunctionAccessExpression;
import org.jetbrains.kotlin.ir.expressions.IrFunctionExpression;
import org.jetbrains.kotlin.ir.expressions.IrSetField;
import org.jetbrains.kotlin.ir.types.IrType;

/**
 * Which objects change after they are made, and which are told apart by
 * which object they are rather than by what they hold.
 */
final class Changes extends Walk {
    /** Reasons kept for one class. */
    private static final int REASONS = 5;
    private static final int MAX_DEPTH = 8;

    /** A field set where the object is still being made. */
    private record Setting(Project.FieldInfo field, String because) {}

    private final Project project;
    private final Construction construction;
    /** Static fields that code can read before they are set: it sees them change. */
    private final Set<Project.FieldInfo> readEarly;
    /** Sets and maps of one: the JVM compares nothing to make them, and what they hold is in a set as in any other. */
    private static final Set<String> SINGLE = Set.of("kotlin.collections.setOf(Object)", "kotlin.collections.setOfNotNull(Object)",
            "kotlin.collections.mapOf(Pair)");
    /** What the functions of Kotlin's library go over. */
    private static final Set<String> GONE_OVER = Set.of("java.lang.Iterable", "kotlin.sequences.Sequence");

    private final Map<Project.TypeInfo, Set<String>> changed = new LinkedHashMap<>();
    private final Map<Project.TypeInfo, List<Setting>> made = new LinkedHashMap<>();
    private final Set<Project.FieldInfo> mutated = new HashSet<>();
    private final Set<Project.MethodInfo> setsOwn = new HashSet<>();
    /** For a method, those that change their object when it does: they call it on theirs, or it overrides them. */
    private final Map<Project.MethodInfo, List<Project.MethodInfo>> follow = new HashMap<>();
    private final Set<Project.TypeInfo> compared = new HashSet<>();
    private boolean allCompared;
    private final Set<Project.TypeInfo> equalled = new HashSet<>();
    private boolean allEqualled;

    private Unit unit;
    private Project.TypeInfo type;
    private Project.MethodInfo method;
    /** Whether the code makes the object (or the class, for static code) and nothing has run yet. */
    private boolean making;
    private boolean isStatic;

    Changes(Project project, Construction construction, Set<Project.FieldInfo> readEarly) {
        this.project = project;
        this.construction = construction;
        this.readEarly = readEarly;
    }

    void run() {
        for (Unit each : project.units) {
            unit = each;
            scan(each.tree);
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
    boolean isMutated(Project.FieldInfo field) {
        return mutated.contains(field);
    }

    boolean setsOwnField(Project.MethodInfo of) {
        return setsOwn.contains(of);
    }

    /** Whether the program can tell two objects of the type with the same fields apart. */
    boolean hasIdentity(Project.TypeInfo of) {
        if (of.isEnum() || of.isConstant() || of.isName) {
            return false;
        }
        boolean own = of.isData();
        for (Project.TypeInfo at = of; at != null && !own; at = at.superclass()) {
            own = at.methods.stream().anyMatch(m -> m.name.equals("equals") && m.parameters().size() == 1
                    && m.overrides.stream().anyMatch(o -> !project.isProject(o)));
        }
        return allCompared || compared.contains(of) || !own && (allEqualled || equalled.contains(of));
    }

    private void followCalls() {
        for (Project.TypeInfo each : project.declared) {
            for (Project.MethodInfo over : each.methods) {
                for (IrSimpleFunction one : over.overrides) {
                    if (project.method(one) != null) {
                        follows(project.method(one), over);
                    }
                }
            }
        }
        List<Project.MethodInfo> queue = new ArrayList<>(setsOwn);
        for (int i = 0; i < queue.size(); i++) {
            for (Project.MethodInfo next : follow.getOrDefault(queue.get(i), List.of())) {
                if (setsOwn.add(next)) {
                    queue.add(next);
                }
            }
        }
    }

    private void follows(Project.MethodInfo one, Project.MethodInfo other) {
        follow.computeIfAbsent(other, m -> new ArrayList<>()).add(one);
    }

    /** Fields set while the object is made count when the object was given out before. */
    private void settle(Project.TypeInfo of) {
        Set<Project.FieldInfo> late = construction.setLate(of);
        if (late.isEmpty()) {
            return;
        }
        for (Setting each : made.getOrDefault(of, List.of())) {
            if (late.contains(each.field())) {
                changes(of, each.because());
            }
        }
        for (Project.FieldInfo field : of.ownFields()) {
            // By its initialiser, or by a parameter of the constructor.
            if (late.contains(field) && mutated.add(field) && changed.getOrDefault(of, Set.of()).isEmpty()) {
                changes(of, "sets " + field.name + " in " + of.name + ".new (line " + of.unit.line(of.unit.start(of.tree)) + ")");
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
            Set<Project.TypeInfo> all = new LinkedHashSet<>();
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

    // Declarations.

    @Override
    public void visitFile(IrFile tree) {
        in(project.file(unit), () -> children(tree));
    }

    @Override
    public void visitClass(IrClass tree) {
        in(project.type(tree), () -> children(tree));
    }

    private void in(Project.TypeInfo info, Runnable code) {
        Project.TypeInfo outer = type;
        Project.MethodInfo around = method;
        boolean wasMaking = making;
        boolean wasStatic = isStatic;
        type = info;
        method = null;
        making = true;
        isStatic = info != null && info.isName;
        code.run();
        type = outer;
        method = around;
        making = wasMaking;
        isStatic = wasStatic;
    }

    @Override
    public void visitProperty(IrProperty tree) {
        boolean before = isStatic;
        Project.FieldInfo field = project.field(tree);
        isStatic = field != null && field.isStatic;
        scan(tree.getBackingField());
        isStatic = before;
        Project.accessors(tree).forEach(this::scan);
    }

    @Override
    public void visitAnonymousInitializer(IrAnonymousInitializer tree) {
        boolean before = isStatic;
        isStatic = project.isNameOnly(tree.getParent());
        children(tree);
        isStatic = before;
    }

    @Override
    public void visitFunction(IrFunction tree) {
        Project.MethodInfo info = project.method(tree);
        if (info == null && tree instanceof IrSimpleFunction accessor && accessor.getCorrespondingPropertySymbol() != null) {
            // Who calls one that is only its field sets the field.
            return;
        }
        if (info == null) {
            // A local function runs when something calls it.
            later(tree);
            return;
        }
        if (info.isAdded) {
            return;
        }
        Project.MethodInfo around = method;
        boolean before = making;
        boolean wasStatic = isStatic;
        method = info;
        making = info.isConstructor();
        isStatic = false;
        children(tree);
        method = around;
        making = before;
        isStatic = wasStatic;
    }

    @Override
    public void visitFunctionExpression(IrFunctionExpression tree) {
        later(tree.getFunction());
    }

    private void later(IrFunction code) {
        boolean before = making;
        making = false;
        children(code);
        making = before;
    }

    // Settings.

    @Override
    public void visitSetField(IrSetField tree) {
        Project.FieldInfo field = project.field(tree.getSymbol().getOwner());
        if (field != null) {
            sets(tree, field, tree.getReceiver());
        }
        children(tree);
    }

    private void sets(IrElement at, Project.FieldInfo field, IrExpression on) {
        if (field.isStatic) {
            if (!(making && isStatic && field.owner == type)) {
                mutated.add(field);
            }
            return;
        }
        boolean own = Code.selfOf(on) != null && type != null && Code.selfOf(on) == type.tree;
        String place = method == null ? type.name : method.place();
        String because = "sets " + field.name + " in " + place + " (line " + unit.line(at) + ")";
        if (making && !isStatic && own && field.owner == type) {
            made.computeIfAbsent(field.owner, t -> new ArrayList<>()).add(new Setting(field, because));
            return;
        }
        if (method != null && own) {
            setsOwn.add(method);
        }
        mutated.add(field);
        changes(field.owner, because);
    }

    // Calls and identity.

    @Override
    public void visitFunctionAccess(IrFunctionAccessExpression tree) {
        IrFunction called = tree.getSymbol().getOwner();
        List<IrExpression> args = tree.getArguments();
        // Code that a function of the library runs in place sets what it sets there.
        for (int i = 0; i < args.size(); i++) {
            if (Code.runsInPlace(called, i) && !project.isProject(called) && Code.lambda(args.get(i)) != null) {
                scan(Code.lambda(args.get(i)).getFunction().getBody());
            } else {
                scan(args.get(i));
            }
        }
        Project.Access access = project.access(tree);
        if (access != null) {
            if (access.sets()) {
                sets(tree, access.field(), access.on());
            }
            return;
        }
        String operation = Code.intrinsic(tree);
        if (operation.equals("EQEQEQ")) {
            same(args.get(0), args.get(1));
        } else if (operation.equals("EQEQ") && !isValue(args.get(0)) && !isValue(args.get(1))) {
            equalled(args.get(0).getType(), 0);
            equalled(args.get(1).getType(), 0);
        }
        if (!operation.isEmpty()) {
            return;
        }
        Project.MethodInfo info = project.method(called);
        boolean onSelf = called.getDispatchReceiverParameter() != null && Code.selfOf(args.get(0)) != null && type != null
                && Code.selfOf(args.get(0)) == type.tree;
        if (info != null) {
            if (method != null && onSelf) {
                follows(method, info);
            }
            if (info.isAdded && info.owner.isData() && (info.name.equals("equals") || info.name.equals("hashCode"))) {
                equalled(args.get(0).getType(), 0);
            }
            return;
        }
        if (tree instanceof IrCall plain && plain.getSuperQualifierSymbol() != null) {
            if (called.getName().asString().equals("equals") || called.getName().asString().equals("hashCode")) {
                // The one of Any, whatever the class has for itself.
                compared.add(type);
            }
            return;
        }
        Library.Member member = project.library.member(tree);
        if (member != null && (member.is("equals") || member.is("hash") || SINGLE.contains(member.path()))) {
            comparedBy(tree).forEach(t -> equalled(t, 0));
        }
    }

    /** One that no object of the program without an {@code equals} is equal to: a null, a number, a text. */
    private static boolean isValue(IrExpression tree) {
        IrClass of = Types.classOf(tree.getType());
        return Code.isNull(tree) || Types.unboxed(tree.getType()) != null || Types.isString(tree.getType())
                || of != null && of.getKind() == ClassKind.ENUM_CLASS;
    }

    /** What the library compares: what the collections hold, the keys of the maps, or the values themselves. */
    private List<IrType> comparedBy(IrFunctionAccessExpression tree) {
        Library.Member member = project.library.member(tree);
        List<IrType> all = new ArrayList<>();
        List<IrType> given = new ArrayList<>();
        tree.getArguments().stream().filter(a -> a != null).forEach(a -> given.add(a.getType()));
        // The keys of what it makes, of what it fills, or of what it looks into.
        IrType on = isKeyed(tree.getType()) ? tree.getType() : member.is("into") ? given.get(1) : given.isEmpty() ? null : given.get(0);
        if (on != null && member.is("changes") && !member.is("equals") && project.types.isSubtype(on, "java.util.List")) {
            // Only a set compares what it is given.
            return List.of();
        }
        if (on != null && isMap(on) && !member.name().equals("containsValue")) {
            all.add(Types.arguments(on).get(0));
            return all;
        }
        if (on != null && isKeyed(on)) {
            return List.of(on);
        }
        given.add(tree.getType());
        for (IrType each : given) {
            List<IrType> held = Types.arguments(each);
            if (Types.isFunction(each) && !held.isEmpty()) {
                all.add(held.get(held.size() - 1));
            } else if ((each == given.get(0) || each == tree.getType()) && isOver(member, each) && !held.isEmpty()) {
                // What comes out of it is compared, not itself: it can be of a class of the program.
                all.addAll(held);
            } else {
                all.add(each);
            }
        }
        return all;
    }

    private boolean isOver(Library.Member member, IrType type) {
        String name = project.types.name(type);
        return name != null && GONE_OVER.contains(name) && member.path().startsWith("kotlin.");
    }

    private boolean isKeyed(IrType type) {
        return project.types.isSubtype(type, "java.util.Set") || isMap(type);
    }

    private boolean isMap(IrType type) {
        return project.types.isSubtype(type, "java.util.Map") && Types.arguments(type).size() == 2;
    }

    private void same(IrExpression left, IrExpression right) {
        if (Code.isNull(left) || Code.isNull(right) || Types.unboxed(left.getType()) != null || Types.unboxed(right.getType()) != null) {
            return;
        }
        Project.TypeInfo a = project.type(left.getType());
        Project.TypeInfo b = project.type(right.getType());
        if (a != null) {
            compared.add(a);
        }
        if (b != null) {
            compared.add(b);
        }
        allCompared |= a == null && b == null && !Types.isArray(left.getType()) && !Types.isArray(right.getType());
    }

    private void equalled(IrType of, int depth) {
        if (of == null) {
            // A *: it can be any of them.
            allEqualled = true;
            return;
        }
        if (depth > MAX_DEPTH || Types.unboxed(of) != null || Types.isString(of) || Types.isNothing(of)) {
            return;
        }
        IrType at = Types.bound(of);
        Project.TypeInfo info = project.type(at);
        if (info != null) {
            if (equalled.add(info) && info.isData()) {
                info.components().forEach(c -> equalled(c.type, 0));
            }
            return;
        }
        String name = project.types.name(at);
        // A T can be any of them.
        allEqualled |= name != null && (name.equals(Types.OBJECT) || project.library.is(name, "implement") || project.library.is(name, "extend"));
        Types.arguments(at).forEach(a -> equalled(a, depth + 1));
    }
}
