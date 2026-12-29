import java.util.ArrayDeque;
import java.util.ArrayList;
import java.util.Collection;
import java.util.Deque;
import java.util.HashMap;
import java.util.HashSet;
import java.util.LinkedHashSet;
import java.util.List;
import java.util.Map;
import java.util.Optional;
import java.util.Set;
import org.jetbrains.kotlin.backend.common.extensions.IrPluginContext;
import org.jetbrains.kotlin.descriptors.ClassKind;
import org.jetbrains.kotlin.descriptors.DescriptorVisibilities;
import org.jetbrains.kotlin.descriptors.DescriptorVisibility;
import org.jetbrains.kotlin.descriptors.Modality;
import org.jetbrains.kotlin.ir.IrElement;
import org.jetbrains.kotlin.ir.declarations.IrAnonymousInitializer;
import org.jetbrains.kotlin.ir.declarations.IrClass;
import org.jetbrains.kotlin.ir.declarations.IrConstructor;
import org.jetbrains.kotlin.ir.declarations.IrDeclaration;
import org.jetbrains.kotlin.ir.declarations.IrDeclarationOrigin;
import org.jetbrains.kotlin.ir.declarations.IrDeclarationWithName;
import org.jetbrains.kotlin.ir.declarations.IrEnumEntry;
import org.jetbrains.kotlin.ir.declarations.IrField;
import org.jetbrains.kotlin.ir.declarations.IrFile;
import org.jetbrains.kotlin.ir.declarations.IrFunction;
import org.jetbrains.kotlin.ir.declarations.IrProperty;
import org.jetbrains.kotlin.ir.declarations.IrSimpleFunction;
import org.jetbrains.kotlin.ir.declarations.IrValueParameter;
import org.jetbrains.kotlin.ir.declarations.IrVariable;
import org.jetbrains.kotlin.ir.expressions.IrCall;
import org.jetbrains.kotlin.ir.expressions.IrConst;
import org.jetbrains.kotlin.ir.expressions.IrDelegatingConstructorCall;
import org.jetbrains.kotlin.ir.expressions.IrEnumConstructorCall;
import org.jetbrains.kotlin.ir.expressions.IrExpression;
import org.jetbrains.kotlin.ir.expressions.IrExpressionBody;
import org.jetbrains.kotlin.ir.expressions.IrFunctionAccessExpression;
import org.jetbrains.kotlin.ir.expressions.IrGetValue;
import org.jetbrains.kotlin.ir.expressions.IrStatementOrigin;
import org.jetbrains.kotlin.ir.symbols.IrClassSymbol;
import org.jetbrains.kotlin.ir.symbols.IrPropertySymbol;
import org.jetbrains.kotlin.ir.symbols.IrSimpleFunctionSymbol;
import org.jetbrains.kotlin.ir.types.IrType;
import org.jetbrains.kotlin.ir.util.IrFakeOverrideUtilsKt;
import org.jetbrains.kotlin.ir.util.IrUtilsKt;
import org.jetbrains.kotlin.load.kotlin.PackagePartClassUtils;
import org.jetbrains.kotlin.name.ClassId;
import org.jetbrains.kotlin.name.FqName;

/**
 * The types, methods and fields the project declares, as the JVM has them,
 * and how they override. What a file has outside of classes is in a class of
 * its own ({@code MainKt}), a property is a field and the accessors that are
 * more than it, and an object that is only a name has static members.
 */
final class Project {
    /** Types nested deeper are not read: each holds the text of those inside it. */
    private static final int MAX_NESTING = 16;
    private static final FqName JVM_NAME = new FqName("kotlin.jvm.JvmName");

