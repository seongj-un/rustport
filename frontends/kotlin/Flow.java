import java.util.ArrayList;
import java.util.Collections;
import java.util.HashMap;
import java.util.HashSet;
import java.util.IdentityHashMap;
import java.util.List;
import java.util.Map;
import java.util.Set;
import org.jetbrains.kotlin.ir.IrElement;
import org.jetbrains.kotlin.ir.IrStatement;
import org.jetbrains.kotlin.ir.declarations.IrAnonymousInitializer;
import org.jetbrains.kotlin.ir.declarations.IrClass;
import org.jetbrains.kotlin.ir.declarations.IrDeclaration;
import org.jetbrains.kotlin.ir.declarations.IrEnumEntry;
import org.jetbrains.kotlin.ir.declarations.IrFunction;
import org.jetbrains.kotlin.ir.declarations.IrLocalDelegatedProperty;
import org.jetbrains.kotlin.ir.declarations.IrProperty;
import org.jetbrains.kotlin.ir.declarations.IrSimpleFunction;
import org.jetbrains.kotlin.ir.declarations.IrTypeParameter;
import org.jetbrains.kotlin.ir.declarations.IrValueDeclaration;
import org.jetbrains.kotlin.ir.declarations.IrValueParameter;
import org.jetbrains.kotlin.ir.declarations.IrVariable;
import org.jetbrains.kotlin.ir.expressions.IrBody;
import org.jetbrains.kotlin.ir.expressions.IrBranch;
import org.jetbrains.kotlin.ir.expressions.IrBreakContinue;
import org.jetbrains.kotlin.ir.expressions.IrCatch;
import org.jetbrains.kotlin.ir.expressions.IrClassReference;
import org.jetbrains.kotlin.ir.expressions.IrConst;
import org.jetbrains.kotlin.ir.expressions.IrConstructorCall;
import org.jetbrains.kotlin.ir.expressions.IrContainerExpression;
import org.jetbrains.kotlin.ir.expressions.IrExpression;
import org.jetbrains.kotlin.ir.expressions.IrExpressionBody;
import org.jetbrains.kotlin.ir.expressions.IrFunctionAccessExpression;
import org.jetbrains.kotlin.ir.expressions.IrFunctionExpression;
import org.jetbrains.kotlin.ir.expressions.IrGetClass;
import org.jetbrains.kotlin.ir.expressions.IrGetEnumValue;
import org.jetbrains.kotlin.ir.expressions.IrGetField;
import org.jetbrains.kotlin.ir.expressions.IrGetObjectValue;
import org.jetbrains.kotlin.ir.expressions.IrGetValue;
import org.jetbrains.kotlin.ir.expressions.IrInstanceInitializerCall;
import org.jetbrains.kotlin.ir.expressions.IrLoop;
import org.jetbrains.kotlin.ir.expressions.IrReturn;
import org.jetbrains.kotlin.ir.expressions.IrRichFunctionReference;
import org.jetbrains.kotlin.ir.expressions.IrRichPropertyReference;
import org.jetbrains.kotlin.ir.expressions.IrSetField;
import org.jetbrains.kotlin.ir.expressions.IrSetValue;
import org.jetbrains.kotlin.ir.expressions.IrSpreadElement;
import org.jetbrains.kotlin.ir.expressions.IrStringConcatenation;
import org.jetbrains.kotlin.ir.expressions.IrThrow;
import org.jetbrains.kotlin.ir.expressions.IrTry;
import org.jetbrains.kotlin.ir.expressions.IrTypeOperatorCall;
import org.jetbrains.kotlin.ir.expressions.IrVararg;
import org.jetbrains.kotlin.ir.expressions.IrVarargElement;
import org.jetbrains.kotlin.ir.expressions.IrWhen;
import org.jetbrains.kotlin.ir.types.IrType;
import org.jetbrains.kotlin.ir.util.IrUtilsKt;

/**
 * Where the values of the program go. Kotlin's types say where a null can
 * be, but for what Java gives; and they say nothing of an order, a text or a
 * hash code that differs from run to run. Both follow the values here.
 */
final class Flow {
    /** The use of an order, a text or a hash code. */
    private record Sink(int mark, int node, Unit unit, int at) {}

    /** A collection in the order of its keys' hash codes. */
    private record Hashed(int keys, int collection, String name) {}

