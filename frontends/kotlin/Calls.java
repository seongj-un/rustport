import java.util.ArrayDeque;
import java.util.ArrayList;
import java.util.Deque;
import java.util.HashMap;
import java.util.HashSet;
import java.util.IdentityHashMap;
import java.util.LinkedHashSet;
import java.util.List;
import java.util.Map;
import java.util.Set;
import javax.lang.model.element.TypeElement;
import javax.lang.model.element.VariableElement;
import org.jetbrains.kotlin.ir.IrElement;
import org.jetbrains.kotlin.ir.IrStatement;
import org.jetbrains.kotlin.ir.declarations.IrAnonymousInitializer;
import org.jetbrains.kotlin.ir.declarations.IrClass;
import org.jetbrains.kotlin.ir.declarations.IrConstructor;
import org.jetbrains.kotlin.ir.declarations.IrEnumEntry;
import org.jetbrains.kotlin.ir.declarations.IrFile;
import org.jetbrains.kotlin.ir.declarations.IrFunction;
import org.jetbrains.kotlin.ir.declarations.IrProperty;
import org.jetbrains.kotlin.ir.declarations.IrSimpleFunction;
import org.jetbrains.kotlin.ir.declarations.IrValueDeclaration;
import org.jetbrains.kotlin.ir.declarations.IrValueParameter;
import org.jetbrains.kotlin.ir.declarations.IrVariable;
import org.jetbrains.kotlin.ir.expressions.IrBlock;
import org.jetbrains.kotlin.ir.expressions.IrCall;
import org.jetbrains.kotlin.ir.expressions.IrCatch;
import org.jetbrains.kotlin.ir.expressions.IrConstructorCall;
import org.jetbrains.kotlin.ir.expressions.IrDelegatingConstructorCall;
import org.jetbrains.kotlin.ir.expressions.IrExpression;
import org.jetbrains.kotlin.ir.expressions.IrFunctionAccessExpression;
import org.jetbrains.kotlin.ir.expressions.IrFunctionExpression;
import org.jetbrains.kotlin.ir.expressions.IrGetEnumValue;
import org.jetbrains.kotlin.ir.expressions.IrGetField;
import org.jetbrains.kotlin.ir.expressions.IrGetObjectValue;
import org.jetbrains.kotlin.ir.expressions.IrGetValue;
import org.jetbrains.kotlin.ir.expressions.IrInstanceInitializerCall;
import org.jetbrains.kotlin.ir.expressions.IrRichFunctionReference;
import org.jetbrains.kotlin.ir.expressions.IrRichPropertyReference;
import org.jetbrains.kotlin.ir.expressions.IrStatementOrigin;
import org.jetbrains.kotlin.ir.expressions.IrStringConcatenation;
import org.jetbrains.kotlin.ir.expressions.IrThrow;
import org.jetbrains.kotlin.ir.expressions.IrTry;
import org.jetbrains.kotlin.ir.expressions.IrTypeOperator;
import org.jetbrains.kotlin.ir.expressions.IrTypeOperatorCall;
import org.jetbrains.kotlin.ir.types.IrType;
import org.jetbrains.kotlin.ir.util.IrUtilsKt;

/**
 * Which code runs which, and which exceptions each piece of it can end in:
 * what {@link CallGraph} follows.
 */
final class Calls extends Walk {
    private static final String LANG = "java.lang.";
    private static final int MAX_DEPTH = 8;
    private static final String TO_STRING = "java.lang.Object.toString()";
    private static final String EQUALS = "java.lang.Object.equals(Object)";
    private static final String HASH_CODE = "java.lang.Object.hashCode()";
    private static final String COMPARE_TO = "java.lang.Comparable.compareTo(Object)";
    private static final String COMPARE = "java.util.Comparator.compare(Object,Object)";
    private static final String CLOSE = "java.lang.AutoCloseable.close()";
    /** What a loop or a library runs of an object it goes over. */
    private static final List<String> ITERATES = List.of("java.lang.Iterable.iterator()", "java.util.Iterator.hasNext()",
            "java.util.Iterator.next()", "kotlin.sequences.Sequence.iterator()");
    /** The text of an exception is its message. */
    private static final List<String> SHOWS = List.of("java.lang.Throwable.getLocalizedMessage()", "java.lang.Throwable.getMessage()");
    /** What gives another look at a collection: a change of the one is a change of the other. */
    private static final Set<String> VIEWS = Set.of("keySet", "values", "entrySet", "stream", "iterator", "listIterator", "descendingIterator",
            "subList", "reversed", "headSet", "tailSet", "subSet", "descendingSet", "headMap", "tailMap", "subMap", "descendingMap",
            "descendingKeySet", "navigableKeySet", "asSequence", "asReversed", "asIterable", "withIndex");
    /** Functions that ask the given one for a single value, not while they go over the collection. */
    private static final Set<String> ONCE = Set.of("getOrPut", "getOrElse", "ifEmpty", "elementAtOrElse");
    /** Functions that fail with an IllegalArgumentException for the value itself, not for a count beside it. */
    private static final Set<String> BY_VALUE = Set.of("digitToInt", "digitToChar", "Char", "random");
    private static final Set<String> NOT_ZERO = Set.of("chunked", "windowed", "step", "nextInt", "nextLong");
    /** Functions whose last two numbers have an order. */
    private static final Set<String> RISING = Set.of("coerceIn", "nextInt", "nextLong", "fill", "copyOfRange", "concatToString");
    private static final Set<String> RADIX = Set.of("toInt", "toLong", "toIntOrNull", "toLongOrNull", "toString", "digitToIntOrNull");
    /** Types of the libraries whose objects keep functions and run them later. */
    private static final List<String> KEEPERS = List.of("kotlin.sequences.Sequence", "java.util.stream.BaseStream", "java.util.stream.Collector",
            "kotlin.Lazy", "kotlin.collections.Grouping");

