import java.util.ArrayList;
import java.util.Comparator;
import java.util.HashSet;
import java.util.List;
import java.util.Map;
import java.util.Optional;
import java.util.Set;
import java.util.TreeMap;
import java.util.TreeSet;
import org.jetbrains.kotlin.descriptors.ClassKind;
import org.jetbrains.kotlin.descriptors.Modality;
import org.jetbrains.kotlin.ir.IrElement;
import org.jetbrains.kotlin.ir.declarations.IrAnnotationContainer;
import org.jetbrains.kotlin.ir.declarations.IrAnonymousInitializer;
import org.jetbrains.kotlin.ir.declarations.IrClass;
import org.jetbrains.kotlin.ir.declarations.IrDeclaration;
import org.jetbrains.kotlin.ir.declarations.IrDeclarationOrigin;
import org.jetbrains.kotlin.ir.declarations.IrEnumEntry;
import org.jetbrains.kotlin.ir.declarations.IrField;
import org.jetbrains.kotlin.ir.declarations.IrFile;
import org.jetbrains.kotlin.ir.declarations.IrFunction;
import org.jetbrains.kotlin.ir.declarations.IrLocalDelegatedProperty;
import org.jetbrains.kotlin.ir.declarations.IrParameterKind;
import org.jetbrains.kotlin.ir.declarations.IrProperty;
import org.jetbrains.kotlin.ir.declarations.IrSimpleFunction;
import org.jetbrains.kotlin.ir.declarations.IrTypeAlias;
import org.jetbrains.kotlin.ir.declarations.IrTypeParameter;
import org.jetbrains.kotlin.ir.declarations.IrValueParameter;
import org.jetbrains.kotlin.ir.declarations.IrVariable;
import org.jetbrains.kotlin.ir.expressions.IrAnnotation;
import org.jetbrains.kotlin.ir.expressions.IrBody;
import org.jetbrains.kotlin.ir.expressions.IrBranch;
import org.jetbrains.kotlin.ir.expressions.IrBreakContinue;
import org.jetbrains.kotlin.ir.expressions.IrCall;
import org.jetbrains.kotlin.ir.expressions.IrCatch;
import org.jetbrains.kotlin.ir.expressions.IrClassReference;
import org.jetbrains.kotlin.ir.expressions.IrConst;
import org.jetbrains.kotlin.ir.expressions.IrContainerExpression;
import org.jetbrains.kotlin.ir.expressions.IrDelegatingConstructorCall;
import org.jetbrains.kotlin.ir.expressions.IrEnumConstructorCall;
import org.jetbrains.kotlin.ir.expressions.IrExpression;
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
import org.jetbrains.kotlin.ir.expressions.IrStatementOrigin;
import org.jetbrains.kotlin.ir.expressions.IrStringConcatenation;
import org.jetbrains.kotlin.ir.expressions.IrSyntheticBody;
import org.jetbrains.kotlin.ir.expressions.IrThrow;
import org.jetbrains.kotlin.ir.expressions.IrTry;
import org.jetbrains.kotlin.ir.expressions.IrTypeOperator;
import org.jetbrains.kotlin.ir.expressions.IrTypeOperatorCall;
import org.jetbrains.kotlin.ir.expressions.IrVararg;
import org.jetbrains.kotlin.ir.expressions.IrWhen;
import org.jetbrains.kotlin.ir.symbols.IrFieldSymbol;
import org.jetbrains.kotlin.ir.types.IrType;
import org.jetbrains.kotlin.ir.util.AdditionalIrUtilsKt;
import org.jetbrains.kotlin.ir.util.IrUtilsKt;
import org.jetbrains.kotlin.lexer.KtTokens;

/**
 * Reports everything outside the Kotlin range. The lists are of what is
 * allowed: the kinds of the compiler's tree here, and the types and members
 * of {@link LibraryTable} and {@link KotlinTable}.
 */