    final Shapes shapes;
    final Graph graph;
    private final Project project;
    private final Types types;
    private final Construction construction;
    private final LibraryUse uses;

    /** Where a null would end in a NullPointerException, with the node of what must not be null. */
    final Map<IrElement, Integer> nullAt = new IdentityHashMap<>();
    /** The node of the collection a call would change. */
    final Map<IrElement, Integer> changedCollection = new IdentityHashMap<>();
    /** Casts that may fail. */
    final Set<IrElement> castMayFail = Collections.newSetFromMap(new IdentityHashMap<>());
    /** Where a value goes to a collection that may refuse null, with the nodes of both. */
    record Refusal(int value, int collection) {}

    final Map<IrElement, Refusal> refusedAt = new IdentityHashMap<>();
    private final Early early;
    private final Set<Project.TypeInfo> lambdas = new HashSet<>();
    private final List<Sink> sinks = new ArrayList<>();
    private final List<Hashed> hashed = new ArrayList<>();

    private final Map<IrValueDeclaration, Shapes.Shape> declared = new HashMap<>();
    private final Map<Project.FieldInfo, Shapes.Shape> fields = new HashMap<>();
    private final Map<IrFunction, Shapes.Shape> results = new HashMap<>();
    private final Map<IrClass, Shapes.Shape> selves = new HashMap<>();
    /** The hash code of a class that computes its own. */
    private final Map<Project.TypeInfo, Integer> ownHash = new HashMap<>();
    private Unit unit;
    private Project.MethodInfo method;

    Flow(Project project, Construction construction) {
        this.project = project;
        this.types = project.types;
        this.construction = construction;
        this.shapes = new Shapes(project);
        this.graph = shapes.graph;
        this.uses = new LibraryUse(project, this);
        this.early = new Early(project);
    }

    void run() {
        project.declared.forEach(this::unifyOverrides);
        project.declared.forEach(t -> construction.readEarly(t).forEach(early::isEarly));
        for (Unit each : project.units) {
            asksToWrite.scan(each.tree);
        }
        for (Unit each : project.units) {
            unit = each;
            each.tree.getDeclarations().forEach(this::declaration);
        }
        for (Hashed each : hashed) {
            if (graph.has(each.keys(), Graph.HASH)) {
                graph.mark(each.collection(), Graph.ORDER, each.name() + " by the " + graph.why(each.keys(), Graph.HASH));
            }
        }
    }

    /** Looks for {@code all is MutableList} of a List: through a type that only gives, values are put in too. */
    private final Walk asksToWrite = new Walk() {
        @Override
        public void visitTypeOperator(IrTypeOperatorCall tree) {
            boolean isCast = switch (tree.getOperator()) {
                case CAST, SAFE_CAST, IMPLICIT_CAST -> true;
                default -> false;
            };
            if (isCast && shapes.onlyGives(tree.getArgument().getType()) && !shapes.onlyGives(tree.getTypeOperand())
                    && !Types.arguments(tree.getTypeOperand()).isEmpty()) {
                shapes.areAllWritten = true;
            }
            visitElement(tree);
        }
    };

    /** The uses that show an order, a text or a hash code that differs from run to run. */
    void report() {
        for (Sink sink : sinks) {
            if (graph.has(sink.node(), sink.mark())) {
                String what = switch (sink.mark()) {
                    case Graph.ORDER -> "order";
                    case Graph.TEXT -> "text";
                    default -> "hash code";
                };
                project.report.unsupported(sink.unit(), sink.at(),
                        what + " that differs from run to run (" + graph.why(sink.node(), sink.mark()) + ")");
            }
        }
    }

    // Null.

    /** Static fields that code sees before they have their value. */
    void readEarly(Set<Project.FieldInfo> all) {
        all.forEach(early::isEarly);
        early.show(graph);
    }

    /** Whether a function in the text becomes an object of the interface. */
    boolean isLambda(Project.TypeInfo type) {
        return lambdas.contains(type);
    }

    boolean mayBeNull(Project.FieldInfo field) {
        return field.isLate() || early.isNull(field) || mayBeNull(field.type, fields.get(field));
    }

    boolean mayBeNull(IrValueDeclaration variable) {
        return early.isNull(variable) || mayBeNull(variable.getType(), declared.get(variable));
    }

    boolean resultMayBeNull(IrFunction function) {
        return early.isNull(function) || mayBeNull(function.getReturnType(), results.get(function));
    }