    /** A class, enum, object or interface of the project, or what a file has outside of them. */
    static final class TypeInfo {
        /** Null for a file. */
        final IrClass tree;
        final Unit unit;
        /** The name of its item: {@code MainKt}, {@code Shop.Row}, {@code MainKt.1Pair}, {@code MainKt.1}. */
        final String name;
        final String binaryName;
        /** The type around it. */
        final TypeInfo outer;
        /** The method whose body declares it; null for a member. */
        final MethodInfo method;
        final int depth;
        /** Its members are static: a file, or an object that is only a name. */
        final boolean isName;
        private final boolean local;
        /** The object of a companion object's class or an object used as a value. */
        FieldInfo instance;
        final List<FieldInfo> fields = new ArrayList<>();
        final List<FieldInfo> constants = new ArrayList<>();
        /** The methods and constructors in the text, and those Kotlin adds to a data class or an enum. */
        final List<MethodInfo> methods = new ArrayList<>();
        final List<MethodInfo> added = new ArrayList<>();
        /** What runs when the class is first used and when an object is made, constants left out. */
        final List<Step> starts = new ArrayList<>();
        final List<Step> makes = new ArrayList<>();
        /** The project types it names above it, and those that name it. */
        final List<TypeInfo> above = new ArrayList<>();
        final List<TypeInfo> below = new ArrayList<>();

        TypeInfo(IrClass tree, Unit unit, String name, String binaryName, TypeInfo outer, MethodInfo method, boolean isName) {
            this.tree = tree;
            this.unit = unit;
            this.name = name;
            this.binaryName = binaryName;
            this.outer = outer;
            this.method = method;
            this.depth = outer == null ? 0 : outer.depth + 1;
            this.isName = isName;
            this.local = tree != null && !isConstant() && !isMember(tree);
        }

        boolean isFile() {
            return tree == null;
        }

        boolean isInterface() {
            return tree != null && tree.getKind() == ClassKind.INTERFACE;
        }

        boolean isEnum() {
            return tree != null && tree.getKind() == ClassKind.ENUM_CLASS;
        }

        /** The class of an enum constant with a body. */
        boolean isConstant() {
            return tree != null && tree.getKind() == ClassKind.ENUM_ENTRY;
        }

        /** A data class, or a value class: two with the same fields are equal. */
        boolean isData() {
            return tree != null && (tree.isData() || tree.isValue());
        }

        /** Declared in a body. */
        boolean isLocal() {
            return local;
        }

        /** The class of the project above it; for the class of an enum constant that is the enum. */
        TypeInfo superclass() {
            return above.stream().filter(t -> !t.isInterface()).findFirst().orElse(null);
        }

        boolean isThrowable(Project project) {
            return tree != null && project.types.above(tree).contains("java.lang.Throwable");
        }

        boolean isAnonymous() {
            return isConstant() || tree != null && tree.getName().isSpecial();
        }

        List<FieldInfo> ownFields() {
            return fields.stream().filter(f -> !f.isStatic).toList();
        }

        /** The fields a data class shows, compares and copies: those of its primary constructor. */
        List<FieldInfo> components() {
            return isData() ? fields.stream().filter(f -> f.isParameter).toList() : List.of();
        }

        List<MethodInfo> allMethods() {
            List<MethodInfo> all = new ArrayList<>(methods);
            all.addAll(added);
            return all;
        }

        @Override
        public String toString() {
            return name;
        }
    }

    /** Something that runs for a class or an object: a field with its value, or an {@code init} block. */
    record Step(FieldInfo field, IrElement code, IrDeclaration tree) {}

    /** The field behind a property, a constant of an enum, or the only object of an object's class. */
    static final class FieldInfo {
        final String name;
        /** Null for a constant and for the only object. */
        final IrProperty property;
        final IrDeclaration tree;
        final IrType type;
        final TypeInfo owner;
        final boolean isStatic;
        /** {@code val x} of the primary constructor's parameters. */
        boolean isParameter;

        FieldInfo(String name, IrProperty property, IrDeclaration tree, IrType type, TypeInfo owner, boolean isStatic) {
            this.name = name;
            this.property = property;
            this.tree = tree;
            this.type = type;
            this.owner = owner;
            this.isStatic = isStatic;
        }

        /** Read by a call that may run code or fail: {@code by lazy}. */
        boolean isLazy() {
            return property != null && property.isDelegated();
        }

        boolean isLate() {
            return property != null && property.isLateinit();
        }

        boolean isFinal() {
            return property == null || !property.isVar();
        }

        /** The value the text gives it; null without one. */
        IrExpression initializer() {
            IrField field = property == null ? null : property.getBackingField();
            IrExpressionBody body = field == null ? null : field.getInitializer();
            boolean isGiven = body == null || body.getExpression() instanceof IrGetValue read
                    && read.getOrigin() == IrStatementOrigin.Companion.getINITIALIZE_PROPERTY_FROM_PARAMETER();
            return isGiven ? null : body.getExpression();
        }