final class Check extends Walk {
    private static final List<Class<? extends IrElement>> KNOWN = List.of(IrFile.class, IrClass.class, IrFunction.class, IrProperty.class,
            IrField.class, IrValueParameter.class, IrTypeParameter.class, IrVariable.class, IrAnonymousInitializer.class, IrEnumEntry.class,
            IrTypeAlias.class, IrLocalDelegatedProperty.class, IrBody.class, IrContainerExpression.class, IrConst.class, IrGetValue.class,
            IrSetValue.class, IrGetField.class, IrSetField.class, IrGetObjectValue.class, IrGetEnumValue.class, IrFunctionAccessExpression.class,
            IrInstanceInitializerCall.class, IrStringConcatenation.class, IrThrow.class, IrTry.class, IrCatch.class, IrWhen.class, IrBranch.class,
            IrLoop.class, IrBreakContinue.class, IrReturn.class, IrTypeOperatorCall.class, IrVararg.class, IrSpreadElement.class,
            IrFunctionExpression.class, IrRichFunctionReference.class, IrRichPropertyReference.class, IrClassReference.class, IrGetClass.class);
    private static final Set<String> ANNOTATIONS = Set.of("kotlin.Suppress", "kotlin.Deprecated", "kotlin.OptIn", "kotlin.Throws",
            "kotlin.jvm.Throws", "kotlin.jvm.JvmStatic", "kotlin.jvm.JvmField", "kotlin.jvm.JvmOverloads", "kotlin.jvm.JvmName", "kotlin.jvm.JvmInline",
            "kotlin.PublishedApi", "kotlin.ExtensionFunctionType", "kotlin.ParameterName", "kotlin.UnsafeVariance",
            "kotlin.internal.ir.FlexibleNullability", "kotlin.internal.ir.FlexibleMutability", "kotlin.internal.ir.RawType");
    /** The packages with types in the tables; any other stops with its name. */
    private static final Set<String> PACKAGES = Set.of("java.lang", "java.util", "java.util.function", "java.util.stream", "java.io",
            "java.nio.file", "java.nio.charset", "java.math", "kotlin", "kotlin.collections", "kotlin.text", "kotlin.io", "kotlin.sequences",
            "kotlin.ranges", "kotlin.math", "kotlin.comparisons", "kotlin.random", "kotlin.enums", "kotlin.system", "kotlin.jvm", "kotlin.io.path",
            "kotlin.contracts");
    /** Methods with a body of their own that a program may replace. */
    private static final Set<String> REPLACED = Set.of("java.lang.Object.equals(Object)", "java.lang.Object.hashCode()",
            "java.lang.Object.toString()", "java.lang.Enum.toString()", "java.lang.Throwable.getMessage()", "java.lang.Throwable.getCause()",
            "java.lang.Throwable.toString()", "java.util.Iterator.remove()");
    private static final Set<String> THREADS = Set.of("java.lang.Thread", "java.lang.ThreadLocal", "java.lang.Runtime");
    private static final Set<String> CLOCK = Set.of("java.lang.System.currentTimeMillis()", "java.lang.System.nanoTime()");
    private static final Set<String> ENUM_SETS = Set.of("java.util.EnumMap", "java.util.EnumSet");

    /** Places kept of one member, or of one with the same pattern. */
    private static final int PLACES = 3;
    private static final int MAX_DEPTH = 8;

    /** The longest regular expression that is read, which each of its places is written with. */
    private static final int LONGEST_REGEX = 1000;

    /** A member of a library; {@code regex}: the regular expression it is given, empty for one that takes none. */
    record Used(String member, Optional<String> regex) {}

    /** A place that uses it. */
    record Use(String file, int line) {}

    private final Project project;
    private final Types types;
    private final Report report;
    /** What the program uses of the libraries, each member with the first places that do. */
    final Map<Used, TreeSet<Use>> uses = new TreeMap<>(Comparator.comparing(Used::member).thenComparing(u -> u.regex().isPresent())
            .thenComparing(u -> u.regex().orElse("")));
    /** Class literals that a call around them has a use for. */
    private final Set<IrElement> asked = java.util.Collections.newSetFromMap(new java.util.IdentityHashMap<>());
    /** What the loops of the program go over. */
    private final Set<IrElement> loops = java.util.Collections.newSetFromMap(new java.util.IdentityHashMap<>());
    private final Set<String> told = new HashSet<>();
    private Unit unit;
    /** The place of code the compiler adds: that of the code around it. */
    private int place;