    private boolean mayBeNull(IrType type, Shapes.Shape shape) {
        return Types.isNullable(type) || Types.isFlexible(type) && shape != null && graph.has(shape.node(), Graph.NULL);
    }

    // What declarations hold.

    Shapes.Shape declared(IrValueDeclaration variable) {
        return declared.computeIfAbsent(variable, v -> shapes.fresh(v.getType()));
    }

    Shapes.Shape field(Project.FieldInfo field) {
        return fields.computeIfAbsent(field, f -> shapes.fresh(f.type));
    }

    Shapes.Shape result(IrFunction function) {
        return results.computeIfAbsent(function, f -> shapes.fresh(f.getReturnType()));
    }

    private Shapes.Shape self(IrClass type) {
        Shapes.Shape known = selves.get(type);
        if (known == null) {
            known = shapes.fresh(IrUtilsKt.getDefaultType(type));
            selves.put(type, known);
            if (project.type(type) != null) {
                made(known, project.type(type));
            }
        }
        return known;
    }

    /** A method and one that overrides it get the same values, and give them to the same places. */
    private void unifyOverrides(Project.TypeInfo type) {
        for (Project.MethodInfo info : type.allMethods()) {
            for (IrSimpleFunction over : info.overrides) {
                List<IrValueParameter> own = info.tree.getParameters();
                List<IrValueParameter> above = over.getParameters();
                if (project.isProject(over)) {
                    for (int i = 0; i < Math.min(own.size(), above.size()); i++) {
                        if (own.get(i) != info.tree.getDispatchReceiverParameter()) {
                            both(declared(own.get(i)), declared(above.get(i)));
                        }
                    }
                    both(result(info.tree), result(over));
                    early.overrides(info.tree, over);
                } else if (over.getParent() instanceof IrClass in && type.tree != null) {
                    Shapes.Shape at = shapes.superOf(type.tree, types.name(in));
                    Map<IrTypeParameter, Shapes.Shape> env = at == null ? Shapes.NOTHING : shapes.env(at, in);
                    for (int i = 0; i < Math.min(own.size(), above.size()); i++) {
                        if (own.get(i) != info.tree.getDispatchReceiverParameter()) {
                            shapes.flow(shapes.fresh(above.get(i).getType(), env), declared(own.get(i)));
                        }
                    }
                    shapes.flow(result(info.tree), shapes.fresh(over.getReturnType(), env));
                }
            }
        }
    }

    private void both(Shapes.Shape one, Shapes.Shape other) {
        shapes.flow(one, other);
        shapes.flow(other, one);
    }

    // What is made.

    /** An object of a project type: whether its text and hash code are its own. */
    private void made(Shapes.Shape shape, Project.TypeInfo type) {
        String name = type.isAnonymous() ? type.name : types.erased(IrUtilsKt.getDefaultType(type.tree));
        boolean isEnum = type.isEnum() || type.isConstant();
        if (declares(type, "toString") == null && type.isData()) {
            holds(type, shape.node(), Graph.TEXT | Graph.ORDER);
        } else if (declares(type, "toString") == null && !isEnum && !type.isThrowable(project) && !type.tree.isData()) {
            graph.mark(shape.node(), Graph.TEXT, "toString of " + name);
        }
        Project.TypeInfo hash = declares(type, "hashCode");
        if (hash != null) {
            graph.edge(ownHash(hash), shape.node(), Graph.HASH);
        } else if (type.isData()) {
            holds(type, shape.node(), Graph.HASH);
        } else {
            graph.mark(shape.node(), Graph.HASH, (isEnum ? "enum " : "hashCode of ") + (type.isConstant() ? type.outer.name : name));
        }
    }

    private int ownHash(Project.TypeInfo type) {
        return ownHash.computeIfAbsent(type, t -> graph.node());
    }

    private void holds(Project.TypeInfo data, int node, int marks) {
        for (Project.FieldInfo field : data.components()) {
            Shapes.Shape shape = field(field);
            graph.edge(shape.node(), node, marks);
            int inside = graph.node();
            shapes.show(shape, inside);
            graph.edge(inside, node, marks);
        }
    }