    private final Project project;
    private final Types types;
    private final Flow flow;
    private final Statics statics;
    private final Throwing throwing;
    private final CallGraph graph;

    private final List<CallGraph.Unit> units = new ArrayList<>();
    private final Map<Object, CallGraph.Unit> bodies = new HashMap<>();
    private final Map<Project.TypeInfo, CallGraph.Unit> starts = new HashMap<>();
    private final Map<Project.TypeInfo, CallGraph.Unit> instances = new HashMap<>();
    /** By a method of the project, or the path of one of a library: the choice of one that stands for it. */
    private final Map<Object, CallGraph.Unit> choices = new HashMap<>();
    /** What a parameter or variable that holds a function runs. */
    private final Map<IrValueDeclaration, CallGraph.Unit> held = new HashMap<>();
    private final Map<String, CallGraph.Unit> kept = new HashMap<>();
    private final Map<Project.FieldInfo, CallGraph.Unit> lazy = new HashMap<>();
    private final Map<Project.TypeInfo, Map<String, CallGraph.Unit>> versions = new HashMap<>();
    private final Map<String, List<Project.MethodInfo>> replaced = new HashMap<>();
    private final Map<Project.FieldInfo, Named> fieldNames = new HashMap<>();
    /** Functions whose code is read where they are used. */
    private final Set<IrElement> read = java.util.Collections.newSetFromMap(new IdentityHashMap<>());

    private Unit file;
    private CallGraph.Unit current;
    private CallGraph.Handler handler;
    private Project.TypeInfo type;
    /** The collections that a loop or a call around goes over, and those the method has an iterator of. */
    private final Deque<Object> walked = new ArrayDeque<>();
    private Set<Object> iterated = new HashSet<>();

    Calls(Project project, Flow flow, Statics statics) {
        this.project = project;
        this.types = project.types;
        this.flow = flow;
        this.statics = statics;
        this.throwing = new Throwing(project);
        this.graph = new CallGraph(Named::isSubtype, named("Throwable"), named("ExceptionInInitializerError"), flow.graph);
        project.libraryOverrides.forEach((over, methods) ->
                replaced.computeIfAbsent(project.library.path(over), p -> new ArrayList<>()).addAll(methods.stream().filter(m -> !m.isAdded).toList()));
    }

    /** Reads the code; what a call can end in is known after {@link #solve}. */
    void run() {
        project.declared.forEach(this::added);
        for (Unit each : project.units) {
            file = each;
            scan(each.tree);
        }
    }

    /** The static fields that code can read before their class has set them. */
    Set<Project.FieldInfo> readEarly() {
        Set<Project.FieldInfo> early = new HashSet<>();
        for (Project.TypeInfo each : project.declared) {
            Map<VariableElement, Long> setAt = new HashMap<>();
            Map<VariableElement, Project.FieldInfo> back = new HashMap<>();
            statics.setAt(each).forEach((field, at) -> {
                setAt.put(name(field), at);
                back.put(name(field), field);
            });
            if (!setAt.isEmpty()) {
                graph.readBefore(startOf(each), setAt).forEach(f -> early.add(back.get(f)));
            }
        }
        return early;
    }

    private Named name(Project.FieldInfo field) {
        return fieldNames.computeIfAbsent(field, f -> new Named(f.owner.binaryName + "." + f.name, Set.of()));
    }

    void solve() {
        graph.solve(units);
    }

    /** What a call of exactly this method does. */
    CallGraph.Unit of(Project.MethodInfo method) {
        return body(method);
    }

    /** What a call can do that runs this method or one that overrides it. */
    CallGraph.Unit anyOf(Project.MethodInfo method) {
        return method.isOpen() ? choice(method) : body(method);
    }

    /** The static initialisation of a class. */
    CallGraph.Unit startOf(Project.TypeInfo of) {
        return starts.computeIfAbsent(of, t -> {
            CallGraph.Unit unit = unit(null);
            unit.isStart = true;
            return unit;
        });
    }

    private CallGraph.Unit unit(CallGraph.Unit around) {
        CallGraph.Unit unit = new CallGraph.Unit(around);
        units.add(unit);
        return unit;
    }

    private CallGraph.Unit body(Object method) {
        return bodies.computeIfAbsent(method, m -> unit(m instanceof Project.MethodInfo ? null : current));
    }

    private CallGraph.Unit instance(Project.TypeInfo of) {
        return instances.computeIfAbsent(of, t -> unit(null));
    }

    private Named named(String simpleName) {
        return throwing.named(simpleName.indexOf('.') < 0 ? LANG + simpleName : simpleName);
    }

    private String line(IrElement at) {
        return " (line " + file.line(at) + ")";
    }

    private void fails(IrElement at, String exception, String why) {
        fails(at, exception, why, false);
    }

    private void fails(IrElement at, String exception, String why, boolean written) {
        Named known = named(exception);
        current.makes(handler, known, written, why + " raises " + known.text() + line(at));
    }

    /** Static code has its place in the text. */
    private void at(IrElement tree) {
        if (current.isStart && tree.getStartOffset() >= 0) {
            current.at = tree.getStartOffset();
        }
    }

    // Which code a call runs.

    /** One of the methods that a call of the method can reach. */
    private CallGraph.Unit choice(Project.MethodInfo info) {
        CallGraph.Unit known = choices.get(info);
        if (known == null) {
            known = unit(null);
            choices.put(info, known);
            if (info.hasBody()) {
                known.calls(null, body(info), "calls " + info.path());
            }
            for (Project.MethodInfo other : info.overriddenBy) {
                known.calls(null, body(other), "calls " + other.path());
            }
            for (IrSimpleFunction given : info.givenByLibrary) {
                known.calls(null, choice(project.library.path(given)), "calls " + project.library.path(given));
            }
        }
        return known;
    }