        /** Of {@code const val}. */
        Object constant() {
            return property != null && property.isConst() && initializer() instanceof IrConst constant ? constant.getValue() : null;
        }

        @Override
        public String toString() {
            return owner.name + "." + name;
        }
    }

    /** A method, a constructor, or an accessor of a property that is more than its field. */
    static final class MethodInfo {
        final IrFunction tree;
        final TypeInfo owner;
        final String name;
        /** What Kotlin adds to a data class or an enum. */
        final boolean isAdded;
        String signature;
        /** What it overrides, in the project and in the libraries. */
        final Set<IrSimpleFunction> overrides = new LinkedHashSet<>();
        /** The project's methods that override it. */
        final List<MethodInfo> overriddenBy = new ArrayList<>();
        /** Methods of the libraries that stand for it: {@code getMessage} of an exception with an interface that asks for one. */
        final Set<IrSimpleFunction> givenByLibrary = new LinkedHashSet<>();

        MethodInfo(IrFunction tree, TypeInfo owner, String name, boolean isAdded) {
            this.tree = tree;
            this.owner = owner;
            this.name = name;
            this.isAdded = isAdded;
        }

        boolean isConstructor() {
            return tree instanceof IrConstructor;
        }

        IrProperty property() {
            IrPropertySymbol symbol = tree instanceof IrSimpleFunction function ? function.getCorrespondingPropertySymbol() : null;
            return symbol == null ? null : symbol.getOwner();
        }

        boolean isSetter() {
            return property() != null && property().getSetter() == tree;
        }

        /** An accessor without a text of its own: it reads or sets the field. */
        boolean isDefault() {
            return property() != null && (tree.getOrigin() == IrDeclarationOrigin.Companion.getDEFAULT_PROPERTY_ACCESSOR()
                    || tree.getOrigin() == IrDeclarationOrigin.Companion.getDELEGATED_PROPERTY_ACCESSOR());
        }

        boolean isAbstract() {
            return tree instanceof IrSimpleFunction function && function.getModality() == Modality.ABSTRACT;
        }

        boolean hasBody() {
            return !isAbstract();
        }

        /** Whether a call of it may run another method. */
        boolean isOpen() {
            return !hasBody() || isReplaced();
        }

        /** Whether an object below may have another method for it. */
        boolean isReplaced() {
            return !overriddenBy.isEmpty() || !givenByLibrary.isEmpty();
        }

        /** Whether it runs without an object. */
        boolean isStatic() {
            return !isConstructor() && (owner.isName || tree.getDispatchReceiverParameter() == null || owner.tree != tree.getParent());
        }

        /** The parameters the JVM has, the receiver of an extension among them. */
        List<IrValueParameter> parameters() {
            return tree.getParameters().stream().filter(p -> p != tree.getDispatchReceiverParameter()).toList();
        }

        /** Without the parameters: {@code Shape.area}, {@code Shape.new}. */
        String place() {
            return owner.name + "." + (isConstructor() ? "new" : name);
        }

        /** As messages name it: {@code Shape.area()}. */
        String path() {
            return owner.name + "." + signature;
        }

        @Override
        public String toString() {
            return path();
        }
    }

    /** A call that only reads or sets a field: a property's accessor that is no method of its own. */
    record Access(FieldInfo field, boolean sets, IrExpression on, IrExpression value) {}

    final Report report;
    final List<Unit> units;
    final Types types = new Types(this);
    final Library library = new Library(types);
    /** Outer types before the types in them, in the order of the text; what a file has outside of them first. */
    final List<TypeInfo> declared = new ArrayList<>();
    /** The project's methods that override a method of the libraries. */
    final Map<IrSimpleFunction, List<MethodInfo>> libraryOverrides = new HashMap<>();
    private final Map<IrClass, TypeInfo> byTree = new HashMap<>();
    private final Map<IrClass, Optional<IrSimpleFunction>> functional = new HashMap<>();
    private final Map<Unit, TypeInfo> files = new HashMap<>();
    private final Map<IrFunction, MethodInfo> methods = new HashMap<>();
    private final Map<IrProperty, FieldInfo> fields = new HashMap<>();
    private final Map<IrEnumEntry, FieldInfo> constants = new HashMap<>();
    private final IrPluginContext context;
    private final Set<IrClass> names;
    private final Set<String> taken = new HashSet<>();
    private final Map<IrClass, Set<String>> below = new HashMap<>();