    Check(Project project) {
        this.project = project;
        this.types = project.types;
        this.report = project.report;
    }

    void run() {
        for (Unit each : project.units) {
            unit = each;
            place = 0;
            if (AdditionalIrUtilsKt.hasAnnotation(each.tree.getAnnotations(), new org.jetbrains.kotlin.name.FqName("kotlin.jvm.JvmMultifileClass"))) {
                report.unsupported(unit, 0, "one class of several files (JvmMultifileClass)");
            }
            scan(each.tree);
        }
    }

    private void outside(IrElement at, String construct) {
        report.unsupported(unit, at.getStartOffset() >= 0 ? at.getStartOffset() : place, construct);
    }

    @Override
    public void visitElement(IrElement tree) {
        int around = place;
        place = tree.getStartOffset() >= 0 ? tree.getStartOffset() : place;
        if (KNOWN.stream().noneMatch(k -> k.isInstance(tree)) || tree instanceof IrSyntheticBody && !isOfEnum(tree)) {
            outside(tree, "syntax outside the Kotlin range (" + tree.getClass().getSimpleName().replaceAll("^Ir|Impl$", "") + ")");
        } else {
            children(tree);
        }
        place = around;
    }

    /** {@code values()}, {@code valueOf(..)} and {@code entries}: they have no code of their own. */
    private static boolean isOfEnum(IrElement tree) {
        return tree instanceof IrSyntheticBody;
    }

    // Declarations.

    private void annotations(IrAnnotationContainer on, IrElement at) {
        for (IrAnnotation each : on.getAnnotations()) {
            String name = Types.kotlinName(IrUtilsKt.getParentAsClass(each.getSymbol().getOwner()));
            if (!ANNOTATIONS.contains(name)) {
                outside(at, "annotation (" + name + ")");
            }
        }
    }

    @Override
    public void visitTypeAlias(IrTypeAlias tree) {}

    @Override
    public void visitClass(IrClass tree) {
        annotations(tree, tree);
        if (tree.getKind() == ClassKind.ANNOTATION_CLASS) {
            outside(tree, "annotation type");
            return;
        }
        if (tree.isExternal()) {
            outside(tree, "external class");
        }
        Project.TypeInfo info = project.type(tree);
        if (info == null) {
            return;
        }
        for (IrType each : tree.getSuperTypes()) {
            above(tree, each);
        }
        for (Project.MethodInfo method : info.tree == tree ? info.methods : List.<Project.MethodInfo>of()) {
            for (IrSimpleFunction over : method.overrides) {
                if (!project.isProject(over) && !mayReplace(over)) {
                    outside(method.tree, "a method of the runtime overridden (" + project.library.path(over) + ")");
                }
            }
        }
        for (IrDeclaration each : tree.getDeclarations()) {
            if (each.getOrigin() == IrDeclarationOrigin.Companion.getDELEGATED_MEMBER()
                    || each.getOrigin() == IrDeclarationOrigin.Companion.getDELEGATE()) {
                outside(tree, "class delegation (by)");
                return;
            }
        }
        visitElement(tree);
    }

    private void above(IrClass tree, IrType type) {
        IrClass above = Types.classOf(type);
        if (above == null || project.type(above) != null) {
            return;
        }
        String name = types.name(above);
        String word = above.getKind() == ClassKind.INTERFACE ? "implement" : "extend";
        boolean isBase = name.equals(Types.OBJECT) || name.equals("java.lang.Enum");
        if (Types.isFunction(type)) {
            outside(tree, "a class that is a function (" + name + ")");
        } else if (!isBase && isKnown(tree, type) && !project.library.is(name, word)) {
            outside(tree, "a type of the runtime the program may not " + word + " (" + name + ")");
        }
    }

    private boolean mayReplace(IrSimpleFunction method) {
        IrClass owner = IrUtilsKt.getParentAsClass(method);
        return REPLACED.contains(project.library.path(method)) || owner.getKind() == ClassKind.INTERFACE
                && project.library.is(types.name(owner), "implement") && method.getModality() == Modality.ABSTRACT;
    }