    /** The project class that gives objects of the type this method; null when none does. */
    private static Project.TypeInfo declares(Project.TypeInfo type, String name) {
        for (Project.TypeInfo at = type; at != null; at = at.superclass()) {
            if (at.methods.stream().anyMatch(m -> m.name.equals(name) && m.parameters().isEmpty())) {
                return at;
            }
        }
        return null;
    }

    /** An object of a library: whether it has a text and a hash code of its own. */
    Shapes.Shape libraryObject(Shapes.Shape shape) {
        IrType type = shape.type() == null ? null : Types.bound(shape.type());
        IrClass of = type == null ? null : Types.classOf(type);
        if (of == null || shape.node() == Graph.NONE || project.type(of) != null) {
            return shape;
        }
        if (Types.isArray(of)) {
            return array(shape);
        }
        String name = types.name(of);
        // What a value of these types is, its type does not say.
        if (Types.parameter(shape.type()) != null || name.equals(Types.OBJECT)) {
            return shape;
        }
        if (Types.isFunction(type)) {
            graph.mark(shape.node(), Graph.TEXT, "toString of a lambda");
            graph.mark(shape.node(), Graph.HASH, "hashCode of a lambda");
            return shape;
        }
        if (!owns(of, "toString")) {
            graph.mark(shape.node(), Graph.TEXT, "toString of " + Types.simple(name));
        }
        if (!owns(of, "hashCode")) {
            graph.mark(shape.node(), Graph.HASH, "hashCode of " + Types.simple(name));
        }
        return shape;
    }

    private boolean owns(IrClass type, String method) {
        Set<String> above = types.above(type);
        if (above.contains("java.util.Collection") || above.contains("java.util.Map") || above.contains("java.util.Map.Entry")
                || above.contains("kotlin.Lazy") || above.contains("java.lang.CharSequence") || above.contains("java.lang.Number")) {
            return true;
        }
        if (method.equals("toString") && (above.contains("java.lang.Throwable") || above.contains("java.lang.Enum"))) {
            // Kotlin's own classes for these do not say so.
            return true;
        }
        if (project.library.field(types.name(type), method + "()") != null) {
            // The compiler drops what a Java interface repeats of Object: Path.toString().
            return true;
        }
        List<IrClass> queue = new ArrayList<>(List.of(type));
        for (int i = 0; i < queue.size(); i++) {
            for (IrDeclaration each : queue.get(i).getDeclarations()) {
                boolean own = each instanceof IrSimpleFunction function && !function.isFakeOverride()
                        && function.getName().asString().equals(method) && function.getParameters().size() == 1;
                if (own && !types.name(queue.get(i)).equals(Types.OBJECT)) {
                    return true;
                }
            }
            queue.addAll(Types.supertypes(queue.get(i)));
        }
        return false;
    }

    private Shapes.Shape array(Shapes.Shape shape) {
        graph.mark(shape.node(), Graph.TEXT, "toString of an array");
        graph.mark(shape.node(), Graph.HASH, "hashCode of an array");
        return shape;
    }

    // Uses.

    /** A null here ends in a NullPointerException. */
    void needs(IrElement at, IrExpression tree, Shapes.Shape shape) {
        if (tree == null) {
            return;
        }
        if (shape != null && shape.node() != Graph.NONE && Types.isFlexible(tree.getType())) {
            graph.edge(shape.node(), nullNode(at), Graph.NULL);
        } else {
            int node = graph.node();
            if (early.ends(tree, node)) {
                graph.edge(node, nullNode(at), Graph.NULL);
            }
        }
    }

    private int nullNode(IrElement at) {
        return nullAt.computeIfAbsent(at, a -> graph.node());
    }

    /** The same where Kotlin lets a null go: to Java. */
    void given(IrElement at, IrExpression tree, Shapes.Shape shape) {
        if (Types.isNullable(tree.getType())) {
            graph.mark(nullNode(at), Graph.NULL);
        } else {
            needs(at, tree, shape);
        }
    }

    /** Null is no use there, if the collection it goes to refuses it. */
    void refuses(IrElement at, IrExpression tree, Shapes.Shape shape, Shapes.Shape collection) {
        boolean isNullable = Types.isNullable(tree.getType());
        if (collection == null || collection.node() == Graph.NONE || !isNullable && !Types.isFlexible(tree.getType())) {
            return;
        }
        Refusal refusal = refusedAt.computeIfAbsent(at, a -> new Refusal(graph.node(), graph.node()));
        if (isNullable) {
            graph.mark(refusal.value(), Graph.NULL);
        } else if (shape != null) {
            graph.edge(shape.node(), refusal.value(), Graph.NULL);
        }
        graph.edge(collection.node(), refusal.collection(), Graph.REFUSES);
    }