    Project(List<Unit> units, IrPluginContext context, Report report) throws Refused {
        this.units = units;
        this.context = context;
        this.report = report;
        this.names = Objects.onlyNames(units.stream().map(u -> u.tree).toList());
        for (Unit unit : units) {
            new Index(unit).run();
        }
        methods.values().forEach(m -> m.signature = signature(m));
        declared.forEach(this::linkSupertypes);
        declared.forEach(this::linkOverrides);
        declared.forEach(this::dropAccessors);
    }

    // Finding things.

    /** The class a tree declares; for a companion object that is only a name the class around it. */
    TypeInfo type(IrClass tree) {
        return tree == null ? null : byTree.get(tree);
    }

    TypeInfo type(IrType type) {
        return type(Types.classOf(type));
    }

    /** What a call names, not what a class inherits without a word. */
    static IrFunction target(IrFunction called) {
        if (called instanceof IrSimpleFunction function && function.isFakeOverride()) {
            IrSimpleFunction real = IrFakeOverrideUtilsKt.resolveFakeOverrideMaybeAbstract(function, IrSimpleFunction::isFakeOverride);
            return real == null ? called : real;
        }
        return called;
    }

    /** Null for a method of a library, and for an accessor that is only its field. */
    MethodInfo method(IrFunction called) {
        return methods.get(target(called));
    }

    FieldInfo field(IrProperty property) {
        return fields.get(property);
    }

    /** The field of a property of the project; null for any other. */
    FieldInfo field(IrField field) {
        IrPropertySymbol symbol = field.getCorrespondingPropertySymbol();
        return symbol == null ? null : fields.get(symbol.getOwner());
    }

    /** What the file has outside of classes; null when that is nothing. */
    TypeInfo file(Unit unit) {
        return files.get(unit);
    }

    /** Whether members of it are static: of a file, or of an object that is only a name. */
    boolean isNameOnly(Object parent) {
        return parent instanceof IrFile || parent instanceof IrClass in && names.contains(in);
    }

    FieldInfo constant(IrEnumEntry entry) {
        return constants.get(entry);
    }

    /** The field a call reads or sets; null when it runs a method. */
    Access access(IrFunctionAccessExpression call) {
        IrFunction called = target(call.getSymbol().getOwner());
        IrPropertySymbol symbol = called instanceof IrSimpleFunction function ? function.getCorrespondingPropertySymbol() : null;
        FieldInfo field = symbol == null || methods.containsKey(called) ? null : fields.get(symbol.getOwner());
        if (field == null) {
            return null;
        }
        boolean sets = symbol.getOwner().getSetter() == called;
        IrExpression on = called.getDispatchReceiverParameter() == null ? null : call.getArguments().get(0);
        return new Access(field, sets, on, sets ? call.getArguments().get(call.getArguments().size() - 1) : null);
    }

    static List<IrSimpleFunction> accessors(IrProperty property) {
        List<IrSimpleFunction> all = new ArrayList<>();
        if (property.getGetter() != null) {
            all.add(property.getGetter());
        }
        if (property.getSetter() != null) {
            all.add(property.getSetter());
        }
        return all;
    }

    boolean isProject(IrFunction called) {
        return isProject((IrDeclaration) target(called));
    }

    /** Whether the project declares it, in a class, a file or a body. */
    boolean isProject(IrDeclaration declaration) {
        return isInFile(declaration);
    }

    /** The same: only the project's files are read as files. */
    static boolean isInFile(IrDeclaration declaration) {
        Object at = declaration;
        while (at instanceof IrDeclaration inner) {
            at = inner.getParent();
        }
        return at instanceof IrFile;
    }

    /** Whether a value of the type may be an object of a class of the program. */
    boolean isOpen(IrType type) {
        IrType at = Types.bound(type);
        String name = types.name(at);
        return type(at) != null || name != null && (name.equals(Types.OBJECT) || library.is(name, "implement") || library.is(name, "extend"));
    }