    @Override
    public void visitFunction(IrFunction tree) {
        boolean isInherited = tree instanceof IrSimpleFunction function && function.isFakeOverride();
        Project.MethodInfo info = project.method(tree);
        if (isInherited || info != null && info.isAdded) {
            return;
        }
        annotations(tree, tree);
        if (tree instanceof IrSimpleFunction function && function.isSuspend()) {
            outside(tree, "coroutine (suspend)");
        }
        if (tree.isExternal()) {
            outside(tree, "external function");
        }
        for (IrValueParameter each : tree.getParameters()) {
            if (each.getKind() == IrParameterKind.Context) {
                outside(tree, "context parameter");
            }
            if (each.getKind() != IrParameterKind.DispatchReceiver) {
                isKnown(tree, each.getType());
            }
        }
        for (IrTypeParameter each : tree.getTypeParameters()) {
            if (each.isReified()) {
                outside(tree, "reified type parameter (" + each.getName().asString() + ")");
            }
        }
        isKnown(tree, tree.getReturnType());
        visitElement(tree);
    }

    @Override
    public void visitProperty(IrProperty tree) {
        if (tree.isFakeOverride()) {
            return;
        }
        annotations(tree, tree);
        if (tree.getBackingField() != null) {
            annotations(tree.getBackingField(), tree);
        }
        if (tree.isDelegated() && !isLazy(tree.getBackingField().getInitializer().getExpression())) {
            outside(tree, "delegated property (only by lazy is supported)");
            return;
        }
        if (tree.isDelegated()) {
            // The accessor is one the compiler writes.
            isKnown(tree, tree.getGetter().getReturnType());
            visitElement(tree.getBackingField());
            return;
        }
        visitElement(tree);
    }

    private boolean isLazy(IrExpression delegate) {
        return Code.bare(delegate) instanceof IrFunctionAccessExpression call
                && project.library.path(call.getSymbol().getOwner()).equals("kotlin.lazy(Function0)");
    }

    @Override
    public void visitLocalDelegatedProperty(IrLocalDelegatedProperty tree) {
        outside(tree, "delegated variable (by)");
    }

    @Override
    public void visitField(IrField tree) {
        isKnown(tree, tree.getType());
        visitElement(tree);
    }

    @Override
    public void visitVariable(IrVariable tree) {
        if (tree.isLateinit()) {
            outside(tree, "lateinit variable of a function");
        }
        if (tree.getOrigin() != IrDeclarationOrigin.Companion.getFOR_LOOP_ITERATOR()) {
            isKnown(tree, tree.getType());
        } else if (Code.bare(tree.getInitializer()) instanceof IrFunctionAccessExpression start) {
            // Of a map or a text it is an extension.
            loops.add(start);
            isKnown(tree, start.getArguments().get(0).getType());
        }
        visitElement(tree);
    }

    // Types.

    /** Reports a type of a library that the tables do not have. */
    private boolean isKnown(IrElement at, IrType type) {
        return isKnown(at, type, 0);
    }

    private boolean isKnown(IrElement at, IrType type, int depth) {
        if (type == null || depth > MAX_DEPTH || Types.parameter(type) != null) {
            return true;
        }
        for (IrType each : Types.arguments(type)) {
            if (!isKnown(at, each, depth + 1)) {
                return false;
            }
        }
        IrClass of = Types.classOf(type);
        if (of != null && Types.arguments(type).stream().skip(of.getTypeParameters().size()).anyMatch(a -> a != null && Types.isNullable(a))) {
            outside(at, "inner class of a generic class whose type argument can be null");
            return false;
        }
        if (of == null || project.type(of) != null || Types.isArray(of) || Types.unboxed(type) != null || Types.isUnit(type) || Types.isNothing(type)
                || Types.isFunction(type)) {
            return true;
        }
        String name = types.name(of);
        if (name.equals("kotlin.Unit") || name.equals("java.lang.Void")) {
            return true;
        }
        if (name.matches("kotlin\\.coroutines\\.(Suspend|KSuspend)Function\\d+")) {
            outside(at, "coroutine (suspend)");
            return false;
        }
        return isKnown(at, name, AdditionalIrUtilsKt.getPackageFqName(of).asString());
    }