    /** The text of the value is used, with the texts of what it holds. */
    void text(IrElement at, Shapes.Shape shape) {
        if (shape != null && (shape.node() != Graph.NONE || shape.args().length > 0)) {
            int node = graph.node();
            graph.edge(shape.node(), node, Graph.SHOWN);
            shapes.show(shape, node);
            sinks.add(new Sink(Graph.TEXT, node, unit, at.getStartOffset()));
            sinks.add(new Sink(Graph.ORDER, node, unit, at.getStartOffset()));
        }
    }

    /** The hash code itself is used, or becomes part of the one of the class around. */
    void hash(IrElement at, Shapes.Shape shape) {
        if (shape == null || shape.node() == Graph.NONE && shape.args().length == 0) {
            return;
        }
        int node = graph.node();
        graph.edge(shape.node(), node, Graph.HASH);
        shapes.show(shape, node);
        if (method != null && method.name.equals("hashCode") && method.parameters().isEmpty()) {
            graph.edge(node, ownHash(method.owner), Graph.HASH);
        } else {
            sinks.add(new Sink(Graph.HASH, node, unit, at.getStartOffset()));
        }
    }

    /** The order of the collection is used. */
    void order(IrElement at, Shapes.Shape shape) {
        if (shape != null && shape.node() != Graph.NONE) {
            sinks.add(new Sink(Graph.ORDER, shape.node(), unit, at.getStartOffset()));
        }
    }

    /** The collection is in the order of the hash codes of its keys. */
    void hashed(Shapes.Shape keys, Shapes.Shape collection, String name) {
        int node = graph.node();
        graph.edge(keys.node(), node, Graph.HASH);
        shapes.show(keys, node);
        hashed.add(new Hashed(node, collection.node(), name));
    }

    // Declarations.

    private void declaration(IrDeclaration tree) {
        if (tree instanceof IrClass type) {
            Project.MethodInfo around = method;
            method = null;
            type.getDeclarations().forEach(this::declaration);
            method = around;
        } else if (tree instanceof IrFunction function) {
            function(function);
        } else if (tree instanceof IrProperty property && !property.isFakeOverride()) {
            property(property);
        } else if (tree instanceof IrAnonymousInitializer block) {
            body(block.getBody());
        } else if (tree instanceof IrEnumEntry entry) {
            body(entry.getInitializerExpression());
            if (entry.getCorrespondingClass() != null) {
                declaration(entry.getCorrespondingClass());
            }
        }
    }

    private void property(IrProperty property) {
        Project.FieldInfo info = project.field(property);
        if (info != null && property.getBackingField().getInitializer() != null) {
            shapes.flow(value(property.getBackingField().getInitializer().getExpression()), field(info));
            early.goes(property.getBackingField().getInitializer().getExpression(), info);
        }
        for (IrSimpleFunction accessor : Project.accessors(property)) {
            if (project.method(accessor) != null) {
                function(accessor);
            }
        }
    }

    private void function(IrFunction function) {
        if (function instanceof IrSimpleFunction inherited && inherited.isFakeOverride()) {
            return;
        }
        Project.MethodInfo info = project.method(function);
        if (info != null && info.isAdded) {
            return;
        }
        Project.MethodInfo around = method;
        method = info != null ? info : method;
        for (IrValueParameter param : function.getParameters()) {
            if (param.getDefaultValue() != null) {
                shapes.flow(value(param.getDefaultValue().getExpression()), declared(param));
                early.goes(param.getDefaultValue().getExpression(), param);
            }
        }
        body(function.getBody());
        method = around;
    }

    private void body(IrBody body) {
        if (body instanceof IrExpressionBody expression) {
            value(expression.getExpression());
        } else if (body != null) {
            IrUtilsKt.getStatements(body).forEach(this::statement);
        }
    }

    private Shapes.Shape statement(IrStatement tree) {
        if (tree instanceof IrVariable variable) {
            if (variable.getInitializer() != null) {
                shapes.flow(value(variable.getInitializer()), declared(variable));
                early.goes(variable.getInitializer(), variable);
            }
            return null;
        }
        if (tree instanceof IrLocalDelegatedProperty local) {
            statement(local.getDelegate());
            function(local.getGetter());
            return null;
        }
        if (tree instanceof IrDeclaration declared) {
            declaration(declared);
            return null;
        }
        return tree instanceof IrExpression expression ? value(expression) : null;
    }