    /** A class of the libraries by its name in Kotlin or on the JVM: {@code kotlin.Pair}, {@code java.util.Map.Entry}; null when there is none. */
    IrClass find(String name) {
        String[] parts = name.split("[.$]");
        for (int classes = 1; classes <= parts.length; classes++) {
            String in = String.join(".", List.of(parts).subList(0, parts.length - classes));
            String of = String.join(".", List.of(parts).subList(parts.length - classes, parts.length));
            IrClassSymbol found = context.finderForBuiltins().findClass(new ClassId(new FqName(in), new FqName(of), false));
            if (found != null) {
                return found.getOwner();
            }
        }
        return null;
    }

    /** The project's class with a name as an import has it; null when there is none. */
    TypeInfo named(String name) {
        return declared.stream().filter(t -> !t.isFile() && !t.isLocal() && !t.isConstant() && Types.kotlinName(t.tree).equals(name)).findFirst().orElse(null);
    }

    /** What the files of a package have outside of classes, where that has this function or property. */
    List<TypeInfo> filesWith(String in, String name) {
        return units.stream().filter(u -> u.tree.getPackageFqName().asString().equals(in) && u.tree.getDeclarations().stream()
                .anyMatch(d -> d instanceof IrDeclarationWithName named && named.getName().asString().equals(name))).map(files::get)
                .filter(t -> t != null).toList();
    }

    /** The one method without a body of an interface; null when it has none or several. */
    IrSimpleFunction functionalMethod(IrClass type) {
        return functional.computeIfAbsent(type, t -> {
            List<IrSimpleFunction> open = new ArrayList<>();
            for (IrDeclaration each : t.getKind() == ClassKind.INTERFACE ? t.getDeclarations() : List.<IrDeclaration>of()) {
                if (each instanceof IrSimpleFunction function && function.getModality() == Modality.ABSTRACT
                        && !function.getName().asString().matches("equals|hashCode|toString")) {
                    open.add((IrSimpleFunction) target(function));
                } else if (each instanceof IrProperty property && property.getModality() == Modality.ABSTRACT) {
                    open.addAll(accessors(property));
                }
            }
            return Optional.ofNullable(open.size() == 1 ? open.get(0) : null);
        }).orElse(null);
    }

    // Reading the files.

    private final class Index extends Walk {
        private final Unit unit;
        private final Deque<TypeInfo> open = new ArrayDeque<>();
        private final Map<TypeInfo, Integer> anonymous = new HashMap<>();
        private MethodInfo method;
        /** What the compiler puts between a class and one in its code: {@code main$total}. */
        private final Deque<String> path = new ArrayDeque<>();
        private final Map<String, Integer> numbered = new HashMap<>();

        Index(Unit unit) {
            this.unit = unit;
        }

        void run() throws Refused {
            String simple = PackagePartClassUtils.getFilePartShortName(unit.file.substring(unit.file.lastIndexOf('/') + 1));
            String given = jvmName(unit.tree.getAnnotations());
            String name = given != null ? given : simple;
            String in = unit.tree.getPackageFqName().asString();
            TypeInfo file = new TypeInfo(null, unit, name, in.isEmpty() ? name : in + "." + name, null, null, true);
            boolean any = unit.tree.getDeclarations().stream().anyMatch(d -> d instanceof IrFunction || d instanceof IrProperty);
            if (any) {
                if (!taken.add(file.binaryName)) {
                    throw new Refused("two files, or a file and a class, make one class of the JVM: " + file.binaryName);
                }
                declared.add(file);
                files.put(unit, file);
            }
            open.push(file);
            members(file, unit.tree.getDeclarations());
        }

        private void members(TypeInfo type, List<IrDeclaration> declarations) {
            for (IrDeclaration each : declarations) {
                member(type, each);
            }
        }

        private void member(TypeInfo type, IrDeclaration declaration) {
            if (declaration instanceof IrProperty property) {
                property(type, property);
            } else if (declaration instanceof IrEnumEntry entry) {
                FieldInfo constant = new FieldInfo(entry.getName().asString(), null, entry, IrUtilsKt.getDefaultType(type.tree), type, true);
                type.constants.add(constant);
                constants.put(entry, constant);
                type.starts.add(new Step(constant, entry.getInitializerExpression(), entry));
                scan(entry);
            } else if (declaration instanceof IrAnonymousInitializer block) {
                (type.isName || isOfCompanion(block) ? type.starts : type.makes).add(new Step(null, block.getBody(), block));
                scan(block);
            } else if (declaration instanceof IrFunction function) {
                function(type, function);
            } else {
                scan(declaration);
            }
        }