    private boolean isKnown(IrElement at, String name, String in) {
        if (project.library.knows(name)) {
            return true;
        }
        if (THREADS.contains(name) || in.startsWith("java.util.concurrent") || in.startsWith("kotlin.concurrent")) {
            outside(at, "threads and the running JVM (" + name + ")");
        } else if (in.startsWith("kotlin.coroutines") || in.startsWith("kotlinx.coroutines")) {
            outside(at, "coroutine (" + name + ")");
        } else if (in.startsWith("kotlin.reflect") || in.startsWith("java.lang.reflect") || name.equals("java.lang.Class")) {
            outside(at, "reflection (" + name + ")");
        } else if (in.startsWith("kotlin.time") || in.startsWith("java.time")) {
            outside(at, Report.LOCAL_TIME + " (" + name + ")");
        } else if (!PACKAGES.contains(in)) {
            outside(at, "package outside the Kotlin range (" + in + ")");
        } else {
            outside(at, Report.NOT_IN_RUNTIME + " (" + name + ")");
        }
        return false;
    }

    // Expressions.

    @Override
    public void visitConst(IrConst tree) {
        surrogate(tree, tree.getValue());
    }

    /** Half a character: no string of the converted program can hold it. */
    private void surrogate(IrElement at, Object value) {
        if (value instanceof String text && text.codePoints().anyMatch(c -> c >= Character.MIN_SURROGATE && c <= Character.MAX_SURROGATE)) {
            outside(at, Report.UNPAIRED_SURROGATE + " in a string");
        }
    }

    @Override
    public void visitStringConcatenation(IrStringConcatenation tree) {
        for (IrExpression each : tree.getArguments()) {
            if (Code.constant(project, each) instanceof Character unit) {
                surrogate(each, unit.toString());
            }
        }
        visitElement(tree);
    }

    @Override
    public void visitClassReference(IrClassReference tree) {
        if (!asked.contains(tree)) {
            outside(tree, "reflection (class literal)");
        }
    }

    @Override
    public void visitGetClass(IrGetClass tree) {
        if (!asked.contains(tree)) {
            outside(tree, "reflection (class of a value)");
        }
        children(tree);
    }

    @Override
    public void visitGetField(IrGetField tree) {
        IrFieldSymbol symbol = tree.getSymbol();
        if (project.field(symbol.getOwner()) == null && !project.isProject(symbol.getOwner())) {
            IrClass owner = symbol.getOwner().getParent() instanceof IrClass in ? in : null;
            String name = symbol.getOwner().getName().asString();
            Library.Member field = owner == null ? null : project.library.field(types.name(owner), name);
            if (field != null) {
                uses(tree, field.path(), null, name);
            } else if (owner != null && isKnown(tree, IrUtilsKt.getDefaultType(owner))) {
                outside(tree, Report.NOT_IN_RUNTIME + " (" + types.name(owner) + "." + name + ")");
            }
        }
        visitElement(tree);
    }

    @Override
    public void visitGetEnumValue(IrGetEnumValue tree) {
        IrClass owner = IrUtilsKt.getParentAsClass(tree.getSymbol().getOwner());
        String name = tree.getSymbol().getOwner().getName().asString();
        if (project.type(owner) == null) {
            Library.Member field = project.library.field(types.name(owner), name);
            if (field != null) {
                uses(tree, field.path(), null, name);
            } else if (isKnown(tree, IrUtilsKt.getDefaultType(owner))) {
                outside(tree, Report.NOT_IN_RUNTIME + " (" + types.name(owner) + "." + name + ")");
            }
        }
    }

    @Override
    public void visitGetObjectValue(IrGetObjectValue tree) {
        IrClass type = tree.getSymbol().getOwner();
        if (project.type(type) != null || Types.isUnit(tree.getType())) {
            return;
        }
        String name = types.name(type);
        if (name.equals("kotlin.random.Random.Default")) {
            outside(tree, "random numbers without a seed (" + name + ")");
        }
        // A companion object is named with what is in it.
        if (!type.isCompanion() && !project.library.knows(name)) {
            isKnown(tree, name, AdditionalIrUtilsKt.getPackageFqName(type).asString());
        }
    }