    // Expressions.

    /** The places of the value of an expression, with everything in it read. */
    Shapes.Shape value(IrExpression tree) {
        if (tree instanceof IrConst constant) {
            if (constant.getValue() != null) {
                return shapes.none(tree.getType());
            }
            Shapes.Shape none = new Shapes.Shape(tree.getType(), graph.node(), new Shapes.Shape[0]);
            graph.mark(none.node(), Graph.NULL);
            return none;
        }
        if (tree instanceof IrGetValue read) {
            IrClass self = Code.selfOf(read.getSymbol().getOwner());
            return self != null ? self(self) : declared(read.getSymbol().getOwner());
        }
        if (tree instanceof IrSetValue set) {
            shapes.flow(value(set.getValue()), declared(set.getSymbol().getOwner()));
            early.goes(set.getValue(), set.getSymbol().getOwner());
            return null;
        }
        if (tree instanceof IrGetField read) {
            value(read.getReceiver());
            Project.FieldInfo info = project.field(read.getSymbol().getOwner());
            return info != null ? field(info) : libraryObject(shapes.fresh(tree.getType()));
        }
        if (tree instanceof IrSetField set) {
            value(set.getReceiver());
            Project.FieldInfo info = project.field(set.getSymbol().getOwner());
            Shapes.Shape given = value(set.getValue());
            if (info != null) {
                shapes.flow(given, field(info));
                early.goes(set.getValue(), info);
            }
            return null;
        }
        if (tree instanceof IrFunctionAccessExpression call) {
            return call(call);
        }
        if (tree instanceof IrGetObjectValue object) {
            Project.TypeInfo type = project.type(object.getSymbol().getOwner());
            return type != null ? self(object.getSymbol().getOwner()) : shapes.none(tree.getType());
        }
        if (tree instanceof IrGetEnumValue constant) {
            Shapes.Shape shape = shapes.fresh(tree.getType());
            graph.mark(shape.node(), Graph.HASH, "enum " + types.erased(tree.getType()));
            return shape;
        }
        if (tree instanceof IrWhen choice) {
            List<Shapes.Shape> all = new ArrayList<>();
            for (IrBranch branch : choice.getBranches()) {
                value(branch.getCondition());
                all.add(value(branch.getResult()));
            }
            return shapes.join(tree.getType(), all);
        }
        if (tree instanceof IrContainerExpression block) {
            Shapes.Shape last = null;
            for (IrStatement each : block.getStatements()) {
                last = statement(each);
            }
            return last;
        }
        if (tree instanceof IrTry attempt) {
            List<Shapes.Shape> all = new ArrayList<>(List.of());
            all.add(value(attempt.getTryResult()));
            for (IrCatch each : attempt.getCatches()) {
                all.add(value(each.getResult()));
            }
            value(attempt.getFinallyExpression());
            return shapes.join(tree.getType(), all);
        }
        if (tree instanceof IrReturn end) {
            Shapes.Shape given = value(end.getValue());
            if (end.getReturnTargetSymbol().getOwner() instanceof IrFunction from) {
                shapes.flow(given, result(from));
                early.goes(end.getValue(), from);
            }
            return null;
        }
        if (tree instanceof IrThrow thrown) {
            value(thrown.getValue());
            return null;
        }
        if (tree instanceof IrLoop loop) {
            value(loop.getCondition());
            value(loop.getBody());
            return null;
        }
        if (tree instanceof IrTypeOperatorCall operation) {
            return operation(operation);
        }
        if (tree instanceof IrStringConcatenation parts) {
            parts.getArguments().forEach(p -> text(p, value(p)));
            return shapes.none(tree.getType());
        }
        if (tree instanceof IrVararg all) {
            return elements(all);
        }
        if (tree instanceof IrFunctionExpression function) {
            function(function.getFunction());
            return lambda(tree, function.getFunction());
        }
        if (tree instanceof IrRichFunctionReference named) {
            reference(named.getBoundValues(), named.getInvokeFunction());
            return lambda(tree, named.getInvokeFunction());
        }
        if (tree instanceof IrRichPropertyReference named) {
            reference(named.getBoundValues(), named.getGetterFunction());
            return lambda(tree, named.getGetterFunction());
        }
        if (tree instanceof IrGetClass of) {
            value(of.getArgument());
            return shapes.fresh(tree.getType());
        }
        boolean isKnown = tree == null || tree instanceof IrBreakContinue || tree instanceof IrInstanceInitializerCall || tree instanceof IrClassReference;
        if (!isKnown) {
            throw new IllegalStateException("no value for " + tree.getClass().getSimpleName());
        }
        return null;
    }