        private boolean isOfCompanion(IrDeclaration member) {
            return member.getParent() instanceof IrClass in && names.contains(in);
        }

        private void function(TypeInfo type, IrFunction function) {
            if (function instanceof IrSimpleFunction inherited && inherited.isFakeOverride()
                    || function instanceof IrConstructor && (type.isName || isOfCompanion(function))) {
                return;
            }
            MethodInfo info = add(type, function, name(function));
            in(info, info.name, function);
        }

        private MethodInfo add(TypeInfo type, IrFunction function, String name) {
            boolean added = !(function instanceof IrConstructor) && !function.getOrigin().equals(IrDeclarationOrigin.Companion.getDEFINED())
                    && !function.getOrigin().equals(IrDeclarationOrigin.Companion.getDEFAULT_PROPERTY_ACCESSOR())
                    && !function.getOrigin().equals(IrDeclarationOrigin.Companion.getDELEGATED_PROPERTY_ACCESSOR());
            MethodInfo info = new MethodInfo(function, type, name, added);
            (added ? type.added : type.methods).add(info);
            methods.put(function, info);
            return info;
        }

        private void in(MethodInfo info, String name, IrElement code) {
            MethodInfo around = method;
            method = info;
            path.addLast(name);
            children(code);
            path.removeLast();
            method = around;
        }

        private void property(TypeInfo type, IrProperty property) {
            if (property.isFakeOverride()) {
                return;
            }
            IrField field = property.getBackingField();
            String name = property.getName().asString();
            if (field != null) {
                boolean isStatic = type.isName || isOfCompanion(property);
                FieldInfo info = new FieldInfo(name, property, property, field.getType(), type, isStatic);
                info.isParameter = info.initializer() == null && field.getInitializer() != null;
                type.fields.add(info);
                fields.put(property, info);
                if (info.initializer() != null && info.constant() == null) {
                    (isStatic ? type.starts : type.makes).add(new Step(info, info.initializer(), property));
                }
                path.addLast(name);
                scan(field.getInitializer());
                path.removeLast();
            }
            for (IrSimpleFunction accessor : accessors(property)) {
                in(add(type, accessor, name(accessor)), name, accessor);
            }
        }

        @Override
        public void visitVariable(IrVariable tree) {
            path.addLast(tree.getName().asString());
            children(tree);
            path.removeLast();
        }

        @Override
        public void visitSimpleFunction(IrSimpleFunction tree) {
            boolean named = !tree.getName().isSpecial();
            if (named) {
                path.addLast(tree.getName().asString());
            }
            children(tree);
            if (named) {
                path.removeLast();
            }
        }

        @Override
        public void visitClass(IrClass tree) {
            TypeInfo outer = open.peek();
            if (outer.depth >= MAX_NESTING) {
                report.unsupported(unit, tree.getStartOffset(), "types nested more than " + MAX_NESTING + " deep");
                return;
            }
            if (tree.isCompanion() && names.contains(tree)) {
                // What it has are members of the class around it.
                byTree.put(tree, outer);
                path.addLast(tree.getName().asString());
                members(outer, tree.getDeclarations());
                path.removeLast();
                return;
            }
            TypeInfo info = info(tree, outer);
            taken.add(info.binaryName);
            declared.add(info);
            byTree.put(tree, info);
            MethodInfo around = method;
            Deque<String> outerPath = new ArrayDeque<>(path);
            method = null;
            path.clear();
            open.push(info);
            if (Objects.isNamed(tree) && !info.isName) {
                info.instance = new FieldInfo("INSTANCE", null, tree, IrUtilsKt.getDefaultType(tree), info, true);
            }
            members(info, tree.getDeclarations());
            open.pop();
            path.addAll(outerPath);
            method = around;
        }