    @Override
    public void visitTypeOperator(IrTypeOperatorCall tree) {
        IrTypeOperator operator = tree.getOperator();
        IrType target = tree.getTypeOperand();
        boolean casts = operator == IrTypeOperator.CAST || operator == IrTypeOperator.SAFE_CAST;
        boolean asks = operator == IrTypeOperator.INSTANCEOF || operator == IrTypeOperator.NOT_INSTANCEOF;
        if (casts || asks || operator == IrTypeOperator.SAM_CONVERSION) {
            isKnown(tree, target);
        }
        if (casts && !isChecked(tree.getArgument().getType(), target)) {
            outside(tree, "cast that the JVM does not check (" + shown(target) + ")");
        }
        visitElement(tree);
    }

    /** Whether the JVM finds a value of another type at the cast itself. */
    private boolean isChecked(IrType from, IrType to) {
        if (Types.isNothing(from)) {
            return true;
        }
        if (Types.parameter(to) != null) {
            return Types.parameter(from) == Types.parameter(to);
        }
        if (Types.isArray(to) || Types.arguments(to).stream().allMatch(a -> a == null)) {
            return true;
        }
        // list as ArrayList<String> of a List<String>: the arguments follow from the value's.
        List<IrType> given = Types.arguments(from);
        List<IrType> wanted = Types.arguments(to);
        boolean same = given.size() == wanted.size();
        for (int i = 0; i < given.size() && same; i++) {
            same = given.get(i) != null && wanted.get(i) != null && shown(given.get(i)).equals(shown(wanted.get(i)));
        }
        String name = types.name(from);
        return same && name != null && (types.isSubtype(to, name) || types.isUpcast(from, to));
    }

    private String shown(IrType type) {
        if (type == null) {
            return "*";
        }
        String name = Types.parameter(type) != null ? Types.parameter(type).getName().asString() : types.erased(type);
        List<String> args = Types.isArray(type) ? List.of() : Types.arguments(type).stream().map(this::shown).toList();
        return name + (args.isEmpty() ? "" : "<" + String.join(",", args) + ">") + (Types.isNullable(type) ? "?" : "");
    }

    // Calls.

    @Override
    public void visitRichPropertyReference(IrRichPropertyReference tree) {
        tree.getBoundValues().forEach(this::scan);
        scan(tree.getGetterFunction());
    }

    @Override
    public void visitFunctionAccess(IrFunctionAccessExpression tree) {
        IrFunction called = tree.getSymbol().getOwner();
        List<IrExpression> args = tree.getArguments();
        int around = place;
        place = tree.getStartOffset() >= 0 ? tree.getStartOffset() : place;
        String operation = Code.intrinsic(tree);
        if (operation.equals("EQEQEQ")) {
            same(tree, args.get(0), args.get(1));
        } else if (operation.equals("EQEQ") && isClassOf(args.get(0)) && isClassOf(args.get(1))) {
            classes(args);
        } else if (operation.isEmpty() && !project.isProject(called)) {
            library(tree, called, args);
        }
        for (IrType each : tree.getTypeArguments()) {
            isKnown(tree, each);
        }
        args.forEach(this::scan);
        place = around;
    }

    private void library(IrFunctionAccessExpression tree, IrFunction called, List<IrExpression> args) {
        String path = project.library.path(called);
        boolean isBase = called.getParent() instanceof IrClass in && (types.name(in).equals(Types.OBJECT) || types.name(in).equals("java.lang.Enum"))
                && (tree instanceof IrDelegatingConstructorCall || tree instanceof IrEnumConstructorCall);
        boolean isArray = called.getParent() instanceof IrClass in && Types.isArray(in);
        if (isBase || isArray || Code.invokes(tree) || project.library.isOperator(called) || tree.getOrigin() == IrStatementOrigin.Companion.getPROPERTY_REFERENCE_FOR_DELEGATE()) {
            return;
        }
        boolean onSuper = tree instanceof IrCall plain && plain.getSuperQualifierSymbol() != null;
        if (onSuper && (path.equals("java.lang.Object.toString()") || path.equals("java.lang.Object.hashCode()"))) {
            outside(tree, "text or hash code that differs from run to run (super." + called.getName().asString() + "())");
            return;
        }
        if (path.equals("kotlin.reflect.KClass.getSimpleName()") && isClassOf(args.get(0))) {
            asked.add(Code.bare(args.get(0)));
            uses(tree, path, null, "simpleName");
            return;
        }
        if (path.equals("kotlin.jvm.getJava(KClass)") && ENUM_SETS.stream().anyMatch(told::contains)) {
            return;
        }
        if (Code.isLoop(tree) || loops.contains(tree)) {
            return;
        }
        Library.Member member = project.library.member(tree);
        if (member == null) {
            missing(tree, called, path);
            return;
        }
        if (ENUM_SETS.contains(member.owner())) {
            args.stream().filter(a -> Code.bare(a) instanceof IrFunctionAccessExpression call
                    && project.library.path(call.getSymbol().getOwner()).equals("kotlin.jvm.getJava(KClass)")).forEach(a -> {
                        asked.add(Code.bare(a));
                        asked.add(Code.bare(((IrFunctionAccessExpression) Code.bare(a)).getArguments().get(0)));
                    });
        }
        String regex = member.is("regex") ? regex(tree, args) : null;
        uses(tree, member.path(), regex, called.getName().asString());
        if (member.is("format")) {
            format(tree, called, args);
        }
    }