    private Shapes.Shape operation(IrTypeOperatorCall tree) {
        Shapes.Shape given = value(tree.getArgument());
        switch (tree.getOperator()) {
            case IMPLICIT_NOTNULL -> {
                needs(tree, tree.getArgument(), given);
                return given;
            }
            case IMPLICIT_CAST, REINTERPRET_CAST -> {
                // After `x is String` the marks of what else x can be are no longer there.
                return Shapes.isUnmarked(tree.getType()) && !Types.isFlexible(tree.getType()) ? shapes.none(tree.getType()) : narrowed(given, tree.getType());
            }
            case CAST, SAFE_CAST -> {
                if (!types.isUpcast(tree.getArgument().getType(), tree.getTypeOperand())) {
                    castMayFail.add(tree);
                }
                Shapes.Shape result = shapes.fresh(tree.getType());
                shapes.flow(given, result);
                return result;
            }
            case SAM_CONVERSION -> {
                Project.TypeInfo of = project.type(tree.getTypeOperand());
                if (of != null) {
                    lambdas.add(of);
                }
                Shapes.Shape result = libraryObject(shapes.fresh(tree.getTypeOperand()));
                converts(given, result);
                return result;
            }
            default -> {
                return shapes.none(tree.getType());
            }
        }
    }

    /** After `x is List<*>` the value has places for what it holds, which its own type need not have. */
    private Shapes.Shape narrowed(Shapes.Shape given, IrType type) {
        IrClass of = Types.classOf(Types.bound(type));
        boolean isOther = given != null && of != null && !Types.arguments(type).isEmpty()
                && (given.type() == null || Types.classOf(Types.bound(given.type())) != of);
        if (!isOther) {
            return given;
        }
        Shapes.Shape result = shapes.fresh(type);
        shapes.flow(given, result);
        return result;
    }

    /** A function becomes an object of an interface with one method. */
    private void converts(Shapes.Shape function, Shapes.Shape object) {
        IrClass of = Types.classOf(object.type());
        IrSimpleFunction asked = of == null ? null : project.functionalMethod(of);
        if (asked == null || function == null || function.args().length == 0) {
            return;
        }
        Project.MethodInfo info = project.method(asked);
        Map<IrTypeParameter, Shapes.Shape> env = asked.getParent() instanceof IrClass in ? shapes.env(object, in) : Shapes.NOTHING;
        int next = 0;
        for (IrValueParameter param : asked.getParameters()) {
            if (param != asked.getDispatchReceiverParameter() && next < function.args().length - 1) {
                shapes.flow(info != null ? declared(param) : shapes.fresh(param.getType(), env), function.args()[next++]);
            }
        }
        Shapes.Shape result = function.args()[function.args().length - 1];
        shapes.flow(result, info != null ? result(asked) : shapes.fresh(asked.getReturnType(), env));
    }

    private Shapes.Shape elements(IrVararg all) {
        Shapes.Shape array = array(shapes.fresh(all.getType()));
        for (IrVarargElement each : all.getElements()) {
            if (each instanceof IrSpreadElement spread) {
                Shapes.Shape given = value(spread.getExpression());
                if (given != null && given.args().length > 0) {
                    shapes.flow(given.element(), array.element());
                }
            } else if (each instanceof IrExpression one) {
                shapes.flow(value(one), array.element());
            }
        }
        return array;
    }

    private void reference(List<IrExpression> bound, IrFunction code) {
        for (int i = 0; i < bound.size(); i++) {
            shapes.flow(value(bound.get(i)), declared(code.getParameters().get(i)));
        }
        body(code.getBody());
    }