        private TypeInfo info(IrClass tree, TypeInfo outer) {
            String simple = tree.getName().asString();
            boolean isTop = tree.getParent() instanceof IrFile;
            String in = unit.tree.getPackageFqName().asString();
            boolean isName = names.contains(tree);
            if (isTop) {
                return new TypeInfo(tree, unit, simple, in.isEmpty() ? simple : in + "." + simple, null, null, isName);
            }
            if (isMember(tree)) {
                // A class in a companion object that is only a name keeps that in its own.
                String companion = tree.getParent() instanceof IrClass around && around.isCompanion() && names.contains(around)
                        ? around.getName().asString() + "." : "";
                return new TypeInfo(tree, unit, outer.name + "." + companion + simple,
                        outer.binaryName + "$" + companion.replace('.', '$') + simple, outer, null, isName);
            }
            if (tree.getKind() == ClassKind.ENUM_ENTRY) {
                return new TypeInfo(tree, unit, outer.name + "." + simple, outer.binaryName + "$" + simple, outer, null, false);
            }
            String start = outer.binaryName + "$" + String.join("$", path);
            if (tree.getName().isSpecial()) {
                int number = anonymous.merge(outer, 1, Integer::sum);
                String binary = start + (start.endsWith("$") ? "" : "$");
                return new TypeInfo(tree, unit, outer.name + "." + number, binary + numbered.merge(binary, 1, Integer::sum), outer, method, false);
            }
            int number = 1;
            while (!taken.add(outer.name + "." + number + simple + " in " + unit.file)) {
                number++;
            }
            return new TypeInfo(tree, unit, outer.name + "." + number + simple, start + (start.endsWith("$") ? "" : "$") + simple, outer, method, isName);
        }
    }

    // Names.

    /** Whether the class is declared in a class or a file itself. The parent of one in an init block is the class too. */
    private static boolean isMember(IrClass type) {
        return type.getParent() instanceof IrFile || type.getParent() instanceof IrClass in && in.getDeclarations().contains(type);
    }

    private static String jvmName(List<? extends org.jetbrains.kotlin.ir.expressions.IrAnnotation> annotations) {
        for (org.jetbrains.kotlin.ir.expressions.IrAnnotation each : annotations) {
            if (IrUtilsKt.isAnnotation(each, JVM_NAME) && each.getArguments().get(0) instanceof IrConst given) {
                return (String) given.getValue();
            }
        }
        return null;
    }

    /** The name the method has on the JVM: {@code getArea} for the getter of {@code area}. */
    private static String name(IrFunction function) {
        if (function instanceof IrConstructor made) {
            String name = IrUtilsKt.getParentAsClass(made).getName().asString();
            return IrUtilsKt.getParentAsClass(made).getName().isSpecial() ? "" : name;
        }
        String given = jvmName(function.getAnnotations());
        IrPropertySymbol symbol = ((IrSimpleFunction) function).getCorrespondingPropertySymbol();
        if (given != null || symbol == null) {
            return given != null ? given : function.getName().asString();
        }
        boolean sets = symbol.getOwner().getSetter() == function;
        return accessor(symbol.getOwner().getName().asString(), sets);
    }

    /** {@code getArea} and {@code setArea}, {@code isOpen} and {@code setOpen}. */
    static String accessor(String property, boolean sets) {
        boolean asks = property.length() > 2 && property.startsWith("is") && !Character.isLowerCase(property.charAt(2));
        if (asks) {
            return sets ? "set" + property.substring(2) : property;
        }
        char first = property.charAt(0);
        String rest = first >= 'a' && first <= 'z' ? (char) (first - 'a' + 'A') + property.substring(1) : property;
        return (sets ? "set" : "get") + rest;
    }

    /** {@code add(int,java.lang.String)}: tells the overloads of a class apart. */
    private String signature(MethodInfo method) {
        return method.name + "(" + String.join(",", method.parameters().stream().map(p -> types.erased(p.getType())).toList()) + ")";
    }

    // What stands for what.

    private void linkSupertypes(TypeInfo info) {
        if (info.isFile()) {
            return;
        }
        for (IrClass above : Types.supertypes(info.tree)) {
            TypeInfo target = type(above);
            if (target != null && target.tree == above) {
                info.above.add(target);
                target.below.add(info);
            }
        }
    }