    private void missing(IrFunctionAccessExpression tree, IrFunction called, String path) {
        if (asked.contains(tree)) {
            return;
        }
        IrClass owner = called.getParent() instanceof IrClass in ? in : null;
        String in = project.library.owner(called);
        if (CLOCK.contains(path) || in.startsWith("kotlin.time") || path.startsWith("kotlin.system.measure")) {
            outside(tree, Report.LOCAL_TIME + " (" + path + ")");
        } else if (path.startsWith("kotlin.jvm.getJava") || in.startsWith("kotlin.reflect")) {
            outside(tree, "reflection (" + path + ")");
        } else if (in.startsWith("kotlin.random") || path.matches("kotlin\\.\\w+\\.(random|shuffled|shuffle|randomOrNull)\\([^,]*\\)")
                || path.equals("java.lang.Math.random()") || path.equals("java.util.Random.new()")) {
            outside(tree, "random numbers without a seed (" + path + ")");
        } else if (in.startsWith("kotlin.concurrent") || in.startsWith("kotlin.coroutines") || path.startsWith("kotlin.synchronized(")) {
            outside(tree, "threads and the running JVM (" + path + ")");
        } else if (in.equals("java.nio.file.Files") || in.equals("java.io.File") || in.equals("kotlin.io.path")
                || path.matches("kotlin\\.io\\.\\w+\\((File|Path)\\b.*")) {
            outside(tree, Report.FILE_OPERATION + " (" + path + ")");
        } else if (owner == null ? !PACKAGES.contains(in) : !isKnown(tree, IrUtilsKt.getDefaultType(owner))) {
            if (owner == null) {
                outside(tree, "package outside the Kotlin range (" + in + ")");
            }
        } else {
            outside(tree, Report.NOT_IN_RUNTIME + " (" + path + ")");
        }
    }

    private void uses(IrElement at, String member, String regex, String name) {
        TreeSet<Use> places = uses.computeIfAbsent(new Used(member, Optional.ofNullable(regex)),
                u -> new TreeSet<>(Comparator.comparing(Use::file).thenComparing(Use::line)));
        places.add(new Use(unit.file, line(at, name)));
        if (places.size() > PLACES) {
            places.pollLast();
        }
    }

    /** In a chain over several lines, the line with the name. */
    private int line(IrElement at, String name) {
        if (!unit.isWritten(at)) {
            return unit.line(place);
        }
        int from = at.getStartOffset();
        if (at instanceof IrFunctionAccessExpression call && !call.getArguments().isEmpty() && call.getArguments().get(0) != null) {
            IrExpression on = call.getArguments().get(0);
            boolean before = unit.isWritten(on) && on.getStartOffset() == from && on.getEndOffset() <= at.getEndOffset();
            from = before ? on.getEndOffset() : from;
        }
        int found = name.startsWith("<") ? -1 : unit.next(KtTokens.IDENTIFIER, from, at.getEndOffset());
        return unit.line(found >= 0 ? found : from == at.getEndOffset() ? at.getStartOffset() : from);
    }