    /** The same for a method of a library, with what that runs of its object. */
    private CallGraph.Unit choice(String path) {
        CallGraph.Unit known = choices.get(path);
        if (known == null) {
            known = unit(null);
            choices.put(path, known);
            for (Project.MethodInfo other : replaced.getOrDefault(path, List.of())) {
                known.calls(null, body(other), "calls " + other.path());
            }
            if (path.equals(TO_STRING)) {
                for (String run : SHOWS) {
                    known.calls(null, choice(run), "calls " + run);
                }
            }
        }
        return known;
    }

    private void calls(IrElement at, Project.MethodInfo method, boolean exact) {
        at(at);
        current.calls(handler, exact || !method.isOpen() ? body(method) : choice(method), "calls " + method.place() + line(at));
    }

    /** A class is used: its static initialisation runs if it has not. */
    private void uses(IrElement at, Project.TypeInfo used) {
        if (used == null || used == type || type == null) {
            return;
        }
        for (Project.TypeInfo each = type; each != null; each = each.superclass()) {
            if (each == used) {
                return;
            }
        }
        if (!statics.isPlain(used)) {
            at(at);
            current.starts(handler, startOf(used), "initialises " + used.name + line(at));
        }
    }

    /** A method that a library calls on values of a type, and on what they hold. */
    private void callsBack(IrElement at, IrType on, String method, int depth) {
        if (on == null) {
            // List<*>: what it holds can be of any class.
            current.calls(handler, choice(method), calling(method, at));
            return;
        }
        if (depth > MAX_DEPTH || Types.unboxed(on) != null || Types.isString(on) || Types.isUnit(on) || Types.isNothing(on)) {
            return;
        }
        IrType held = Types.bound(on);
        Project.TypeInfo info = project.type(held);
        if (info != null) {
            current.calls(handler, version(info, method), calling(method, at));
            return;
        }
        if (Types.isFunction(held)) {
            return;
        }
        if (project.isOpen(held)) {
            current.calls(handler, choice(method), calling(method, at));
        }
        Types.arguments(held).forEach(a -> callsBack(at, a, method, depth + 1));
    }

    private String calling(String method, IrElement at) {
        String name = method.substring(0, method.indexOf('('));
        return "calls " + name.substring(name.lastIndexOf('.') + 1) + line(at);
    }

    /** The versions of a method of a library that objects of a project type may have. */
    private CallGraph.Unit version(Project.TypeInfo of, String method) {
        Map<String, CallGraph.Unit> known = versions.computeIfAbsent(of, t -> new HashMap<>());
        if (known.containsKey(method)) {
            return known.get(method);
        }
        CallGraph.Unit unit = unit(null);
        known.put(method, unit);
        Set<Project.TypeInfo> related = new LinkedHashSet<>();
        above(of, related);
        below(of, related);
        versions(unit, related, method);
        if (method.equals(TO_STRING)) {
            SHOWS.forEach(m -> versions(unit, related, m));
        } else if (method.endsWith(".iterator()")) {
            // An iterator is an object of its own, which may be any of the program.
            unit.calls(null, choice(ITERATES.get(1)), "calls " + ITERATES.get(1));
            unit.calls(null, choice(ITERATES.get(2)), "calls " + ITERATES.get(2));
        }
        return unit;
    }

    private void versions(CallGraph.Unit unit, Set<Project.TypeInfo> all, String method) {
        for (Project.TypeInfo each : all) {
            for (Project.MethodInfo info : each.allMethods()) {
                if (info.overrides.stream().anyMatch(o -> !project.isProject(o) && project.library.path(o).equals(method))) {
                    unit.calls(null, body(info), "calls " + info.path());
                }
            }
        }
    }

    /** A method that a library or a loop calls on a value of the type. */
    private void runs(IrElement at, IrType on, String method) {
        IrType held = Types.bound(on);
        Project.TypeInfo info = project.type(held);
        String owner = method.substring(0, method.lastIndexOf('.', method.indexOf('(')));
        if (info != null && !info.isFile() && types.above(info.tree).contains(owner)) {
            current.calls(handler, version(info, method), calling(method, at));
        } else if (info == null && project.isOpen(held)) {
            current.calls(handler, choice(method), calling(method, at));
        }
    }

    /** What the methods do that Kotlin adds to a data class: they ask the fields. */
    private void added(Project.TypeInfo of) {
        file = of.unit;
        for (Project.MethodInfo method : of.isData() ? of.added : List.<Project.MethodInfo>of()) {
            String asked = switch (method.name) {
                case "toString" -> TO_STRING;
                case "hashCode" -> HASH_CODE;
                case "equals" -> EQUALS;
                default -> null;
            };
            if (asked != null) {
                in(body(method), () -> of.components().forEach(c -> callsBack(of.tree, c.type, asked, 0)));
            } else if (method.name.equals("copy")) {
                in(body(method), () -> of.methods.stream().filter(Project.MethodInfo::isConstructor).findFirst().ifPresent(m -> calls(of.tree, m, true)));
            }
        }
    }