    private void linkOverrides(TypeInfo info) {
        for (MethodInfo method : info.allMethods()) {
            if (method.tree instanceof IrSimpleFunction function) {
                overridden(function).forEach(over -> link(method, over));
            }
        }
        if (info.isFile() || info.isInterface()) {
            return;
        }
        // A class may take the method an interface asks for from its superclass,
        // which does not know the interface.
        List<IrSimpleFunction> inherited = new ArrayList<>();
        for (IrDeclaration each : info.tree.getDeclarations()) {
            if (each instanceof IrSimpleFunction function && function.isFakeOverride()) {
                inherited.add(function);
            } else if (each instanceof IrProperty property && property.isFakeOverride()) {
                inherited.addAll(accessors(property));
            }
        }
        for (IrSimpleFunction each : inherited) {
            IrFunction real = target(each);
            if (((IrSimpleFunction) real).getModality() == Modality.ABSTRACT) {
                continue;
            }
            MethodInfo method = methods.get(real);
            for (IrSimpleFunction over : overridden(each)) {
                MethodInfo asked = methods.get(over);
                if (over == real || asked == null || !asked.isAbstract() && asked.owner.isInterface() == isInterface(real)) {
                    continue;
                }
                if (method != null) {
                    link(method, over);
                } else if (!isProject(real)) {
                    asked.givenByLibrary.add((IrSimpleFunction) real);
                }
            }
        }
    }

    private static boolean isInterface(IrFunction method) {
        return method.getParent() instanceof IrClass in && in.getKind() == ClassKind.INTERFACE;
    }

    /** Every method above it with a declaration of its own. */
    static Collection<IrSimpleFunction> overridden(IrSimpleFunction function) {
        Set<IrSimpleFunction> all = new LinkedHashSet<>();
        Deque<IrSimpleFunctionSymbol> queue = new ArrayDeque<>(function.getOverriddenSymbols());
        Set<IrSimpleFunctionSymbol> seen = new HashSet<>();
        while (!queue.isEmpty()) {
            IrSimpleFunctionSymbol each = queue.poll();
            if (seen.add(each)) {
                if (!each.getOwner().isFakeOverride()) {
                    all.add(each.getOwner());
                }
                queue.addAll(each.getOwner().getOverriddenSymbols());
            }
        }
        return all;
    }

    private void link(MethodInfo method, IrSimpleFunction over) {
        if (over == method.tree || !method.overrides.add(over)) {
            return;
        }
        MethodInfo overridden = methods.get(over);
        if (overridden != null) {
            overridden.overriddenBy.add(method);
        } else {
            libraryOverrides.computeIfAbsent(over, o -> new ArrayList<>()).add(method);
        }
    }

    /** An accessor that only reads or sets the field, and that nothing else stands for or asks for, is no method. */
    private void dropAccessors(TypeInfo info) {
        for (MethodInfo method : List.copyOf(info.methods)) {
            boolean isField = method.isDefault() && !method.isOpen() && method.overrides.isEmpty() && !info.isInterface();
            if (isField) {
                info.methods.remove(method);
                methods.remove(method.tree);
            }
        }
    }

    /** Whether code of the program stands for a method of the libraries. */
    boolean isReplaced(IrFunction method) {
        return libraryOverrides.getOrDefault(target(method), List.of()).stream().anyMatch(m -> !m.isAdded);
    }

    /** {@code super(..)} or {@code this(..)} of a constructor; null when it has none. */
    static IrFunctionAccessExpression constructorCall(IrConstructor constructor) {
        if (constructor.getBody() != null) {
            for (IrElement each : IrUtilsKt.getStatements(constructor.getBody())) {
                if (each instanceof IrDelegatingConstructorCall || each instanceof IrEnumConstructorCall) {
                    return (IrFunctionAccessExpression) each;
                }
            }
        }
        return null;
    }

    static boolean isPrivate(DescriptorVisibility visibility) {
        return DescriptorVisibilities.isPrivate(visibility);
    }

    /** The name a value is known by, without the marks the compiler puts around its own. */
    static String plainName(IrDeclarationWithName value) {
        String name = value.getName().asString();
        return name.startsWith("<") ? name.substring(1, name.length() - 1) : name;
    }

    /** Whether a call runs the method it names and no other: on {@code super}, of a private or a static one. */
    boolean isExact(IrFunctionAccessExpression call, MethodInfo method) {
        return method.isStatic() || method.isConstructor() || isPrivate(method.tree.getVisibility())
                || call instanceof IrCall plain && plain.getSuperQualifierSymbol() != null;
    }
}