    /** The function as a value: what is given to it goes to its parameters. */
    private Shapes.Shape lambda(IrExpression tree, IrFunction code) {
        Shapes.Shape shape = libraryObject(shapes.fresh(tree.getType()));
        Shapes.Shape[] args = shape.args();
        // The first ones of a reference are bound already.
        int bound = code.getParameters().size() - (args.length - 1);
        for (int i = 0; i < args.length - 1 && bound + i >= 0; i++) {
            shapes.flow(args[i], declared(code.getParameters().get(bound + i)));
        }
        if (args.length > 0) {
            shapes.flow(result(code), args[args.length - 1]);
        }
        return shape;
    }

    // Calls.

    private Shapes.Shape call(IrFunctionAccessExpression tree) {
        IrFunction called = tree.getSymbol().getOwner();
        List<Shapes.Shape> args = new ArrayList<>();
        for (IrExpression each : tree.getArguments()) {
            args.add(each == null ? null : value(each));
        }
        Project.Access access = project.access(tree);
        if (access != null) {
            if (access.sets()) {
                shapes.flow(args.get(args.size() - 1), field(access.field()));
                early.goes(tree.getArguments().get(args.size() - 1), access.field());
                return null;
            }
            Shapes.Shape field = field(access.field());
            // A lazy value: what the function gives.
            return access.field().isLazy() ? libraryObject(field.args()[0]) : field;
        }
        int self = called.getDispatchReceiverParameter() == null ? -1 : 0;
        if (self == 0) {
            needs(tree, tree.getArguments().get(0), args.get(0));
        }
        String operation = Code.intrinsic(tree);
        if (operation.equals("CHECK_NOT_NULL")) {
            return args.get(0);
        }
        if (!operation.isEmpty()) {
            return shapes.none(tree.getType());
        }
        Project.MethodInfo info = project.method(called);
        if (info == null && !project.isProject(called)) {
            if (called.getName().asString().equals("plus") && project.library.isOperator(called)) {
                // "a" + b; a number has no part in this.
                text(tree, args.get(1));
            }
            return uses.call(tree, called, args);
        }
        IrFunction target = Project.target(called);
        for (int i = self + 1; i < Math.min(args.size(), target.getParameters().size()); i++) {
            shapes.flow(args.get(i), declared(target.getParameters().get(i)));
            if (Early.checks(target)) {
                needs(tree, tree.getArguments().get(i), args.get(i));
            } else {
                early.goes(tree.getArguments().get(i), target.getParameters().get(i));
            }
        }
        if (tree instanceof IrConstructorCall) {
            Shapes.Shape made = shapes.fresh(tree.getType());
            shapes.flow(self(IrUtilsKt.getParentAsClass(called)), made);
            return made;
        }
        if (info != null && info.isAdded) {
            return added(tree, info, args);
        }
        if (info != null) {
            for (IrSimpleFunction given : info.givenByLibrary) {
                Library.Member member = project.library.method(null, given);
                if (member != null && member.is("null")) {
                    graph.mark(result(target).node(), Graph.NULL);
                }
            }
        }
        // What the type arguments of the call make of the result: only its structure, the places are one for all calls.
        Shapes.Shape result = result(target);
        if (Types.parameter(target.getReturnType()) == null) {
            return result;
        }
        Shapes.Shape known = shapes.fresh(tree.getType());
        shapes.flow(result, known);
        return known;
    }

    /** What Kotlin adds to a data class or an enum. */
    private Shapes.Shape added(IrFunctionAccessExpression tree, Project.MethodInfo info, List<Shapes.Shape> args) {
        List<Project.FieldInfo> parts = info.owner.components();
        if (info.name.matches("component\\d+")) {
            return field(parts.get(Integer.parseInt(info.name.substring("component".length())) - 1));
        }
        if (info.name.equals("copy")) {
            for (int i = 1; i < args.size(); i++) {
                shapes.flow(args.get(i), field(parts.get(i - 1)));
            }
            return self(info.owner.tree);
        }
        if (info.name.equals("toString")) {
            text(tree, args.get(0));
        } else if (info.name.equals("hashCode")) {
            hash(tree, args.get(0));
        }
        Shapes.Shape shape = shapes.fresh(tree.getType());
        if (info.owner.isEnum()) {
            boolean many = shape.args().length > 0;
            graph.mark((many ? shape.args()[0] : shape).node(), Graph.HASH, "enum " + info.owner.name);
        }
        return Types.isArray(tree.getType()) ? array(shape) : shape;
    }
}