    /** {@code javaClass != other?.javaClass}, {@code this::class == other::class}: they ask only whether the classes are the same. */
    private boolean isClassOf(IrExpression tree) {
        IrExpression at = Code.bare(tree);
        if (at instanceof org.jetbrains.kotlin.ir.expressions.IrBlock block && block.getOrigin() == IrStatementOrigin.Companion.getSAFE_CALL()) {
            IrExpression last = block.getStatements().get(block.getStatements().size() - 1) instanceof IrWhen choice
                    ? choice.getBranches().get(choice.getBranches().size() - 1).getResult() : null;
            return last != null && isClassOf(last);
        }
        return at instanceof IrGetClass || at instanceof IrClassReference || at instanceof IrFunctionAccessExpression call
                && project.library.path(call.getSymbol().getOwner()).equals("kotlin.jvm.getJavaClass(Object)");
    }

    private void classes(List<IrExpression> args) {
        for (IrExpression each : args) {
            Walk all = new Walk() {
                @Override
                public void visitElement(IrElement tree) {
                    asked.add(tree);
                    children(tree);
                }
            };
            all.scan(each);
            uses(each, "java.lang.Object.getClass()", null, "class");
        }
    }

    private void same(IrFunctionAccessExpression tree, IrExpression left, IrExpression right) {
        if (isClassOf(left) && isClassOf(right)) {
            classes(List.of(left, right));
            return;
        }
        boolean objects = !Code.isNull(left) && !Code.isNull(right);
        boolean values = isValue(left.getType()) || isValue(right.getType());
        if (objects && !(Types.primitive(left.getType()) != null && Types.primitive(right.getType()) != null)
                && (values || !hasIdentity(left.getType()) && !hasIdentity(right.getType()))) {
            outside(tree, "=== on objects that are not of a class of the program (" + shown(left.getType()) + ", " + shown(right.getType()) + ")");
        }
    }

    private static boolean isValue(IrType type) {
        return Types.unboxed(type) != null || Types.isString(type);
    }

    /** Whether the converted program can tell two values of the type apart. */
    private boolean hasIdentity(IrType type) {
        Project.TypeInfo info = project.type(Types.bound(type));
        return info != null && !(info.tree != null && info.tree.isValue());
    }

    private void format(IrFunctionAccessExpression tree, IrFunction called, List<IrExpression> args) {
        int at = 0;
        while (at < args.size() && (args.get(at) == null || !Types.isString(args.get(at).getType()))) {
            at++;
        }
        String known = at == args.size() ? null : Code.text(project, args.get(at));
        if (known == null) {
            outside(tree, "format string made at run time");
            return;
        }
        List<String> given = new ArrayList<>();
        IrExpression rest = args.get(args.size() - 1);
        if (rest instanceof IrVararg all) {
            for (var each : all.getElements()) {
                if (each instanceof IrSpreadElement) {
                    outside(tree, "format arguments in an array");
                    return;
                }
                IrExpression one = (IrExpression) each;
                given.add(Code.isNull(one) ? "null" : types.erased(one.getType()));
            }
        } else if (rest != null && args.size() - 1 > at) {
            outside(tree, "format arguments in an array");
            return;
        }
        String problem = Formats.problem(known, given);
        if (problem != null) {
            outside(tree, "format outside the Kotlin range (" + problem + ")");
        }
    }

    /** The regular expression of a call; null for one that is not known, which is outside the range. */
    private String regex(IrFunctionAccessExpression tree, List<IrExpression> args) {
        boolean onValue = tree.getSymbol().getOwner().getDispatchReceiverParameter() != null;
        Library.Member member = project.library.member(tree);
        IrExpression text = args.get(onValue || member.owner().equals("java.lang.String") && args.size() > 1 ? 1 : 0);
        String known = text == null ? null : Code.text(project, text);
        if (known == null) {
            outside(tree, Report.REGEX + ": made at run time");
            return null;
        }
        if (known.length() > LONGEST_REGEX) {
            outside(tree, Report.REGEX + ": longer than " + LONGEST_REGEX + " characters");
            return null;
        }
        if (!Formats.isRegex(known)) {
            outside(tree, Report.REGEX + ": not a regular expression");
        }
        return known;
    }
}