    private static void above(Project.TypeInfo of, Set<Project.TypeInfo> all) {
        if (all.add(of)) {
            of.above.forEach(a -> above(a, all));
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

    // Declarations.

    /** Runs {@code code} as another piece of code. */
    private void in(CallGraph.Unit unit, Runnable code) {
        CallGraph.Unit outer = current;
        CallGraph.Handler around = handler;
        current = unit;
        handler = null;
        code.run();
        current = outer;
        handler = around;
    }

    @Override
    public void visitFile(IrFile tree) {
        type = project.file(file);
        children(tree);
        type = null;
    }

    @Override
    public void visitClass(IrClass tree) {
        Project.TypeInfo info = project.type(tree);
        if (info == null) {
            return;
        }
        Project.TypeInfo outer = type;
        type = info;
        if (info.tree == tree) {
            Project.TypeInfo above = info.superclass();
            if (above != null && !statics.isPlain(above)) {
                // Before every step of the class itself.
                startOf(info).at = -1;
                startOf(info).starts(null, startOf(above), "initialises " + above.name + line(tree));
            }
            if (info.instance != null) {
                in(startOf(info), () -> info.methods.stream().filter(Project.MethodInfo::isConstructor).forEach(m -> calls(tree, m, true)));
            }
        }
        in(null, () -> tree.getDeclarations().forEach(this::scan));
        type = outer;
    }

    private CallGraph.Unit starting(Object parent) {
        return project.isNameOnly(parent) ? startOf(type) : instance(type);
    }

    @Override
    public void visitProperty(IrProperty tree) {
        if (tree.isFakeOverride()) {
            return;
        }
        Project.FieldInfo field = project.field(tree);
        if (field != null && field.isLazy()) {
            in(starting(tree.getParent()), () -> lazy(field, tree.getBackingField().getInitializer().getExpression()));
        } else if (field != null && tree.getBackingField() != null) {
            // In class C(val f: () -> Int) too the field gets a value: what the constructor is given.
            in(starting(tree.getParent()), () -> scan(tree.getBackingField().getInitializer()));
        }
        Project.accessors(tree).stream().filter(a -> project.method(a) != null).forEach(this::scan);
    }

    /** {@code by lazy { .. }}: a read of the property runs the function. */
    private void lazy(Project.FieldInfo field, IrExpression tree) {
        IrExpression given = Code.lazy(tree);
        if (given != null) {
            lazyOf(field).calls(null, function(given), "makes the value of " + field.name + line(tree));
        }
    }

    private CallGraph.Unit lazyOf(Project.FieldInfo field) {
        return lazy.computeIfAbsent(field, f -> unit(null));
    }

    @Override
    public void visitAnonymousInitializer(IrAnonymousInitializer tree) {
        in(starting(tree.getParent()), () -> scan(tree.getBody()));
    }

    @Override
    public void visitEnumEntry(IrEnumEntry tree) {
        in(startOf(type), () -> scan(tree.getInitializerExpression()));
        scan(tree.getCorrespondingClass());
    }

    @Override
    public void visitFunction(IrFunction tree) {
        Project.MethodInfo info = project.method(tree);
        boolean isInherited = tree instanceof IrSimpleFunction function && function.isFakeOverride();
        if (isInherited || info != null && (info.isAdded || info.isAbstract())) {
            if (info != null && info.isOpen() && !isInherited) {
                choice(info);
            }
            return;
        }
        if (info != null && info.isOpen()) {
            choice(info);
        }
        if (info == null && !(tree instanceof IrSimpleFunction && current != null)) {
            return;
        }
        code(body(info != null ? info : tree), tree);
    }

    private void code(CallGraph.Unit unit, IrFunction tree) {
        in(unit, () -> {
            Set<Object> outer = iterated;
            iterated = new HashSet<>();
            meetsNull(tree);
            for (IrValueParameter param : tree.getParameters()) {
                if (param.getDefaultValue() != null && Types.isFunction(param.getType())) {
                    given(param, param.getDefaultValue().getExpression());
                } else {
                    scan(param.getDefaultValue());
                }
            }
            scan(tree.getBody());
            iterated = outer;
        });
    }

    @Override
    public void visitInstanceInitializerCall(IrInstanceInitializerCall tree) {
        if (type != null && !type.isName) {
            current.calls(null, instance(type), "sets the fields of " + type.name + line(tree));
        }
    }

    // Exceptions.

    @Override
    public void visitThrow(IrThrow tree) {
        scan(tree.getValue());
        IrClass thrown = Types.classOf(Types.bound(tree.getValue().getType()));
        if (thrown != null) {
            current.makes(handler, throwing.named(thrown), true, "throw " + nameOf(thrown) + line(tree));
        }
    }

    private String nameOf(IrClass exception) {
        Project.TypeInfo info = project.type(exception);
        return info != null ? info.name : types.name(exception);
    }

    @Override
    public void visitTry(IrTry tree) {
        CallGraph.Handler outer = handler;
        CallGraph.Handler last = tree.getFinallyExpression() != null ? new CallGraph.Handler(outer, List.of(), true) : outer;
        List<TypeElement> caught = new ArrayList<>();
        for (IrCatch each : tree.getCatches()) {
            IrClass named = Types.classOf(each.getCatchParameter().getType());
            if (named != null) {
                caught.add(throwing.named(named));
            }
        }
        handler = caught.isEmpty() ? last : new CallGraph.Handler(last, caught, false);
        scan(tree.getTryResult());
        handler = last;
        tree.getCatches().forEach(c -> scan(c.getResult()));
        handler = outer;
        scan(tree.getFinallyExpression());
    }

    private void meetsNull(IrElement tree) {
        Integer node = flow.nullAt.get(tree);
        if (node != null) {
            current.needs(handler, named("NullPointerException"), node, Graph.NONE, line(tree));
        }
        Flow.Refusal refusal = flow.refusedAt.get(tree);
        if (refusal != null) {
            current.needs(handler, named("NullPointerException"), refusal.value(), refusal.collection(), line(tree));
        }
    }

    @Override
    public void visitTypeOperator(IrTypeOperatorCall tree) {
        if (tree.getOperator() == IrTypeOperator.SAM_CONVERSION) {
            CallGraph.Unit unit = function(tree.getArgument());
            if (unit != null) {
                escapes(tree, unit, tree.getTypeOperand());
            }
            return;
        }
        scan(tree.getArgument());
        meetsNull(tree);
        if (tree.getOperator() == IrTypeOperator.CAST && flow.castMayFail.contains(tree)) {
            IrType from = tree.getArgument().getType();
            fails(tree, "ClassCastException", "a cast");
            if (Types.isNullable(from) && !Types.isNullable(tree.getTypeOperand())) {
                fails(tree, "NullPointerException", "a null");
            }
        }
    }

    @Override
    public void visitStringConcatenation(IrStringConcatenation tree) {
        for (IrExpression each : tree.getArguments()) {
            scan(each);
            callsBack(tree, each.getType(), TO_STRING, 0);
        }
    }

    // Loops.

    @Override
    public void visitBlock(IrBlock tree) {
        List<IrStatement> statements = tree.getStatements();
        boolean isLoop = tree.getOrigin() == IrStatementOrigin.Companion.getFOR_LOOP() && statements.size() == 2
                && statements.get(0) instanceof IrVariable;
        if (!isLoop) {
            children(tree);
            return;
        }
        IrExpression iterator = ((IrVariable) statements.get(0)).getInitializer();
        scan(iterator);
        Object over = iterator instanceof IrFunctionAccessExpression call && !call.getArguments().isEmpty() ? whole(call.getArguments().get(0)) : null;
        push(over);
        scan(statements.get(1));
        pop(over);
    }

    private void push(Object collection) {
        if (collection != null) {
            walked.push(collection);
        }
    }

    private void pop(Object collection) {
        if (collection != null) {
            walked.pop();
        }
    }

    /** The variable or field whose collection an expression looks at: {@code all} of {@code this.all.keys}; null for any other. */
    private Object whole(IrExpression tree) {
        IrExpression at = Code.bare(tree);
        while (at instanceof IrFunctionAccessExpression call && project.access(call) == null && !project.isProject(call.getSymbol().getOwner())
                && VIEWS.contains(project.library.name(call.getSymbol().getOwner())) && !call.getArguments().isEmpty()) {
            at = Code.bare(call.getArguments().get(0));
        }
        if (at instanceof IrGetValue read) {
            return Code.selfOf(at) == null ? read.getSymbol().getOwner() : null;
        }
        Project.Access access = at instanceof IrFunctionAccessExpression call ? project.access(call) : null;
        return access == null || access.sets() ? null : access.field();
    }

    // Functions as values.

    @Override
    public void visitFunctionExpression(IrFunctionExpression tree) {
        escapes(tree, function(tree), tree.getType());
    }

    @Override
    public void visitRichFunctionReference(IrRichFunctionReference tree) {
        escapes(tree, function(tree), tree.getType());
    }

    @Override
    public void visitRichPropertyReference(IrRichPropertyReference tree) {
        escapes(tree, function(tree), tree.getType());
    }

    /** A function that is neither called here nor given to a parameter: it can be kept, and called by anyone who has it. */
    @Override
    public void visitGetValue(IrGetValue tree) {
        if (current != null && isHeld(tree.getSymbol().getOwner())) {
            escapes(tree, held(tree.getSymbol().getOwner()), tree.getSymbol().getOwner().getType());
        }
    }

    /** Whoever calls a function of the type may run this one. */
    private void escapes(IrElement at, CallGraph.Unit unit, IrType as) {
        String because = "calls the function" + line(at);
        IrClass of = Types.classOf(as);
        IrSimpleFunction asked = of == null || Types.isFunction(as) ? null : project.functionalMethod(of);
        Project.MethodInfo info = asked == null ? null : project.method(asked);
        if (info != null) {
            choice(info).calls(null, unit, because);
            info.overrides.stream().filter(o -> !project.isProject(o)).forEach(o -> choice(project.library.path(o)).calls(null, unit, because));
        } else if (asked != null) {
            choice(project.library.path(asked)).calls(null, unit, because);
        } else {
            choice(invoked(as)).calls(null, unit, because);
        }
    }

    /** One name for the functions with as many parameters. */
    private static String invoked(IrType type) {
        return "kotlin.Function" + Math.max(0, Types.arguments(type).size() - 1) + ".invoke()";
    }

    /** What a value of a function's type runs. */
    private CallGraph.Unit function(IrExpression tree) {
        IrExpression at = Code.bare(tree);
        IrFunction written = Code.function(at);
        if (written != null) {
            CallGraph.Unit unit = body(written);
            if (read.add(written)) {
                if (at instanceof IrRichFunctionReference named) {
                    named.getBoundValues().forEach(this::scan);
                } else if (at instanceof IrRichPropertyReference named) {
                    named.getBoundValues().forEach(this::scan);
                }
                // Who gives the function to its caller is not known: its own parameters may be any.
                for (IrValueParameter param : written.getParameters()) {
                    if (Types.isFunction(param.getType())) {
                        held(param).calls(null, choice(invoked(param.getType())), "calls " + param.getName().asString());
                    }
                }
                code(unit, written);
            }
            return unit;
        }
        if (at instanceof IrGetValue named && isHeld(named.getSymbol().getOwner())) {
            return held(named.getSymbol().getOwner());
        }
        scan(tree);
        // After `x is Function0<*>` the value itself is still of any type.
        IrType type = Types.bound(Types.isFunction(tree.getType()) ? tree.getType() : at.getType());
        if (Types.isFunction(type)) {
            return choice(invoked(type));
        }
        IrClass of = Types.classOf(type);
        IrSimpleFunction asked = of == null ? null : project.functionalMethod(of);
        if (asked == null) {
            return null;
        }
        return project.method(asked) != null ? choice(project.method(asked)) : choice(project.library.path(asked));
    }

    /** A parameter of a function of the project, or a variable that has one function for good. */
    private boolean isHeld(IrValueDeclaration variable) {
        return Types.isFunction(variable.getType()) && (variable instanceof IrValueParameter || held.containsKey(variable));
    }

    private CallGraph.Unit held(IrValueDeclaration variable) {
        CallGraph.Unit known = held.get(variable);
        if (known == null) {
            known = unit(null);
            held.put(variable, known);
            Project.MethodInfo in = variable instanceof IrValueParameter param && param.getParent() instanceof IrFunction of ? project.method(of) : null;
            for (IrSimpleFunction over : in == null ? List.<IrSimpleFunction>of() : in.overrides) {
                // Who calls the method above gives it to this one.
                IrValueParameter above = over.getParameters().get(((IrValueParameter) variable).getIndexInParameters());
                known.calls(null, project.isProject(over) ? held(above) : choice(invoked(variable.getType())), "calls " + variable.getName().asString());
            }
        }
        return known;
    }

    @Override
    public void visitVariable(IrVariable tree) {
        IrExpression first = tree.getInitializer();
        if (first != null && !tree.isVar() && Types.isFunction(tree.getType())) {
            CallGraph.Unit unit = function(first);
            if (unit != null) {
                held(tree).calls(null, unit, "calls " + tree.getName().asString() + line(tree));
            }
            return;
        }
        scan(first);
    }

    // Names.

    @Override
    public void visitGetObjectValue(IrGetObjectValue tree) {
        uses(tree, project.type(tree.getSymbol().getOwner()));
    }

    @Override
    public void visitGetEnumValue(IrGetEnumValue tree) {
        uses(tree, project.type(IrUtilsKt.getParentAsClass(tree.getSymbol().getOwner())));
    }

    @Override
    public void visitGetField(IrGetField tree) {
        scan(tree.getReceiver());
        Project.FieldInfo field = project.field(tree.getSymbol().getOwner());
        if (field != null) {
            reads(tree, field);
        }
    }

    private void reads(IrElement tree, Project.FieldInfo field) {
        if (field.isStatic && field.constant() == null) {
            uses(tree, field.owner);
            at(tree);
            current.reads(name(field));
        }
        if (field.isLate()) {
            fails(tree, "kotlin.UninitializedPropertyAccessException", field.name);
        }
        if (field.isLazy()) {
            current.calls(handler, lazyOf(field), "makes the value of " + field.name + line(tree));
        }
    }

    // Calls.

    @Override
    public void visitFunctionAccess(IrFunctionAccessExpression tree) {
        if (current == null) {
            return;
        }
        IrFunction called = tree.getSymbol().getOwner();
        List<IrExpression> args = tree.getArguments();
        Project.Access access = project.access(tree);
        if (access != null) {
            args.forEach(this::scan);
            meetsNull(tree);
            if (!access.sets()) {
                reads(tree, access.field());
            } else if (access.field().isStatic) {
                uses(tree, access.field().owner);
            }
            return;
        }
        String operation = Code.intrinsic(tree);
        if (!operation.isEmpty()) {
            args.forEach(this::scan);
            meetsNull(tree);
            intrinsic(tree, operation, args);
            return;
        }
        if (project.isProject(called)) {
            project(tree, called, args);
        } else {
            library(tree, called, args);
        }
    }

    private void intrinsic(IrFunctionAccessExpression tree, String operation, List<IrExpression> args) {
        if (operation.equals("CHECK_NOT_NULL") && (Types.isNullable(args.get(0).getType()) || Types.isFlexible(args.get(0).getType()))) {
            fails(tree, "NullPointerException", "a null");
        } else if (operation.equals("EQEQ") && !Code.isNull(args.get(0)) && !Code.isNull(args.get(1))) {
            callsBack(tree, args.get(0).getType(), EQUALS, 0);
        }
    }

    private void project(IrFunctionAccessExpression tree, IrFunction called, List<IrExpression> args) {
        IrFunction target = Project.target(called);
        for (int i = 0; i < args.size(); i++) {
            IrValueParameter param = target.getParameters().get(i);
            if (args.get(i) != null && Types.isFunction(param.getType())) {
                given(param, args.get(i));
            } else {
                scan(args.get(i));
            }
        }
        meetsNull(tree);
        Project.MethodInfo info = project.method(called);
        if (info == null) {
            // A function inside of another one.
            at(tree);
            current.calls(handler, body(target), "calls " + target.getName().asString() + line(tree));
            return;
        }
        if (!(tree instanceof IrDelegatingConstructorCall)) {
            uses(tree, info.isStatic() || info.isConstructor() ? info.owner : null);
        }
        if (info.isAdded && info.name.equals("valueOf")) {
            fails(tree, "IllegalArgumentException", info.owner.name + ".valueOf");
            return;
        }
        calls(tree, info, project.isExact(tree, info));
    }

    /** Whoever calls the parameter runs the function. */
    private void given(IrValueParameter param, IrExpression function) {
        CallGraph.Unit unit = function(function);
        if (unit != null && unit != held(param)) {
            held(param).calls(null, unit, "calls " + Project.plainName(param) + line(function));
        }
    }

    private void library(IrFunctionAccessExpression tree, IrFunction called, List<IrExpression> args) {
        Library.Member member = project.library.member(tree);
        List<IrValueParameter> params = called.getParameters();
        if (Code.invokes(tree)) {
            CallGraph.Unit unit = function(args.get(0));
            args.subList(1, args.size()).forEach(this::passes);
            at(tree);
            current.calls(handler, unit, "calls a function" + line(tree));
            return;
        }
        Object over = args.isEmpty() || args.get(0) == null || !goesOver(params.get(0).getType()) || ONCE.contains(called.getName().asString()) ? null
                : whole(args.get(0));
        Map<Integer, CallGraph.Unit> functions = new HashMap<>();
        for (int i = 0; i < args.size(); i++) {
            IrExpression arg = args.get(i);
            if (arg != null && (i > 0 || params.get(0) != called.getDispatchReceiverParameter()) && isRun(params.get(i).getType())) {
                push(over);
                functions.put(i, keeper(arg.getType()) != null ? kept(arg) : function(arg));
                pop(over);
            } else {
                scan(arg);
            }
        }
        meetsNull(tree);
        if (over != null && (called.getName().asString().endsWith("terator"))) {
            iterated.add(over);
        }
        at(tree);
        array(tree, called, args);
        divides(tree, called, args);
        if (project.library.isOperator(called)) {
            args.stream().filter(a -> a != null).forEach(a -> callsBack(tree, a.getType(), TO_STRING, 0));
            return;
        }
        String shown = shown(called);
        for (Named each : throwing.checked(tree, called)) {
            current.makes(handler, each, true, shown + " raises " + each.text() + line(tree));
        }
        objects(tree, called, args);
        if (member == null) {
            // No table has the array that is made by its function: Array(n) { .. }.
            functions.values().stream().filter(f -> f != null).forEach(f -> current.calls(handler, f, "runs a function given to it" + line(tree)));
            return;
        }
        for (String each : Code.isLoop(tree) ? List.<String>of() : member.raises()) {
            boolean certain = member.is("regex") && args.stream().allMatch(a -> a == null || Code.constant(project, a) != null || Code.text(project, a) != null);
            if (!certain && !isWithin(each, member, called, args)) {
                fails(tree, each, shown, member.is("written") || !Throwing.isUnchecked(named(each)));
            }
        }
        changes(tree, member, shown, args);
        callbacks(tree, member, args);
        functions.forEach((i, function) -> given(tree, member, function, args));
        String keeps = !args.isEmpty() && args.get(0) != null ? keeper(args.get(0).getType()) : null;
        if (keeps != null && !isChain(args.get(0))) {
            current.calls(handler, keeping(keeps), "runs a stream" + line(tree));
        }
    }

    /** Whether an exception about a number, such as that of {@code take(-1)}, cannot come from the ones given here. */
    private boolean isWithin(String exception, Library.Member member, IrFunction called, List<IrExpression> args) {
        if (exception.endsWith(".ArithmeticException") && member.owner().startsWith("kotlin")) {
            return Code.constant(project, args.get(args.size() - 1)) instanceof Number by && by.longValue() != 0;
        }
        boolean isAboutNumber = exception.endsWith(".IllegalArgumentException") || exception.endsWith(".NegativeArraySizeException");
        if (!isAboutNumber || !member.owner().startsWith("kotlin.") || member.is("written") || BY_VALUE.contains(member.name())) {
            return false;
        }
        long before = Long.MIN_VALUE;
        for (int i = called.getDispatchReceiverParameter() == null && called.getParameters().size() > 1 ? 1 : 0; i < args.size(); i++) {
            String asked = Types.unboxed(called.getParameters().get(i).getType());
            if ("int".equals(asked) || "long".equals(asked)) {
                if (args.get(i) == null) {
                    before = Math.max(before, 0);
                    continue;
                }
                if (!(Code.constant(project, args.get(i)) instanceof Number number)) {
                    return false;
                }
                long value = number.longValue();
                boolean isCount = value > 0 || value == 0 && !NOT_ZERO.contains(member.name());
                // nextInt(5) starts at 0.
                boolean isRising = RISING.contains(member.name()) && (before != Long.MIN_VALUE || i < args.size() - 1);
                if (isRising ? value <= before : !isCount || RADIX.contains(member.name()) && (value < 2 || value > 36)) {
                    return false;
                }
                before = value;
            }
        }
        // None at all: the exception is about something else.
        return before != Long.MIN_VALUE;
    }

    /** An argument that nobody is known to run. */
    private void passes(IrExpression arg) {
        scan(arg);
    }

    private static String shown(IrFunction called) {
        String name = called instanceof IrConstructor ? "" : called.getName().asString();
        if (!(called.getParent() instanceof IrClass in)) {
            return name.startsWith("<get-") ? name.substring(5, name.length() - 1) : name;
        }
        String plain = name.startsWith("<") ? name.substring(5, name.length() - 1) : name;
        return called instanceof IrConstructor ? "new " + in.getName().asString() : in.getName().asString() + "." + plain;
    }

    private void array(IrFunctionAccessExpression tree, IrFunction called, List<IrExpression> args) {
        if (called.getParent() instanceof IrClass in && Types.isArray(in)) {
            String name = called.getName().asString();
            if (name.equals("get") || name.equals("set")) {
                fails(tree, "ArrayIndexOutOfBoundsException", "an index");
            } else if (called instanceof IrConstructor && !(Code.constant(project, args.get(0)) instanceof Integer size && size >= 0)) {
                fails(tree, "NegativeArraySizeException", "an array length");
            }
        }
    }

    private void divides(IrFunctionAccessExpression tree, IrFunction called, List<IrExpression> args) {
        String name = called.getName().asString();
        boolean divides = (name.equals("div") || name.equals("rem")) && project.library.isOperator(called) && Types.isWhole(tree.getType());
        Object by = divides ? Code.constant(project, args.get(1)) : null;
        if (divides && !(by instanceof Number number && number.longValue() != 0)) {
            fails(tree, "ArithmeticException", "a division");
        }
    }

    private void changes(IrFunctionAccessExpression tree, Library.Member member, String shown, List<IrExpression> args) {
        if (!member.is("changes") || args.isEmpty() || args.get(0) == null) {
            return;
        }
        Integer changed = flow.changedCollection.get(tree);
        if (changed != null && flow.graph.has(changed, Graph.FIXED)) {
            fails(tree, "UnsupportedOperationException", shown);
        }
        Object whole = whole(args.get(0));
        if (whole != null && (walked.contains(whole) || iterated.contains(whole))) {
            fails(tree, "java.util.ConcurrentModificationException", "a change in a loop over it");
        }
    }


    /** What a method of a library runs of the objects it gets: it goes over them, or closes them. */
    private void objects(IrFunctionAccessExpression tree, IrFunction called, List<IrExpression> args) {
        List<IrValueParameter> params = called.getParameters();
        for (int i = 0; i < args.size(); i++) {
            if (args.get(i) == null) {
                continue;
            }
            IrType given = args.get(i).getType();
            boolean isObject = params.get(i) == called.getDispatchReceiverParameter();
            if (isObject) {
                String path = project.library.path(Project.target(called));
                Set<String> paths = new LinkedHashSet<>(List.of(path));
                if (Project.target(called) instanceof IrSimpleFunction function) {
                    Project.overridden(function).forEach(o -> paths.add(project.library.path(o)));
                }
                boolean isFunctional = types.name(given) != null && project.functionalMethod(Types.classOf(Types.bound(given))) == Project.target(called);
                if (isFunctional && project.type(given) == null) {
                    current.calls(handler, choice(path), calling(path, tree));
                } else {
                    paths.stream().filter(replaced::containsKey).forEach(p -> runs(tree, given, p));
                }
                if (called.getName().asString().equals("forEach")) {
                    ITERATES.forEach(m -> runs(tree, given, m));
                }
            } else if (goesOver(params.get(i).getType())) {
                ITERATES.forEach(m -> runs(tree, given, m));
            }
        }
    }

    private boolean goesOver(IrType asked) {
        return Types.parameter(asked) == null && (types.isSubtype(asked, "java.lang.Iterable") || types.isSubtype(asked, "java.util.Iterator")
                || types.isSubtype(asked, "java.util.Map") || types.isSubtype(asked, "kotlin.sequences.Sequence"));
    }

    /** The program's toString, equals, hashCode and compareTo that the call runs. */
    private void callbacks(IrFunctionAccessExpression tree, Library.Member member, List<IrExpression> args) {
        List<IrType> values = new ArrayList<>();
        args.stream().filter(a -> a != null).forEach(a -> {
            boolean gives = Types.isFunction(a.getType()) && !Types.arguments(a.getType()).isEmpty();
            values.add(gives ? Types.arguments(a.getType()).get(Types.arguments(a.getType()).size() - 1) : a.getType());
        });
        values.add(tree.getType());
        List<String> run = new ArrayList<>();
        if (member.is("text")) {
            run.add(TO_STRING);
        }
        if (member.is("equals") || member.is("hash")) {
            run.add(EQUALS);
        }
        if (member.is("hash")) {
            run.add(HASH_CODE);
        }
        if (member.is("order")) {
            run.add(COMPARE_TO);
            current.calls(handler, choice(COMPARE), calling(COMPARE, tree));
        }
        run.forEach(m -> values.forEach(v -> callsBack(tree, v, m, 0)));
        if (member.is("closes")) {
            closes(tree, args.get(0).getType());
        }
    }

    private void closes(IrFunctionAccessExpression tree, IrType resource) {
        runs(tree, resource, CLOSE);
        if (types.isSubtype(resource, "java.io.Closeable") && project.type(resource) == null) {
            fails(tree, "java.io.IOException", Types.simple(types.name(resource)) + ".close", true);
        }
    }

    /** Whether a library that asks for a value of the type may run it. */
    private boolean isRun(IrType asked) {
        IrClass of = Types.classOf(asked);
        return of != null && (Types.isFunction(asked) || keeper(asked) != null || project.type(of) == null && project.functionalMethod(of) != null
                && project.library.is(types.name(of), "lazy"));
    }

    private String keeper(IrType type) {
        return KEEPERS.stream().filter(k -> types.isSubtype(type, k)).findFirst().orElse(null);
    }

    private CallGraph.Unit keeping(String type) {
        return kept.computeIfAbsent(type, t -> unit(null));
    }

    private CallGraph.Unit kept(IrExpression tree) {
        scan(tree);
        return isChain(tree) ? null : keeping(keeper(tree.getType()));
    }

    /** Whether the steps of the stream are in the expression itself, so that their functions are known. */
    private boolean isChain(IrExpression on) {
        return Code.bare(on) instanceof IrFunctionAccessExpression call && !project.isProject(call.getSymbol().getOwner());
    }

    /** The functions a call of a library gets: it runs them, or something it gives holds them. */
    private void given(IrFunctionAccessExpression tree, Library.Member member, CallGraph.Unit function, List<IrExpression> args) {
        if (function == null) {
            return;
        }
        String because = "runs a function given to it" + line(tree);
        CallGraph.Handler around = handler;
        if (member.is("closes")) {
            handler = new CallGraph.Handler(around, List.of(), true);
        } else if (member.is("catches")) {
            handler = new CallGraph.Handler(around, List.of(named("Throwable")), false);
        }
        current.calls(handler, function, because);
        handler = around;
        holds(tree.getType(), function, because);
        if (!args.isEmpty() && args.get(0) != null) {
            holds(args.get(0).getType(), function, because);
        }
    }

    private void holds(IrType holder, CallGraph.Unit function, String because) {
        String keeper = keeper(holder);
        IrClass of = Types.classOf(holder);
        if (keeper != null) {
            keeping(keeper).calls(null, function, because);
        } else if (Types.isFunction(holder)) {
            choice(invoked(holder)).calls(null, function, because);
        } else if (of != null && project.type(of) == null && project.library.is(types.name(of), "lazy") && project.functionalMethod(of) != null) {
            choice(project.library.path(project.functionalMethod(of))).calls(null, function, because);
        }
    }
}
