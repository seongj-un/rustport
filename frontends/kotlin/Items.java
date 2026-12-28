import java.util.ArrayList;
import java.util.Collection;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import java.util.Set;
import java.util.TreeSet;
import javax.lang.model.element.TypeElement;
import org.jetbrains.kotlin.descriptors.ClassKind;
import org.jetbrains.kotlin.descriptors.DescriptorVisibilities;
import org.jetbrains.kotlin.descriptors.DescriptorVisibility;
import org.jetbrains.kotlin.descriptors.Modality;
import org.jetbrains.kotlin.ir.IrElement;
import org.jetbrains.kotlin.ir.declarations.IrClass;
import org.jetbrains.kotlin.ir.declarations.IrConstructor;
import org.jetbrains.kotlin.ir.declarations.IrEnumEntry;
import org.jetbrains.kotlin.ir.declarations.IrFile;
import org.jetbrains.kotlin.ir.declarations.IrFunction;
import org.jetbrains.kotlin.ir.declarations.IrParameterKind;
import org.jetbrains.kotlin.ir.declarations.IrProperty;
import org.jetbrains.kotlin.ir.declarations.IrSimpleFunction;
import org.jetbrains.kotlin.ir.declarations.IrTypeParameter;
import org.jetbrains.kotlin.ir.declarations.IrValueDeclaration;
import org.jetbrains.kotlin.ir.declarations.IrValueParameter;
import org.jetbrains.kotlin.ir.expressions.IrAnnotation;
import org.jetbrains.kotlin.ir.expressions.IrClassReference;
import org.jetbrains.kotlin.ir.expressions.IrExpression;
import org.jetbrains.kotlin.ir.expressions.IrFunctionAccessExpression;
import org.jetbrains.kotlin.ir.expressions.IrVararg;
import org.jetbrains.kotlin.ir.expressions.IrVarargElement;
import org.jetbrains.kotlin.ir.symbols.IrClassSymbol;
import org.jetbrains.kotlin.ir.types.IrType;
import org.jetbrains.kotlin.ir.util.IrUtilsKt;

/** Writes the declarations of the project as the IR has them (docs/ir.md): as Java's do where they mean the same. */
final class Items {
    private final Json json;
    private final Project project;
    private final Types types;
    private final Construction construction;
    private final Flow flow;
    private final Statics statics;
    private final Calls calls;
    private final Changes changes;
    private final Nesting nesting;

    Items(Json json, Project project, Construction construction, Flow flow, Statics statics, Calls calls, Changes changes, Nesting nesting) {
        this.json = json;
        this.project = project;
        this.types = project.types;
        this.construction = construction;
        this.flow = flow;
        this.statics = statics;
        this.calls = calls;
        this.changes = changes;
        this.nesting = nesting;
    }

    void write() {
        Map<Unit, List<Project.TypeInfo>> byFile = new HashMap<>();
        project.declared.forEach(t -> byFile.computeIfAbsent(t.unit, u -> new ArrayList<>()).add(t));
        for (Unit unit : project.units) {
            json.open('{').field("file", unit.file).key("imports").open('[');
            unit.imports().forEach(this::imported);
            json.close(']').key("items").open('[');
            byFile.getOrDefault(unit, List.of()).forEach(this::type);
            json.close(']').key("statements").open('[').close(']');
            String name = unit.tree.getPackageFqName().asString();
            if (!name.isEmpty()) {
                int slash = unit.file.lastIndexOf('/');
                json.key("package").open('{').field("dir", slash < 0 ? "" : unit.file.substring(0, slash))
                        .field("name", name.substring(name.lastIndexOf('.') + 1)).field("path", name).close('}');
            }
            json.close('}');
        }
    }

    // Imports.

    /** A class by its name; a function or property from the class it is in on the JVM, from its package in a library. */
    private void imported(Unit.Import tree) {
        if (tree.isAll()) {
            imported(tree.name(), project.named(tree.name()), null, tree);
            return;
        }
        Project.TypeInfo type = project.named(tree.name());
        IrClass library = type == null ? project.find(tree.name()) : null;
        if (type != null || library != null) {
            imported(type != null ? tree.name() : types.name(library), type, true, tree);
            return;
        }
        int dot = tree.name().lastIndexOf('.');
        String in = dot < 0 ? "" : tree.name().substring(0, dot);
        List<Project.TypeInfo> files = project.filesWith(in, tree.name().substring(dot + 1));
        if (files.isEmpty()) {
            imported(in, project.named(in), false, tree);
        }
        files.forEach(f -> imported(f.binaryName, f, false, tree));
    }

    private void imported(String from, Project.TypeInfo type, Boolean isType, Unit.Import tree) {
        json.open('{').field("from", from).field("file", type == null ? null : type.unit.file).key("names").open('[');
        if (isType != null) {
            json.open('{').field("name", tree.name().substring(tree.name().lastIndexOf('.') + 1)).field("alias", tree.alias())
                    .field("type_only", isType.booleanValue()).close('}');
        }
        json.close(']').close('}');
    }

    // Types.

    private void type(Project.TypeInfo type) {
        boolean isInterface = type.isInterface();
        List<String> modifiers = modifiers(type);
        json.open('{').field("item", isInterface ? "interface" : "class").field("name", type.name);
        json.field("exported", modifiers.contains("public"));
        params(type.isFile() ? List.of() : type.tree.getTypeParameters());
        if (!isInterface) {
            IrType above = above(type);
            json.key("extends");
            if (above == null) {
                json.nothing();
            } else {
                types.write(json, above);
            }
            json.strings("error_chain", errorChain(type));
        }
        json.key("fields").open('[');
        if (!isInterface) {
            fields(type);
        }
        json.close(']');
        if (!isInterface) {
            json.key("constructor").nothing();
        }
        List<Project.MethodInfo> methods = type.methods.stream().filter(m -> !m.isConstructor()).toList();
        if (!isInterface || !methods.isEmpty()) {
            json.key("methods").open('[');
            methods.forEach(this::method);
            json.close(']');
        }
        if (type.isFile()) {
            snippet(type.unit, 0, type.unit.text.length());
        } else {
            snippet(type.unit, type.unit.start(type.tree), type.unit.end(type.tree));
        }
        jvm(type, modifiers);
        json.close('}');
    }

    /** The class it names above it; null for that of every object, and for an enum. */
    private IrType above(Project.TypeInfo type) {
        for (IrType each : type.isFile() || type.isEnum() ? List.<IrType>of() : type.tree.getSuperTypes()) {
            IrClass above = Types.classOf(each);
            if (above != null && above.getKind() != ClassKind.INTERFACE && !types.name(above).equals(Types.OBJECT)) {
                return each;
            }
        }
        return null;
    }

    /** The names of the classes above an exception, up to Throwable. */
    private List<String> errorChain(Project.TypeInfo type) {
        List<String> chain = new ArrayList<>();
        IrClass at = type.isThrowable(project) ? type.tree : null;
        while (at != null && !types.name(at).equals("java.lang.Throwable")) {
            at = Types.supertypes(at).stream().filter(t -> t.getKind() != ClassKind.INTERFACE).findFirst().orElse(null);
            if (at != null) {
                chain.add(binaryName(at));
            }
        }
        return chain;
    }

    private String binaryName(IrClass type) {
        Project.TypeInfo info = project.type(type);
        return info != null ? info.binaryName : types.binaryName(type);
    }

    private void params(List<IrTypeParameter> params) {
        json.strings("type_params", params.stream().map(p -> p.getName().asString()).toList());
    }

    /** The bounds of the type parameters that have some. */
    private void bounds(List<IrTypeParameter> params) {
        List<IrTypeParameter> bound = params.stream().filter(p -> p.getSuperTypes().stream().anyMatch(this::isBound)).toList();
        if (!bound.isEmpty()) {
            json.key("type_bounds").open('[');
            for (IrTypeParameter param : bound) {
                json.open('{').field("name", param.getName().asString()).key("bounds").open('[');
                param.getSuperTypes().stream().filter(this::isBound).forEach(b -> types.write(json, b));
                json.close(']').close('}');
            }
            json.close(']');
        }
    }

    private boolean isBound(IrType type) {
        return Types.parameter(type) != null || !Types.OBJECT.equals(types.name(type));
    }

    private void snippet(Unit unit, int start, int end) {
        int line = unit.line(start);
        json.key("snippet").open('{').key("span").open('{').field("line", line).field("column", unit.column(start))
                .field("end_line", end > start ? unit.line(end - 1) : line).close('}')
                .field("source", end > start ? unit.text.substring(start, end) : "").close('}');
    }

    /** {@code public}, {@code static}, .., in the order of Java's compiler: what the class file has, or would for a type in a type. */
    private List<String> modifiers(Project.TypeInfo type) {
        List<String> all = new ArrayList<>();
        if (type.isFile()) {
            return List.of("public", "final");
        }
        IrClass tree = type.tree;
        boolean isTop = tree.getParent() instanceof IrFile;
        visibility(tree.getVisibility(), isTop, all);
        boolean isSealed = tree.getModality() == Modality.SEALED;
        if (tree.getModality() == Modality.ABSTRACT || isSealed || type.isInterface()) {
            all.add("abstract");
        }
        if (!type.isLocal() && tree.getParent() instanceof IrClass && !tree.isInner() && !type.isConstant()) {
            all.add("static");
        }
        if (isSealed) {
            all.add("sealed");
        }
        if (tree.getModality() == Modality.FINAL) {
            all.add("final");
        }
        return all;
    }

    /** What is internal is public on the JVM; a private class of a file is one of its package. */
    private static void visibility(DescriptorVisibility visibility, boolean isTopClass, List<String> all) {
        if (visibility.equals(DescriptorVisibilities.PUBLIC) || visibility.equals(DescriptorVisibilities.INTERNAL)) {
            all.add("public");
        } else if (visibility.equals(DescriptorVisibilities.PROTECTED)) {
            all.add("protected");
        } else if (Project.isPrivate(visibility) && !isTopClass) {
            all.add("private");
        }
    }

    // Fields.

    private void fields(Project.TypeInfo type) {
        if (type.instance != null) {
            json.open('{').field("name", type.instance.name).key("ty");
            types.write(json, type.instance.type, false);
            json.field("optional", false).field("readonly", true).field("is_static", true).field("private", false).field("initializer", null).close('}');
        }
        type.fields.forEach(this::field);
    }

    private void field(Project.FieldInfo field) {
        IrExpression initializer = field.initializer();
        json.open('{').field("name", field.name).key("ty");
        types.write(json, field.type, flow.mayBeNull(field));
        json.field("optional", false).field("readonly", field.isFinal()).field("is_static", field.isStatic)
                .field("private", Project.isPrivate(field.property.getVisibility()))
                .field("initializer", initializer == null ? null : field.owner.unit.text(initializer)).flag("mutated", changes.isMutated(field));
        literal(field.constant());
        json.close('}');
    }

    /** The value of a compile-time constant; NaN and the infinities have no JSON and are left out. */
    private void literal(Object value) {
        if (value == null || value instanceof Double number && !Double.isFinite(number) || value instanceof Float real && !Float.isFinite(real)) {
            return;
        }
        json.key("literal");
        if (value instanceof String text) {
            json.value(text);
        } else if (value instanceof Boolean truth) {
            json.value(truth.booleanValue());
        } else if (value instanceof Character unit) {
            json.value((long) unit);
        } else {
            json.literal(value.toString());
        }
    }

    // Methods.

    private void method(Project.MethodInfo method) {
        json.open('{').key("function");
        function(method);
        json.field("is_static", method.isStatic()).field("private", Project.isPrivate(method.tree.getVisibility()))
                .field("mutates_this", changes.setsOwnField(method)).close('}');
    }

    private void function(Project.MethodInfo method) {
        CallGraph.Unit unit = calls.anyOf(method);
        List<String> modifiers = modifiers(method);
        json.open('{').field("name", method.name).field("exported", modifiers.contains("public"));
        params(method.isConstructor() ? List.of() : method.tree.getTypeParameters());
        json.key("params").open('[');
        method.parameters().forEach(p -> param(method, p));
        json.close(']').key("returns");
        IrType returns = method.tree.getReturnType();
        if (method.isConstructor() || Types.isUnit(returns)) {
            json.open('{').field("kind", "void").close('}');
        } else {
            types.write(json, returns, flow.resultMayBeNull(method.tree));
        }
        json.field("generator", false).field("is_async", false).field("arrow", false).field("throws", !unit.raises.isEmpty());
        text(method);
        json.optional("raises", names(unit.raises)).optional("throws_because", unit.because);
        writes(method.owner.unit, method.tree);
        json.key("jvm").open('{').field("signature", method.signature);
        bounds(method.isConstructor() ? List.of() : method.tree.getTypeParameters());
        json.strings("modifiers", modifiers);
        json.optional("declared_throws", thrown(method));
        json.optional("traps", names(calls.of(method).traps));
        json.optional("overrides", method.overrides.stream().map(this::path).sorted().toList());
        json.flag("overridden", method.isReplaced()).flag("implicit", isImplicit(method));
        if (method.isConstructor()) {
            json.flag("leaks_this", construction.givesOut(method));
            json.optional("sets", ((IrConstructor) method.tree).isPrimary()
                    ? method.owner.fields.stream().filter(f -> f.isParameter).map(f -> f.name).toList() : List.of());
        }
        json.flag("extension", method.tree.getParameters().stream().anyMatch(p -> p.getKind() == IrParameterKind.ExtensionReceiver));
        if (method.property() != null) {
            json.key("property").open('{').field("name", method.property().getName().asString())
                    .field("kind", method.isSetter() ? "set" : "get").close('}');
        }
        json.close('}').close('}');
    }

    private void param(Project.MethodInfo method, IrValueParameter param) {
        boolean isReceiver = param.getKind() == IrParameterKind.ExtensionReceiver;
        IrExpression otherwise = param.getDefaultValue() == null ? null : param.getDefaultValue().getExpression();
        json.open('{').field("name", isReceiver ? "this" : Project.plainName(param)).key("ty");
        types.write(json, param.getType(), flow.mayBeNull(param));
        json.field("optional", false).field("rest", param.getVarargElementType() != null)
                .field("default", otherwise == null ? null : method.owner.unit.text(otherwise)).field("pattern", null).field("mutated", false).close('}');
    }

    private static List<String> modifiers(Project.MethodInfo method) {
        List<String> all = new ArrayList<>();
        visibility(method.tree.getVisibility(), false, all);
        boolean isStatic = method.isStatic();
        boolean isPrivate = Project.isPrivate(method.tree.getVisibility());
        if (method.isAbstract()) {
            all.add("abstract");
        } else if (method.owner.isInterface() && !isStatic && !isPrivate) {
            all.add("default");
        }
        if (isStatic) {
            all.add("static");
        }
        if (method.tree instanceof IrSimpleFunction function && function.getModality() == Modality.FINAL && !method.owner.isInterface()) {
            all.add("final");
        }
        return all;
    }

    /** The exceptions of {@code @Throws}. */
    private List<String> thrown(Project.MethodInfo method) {
        List<String> all = new ArrayList<>();
        for (IrAnnotation each : method.tree.getAnnotations()) {
            String name = Types.kotlinName(IrUtilsKt.getParentAsClass(each.getSymbol().getOwner()));
            if (name.matches("kotlin\\.(jvm\\.)?Throws") && each.getArguments().get(0) instanceof IrVararg classes) {
                for (IrVarargElement type : classes.getElements()) {
                    if (type instanceof IrClassReference named && Types.classOf(named.getClassType()) != null) {
                        all.add(binaryName(Types.classOf(named.getClassType())));
                    }
                }
            }
        }
        return all;
    }

    /** {@code Shape.area()} of the project, {@code java.lang.Object.toString()} of a library. */
    private String path(IrSimpleFunction method) {
        Project.MethodInfo info = project.method(method);
        return info != null ? info.path() : project.library.path(method);
    }

    private static Collection<String> names(Set<TypeElement> exceptions) {
        Set<String> names = new TreeSet<>();
        exceptions.forEach(e -> names.add(((Named) e).text()));
        return names;
    }

    // The text of a function.

    /** What the compiler adds: an accessor of a property without one of its own, a constructor that is not in the text. */
    private static boolean isImplicit(Project.MethodInfo method) {
        return method.isDefault() || method.isConstructor() && constructorEnd(method) < 0;
    }

    private void text(Project.MethodInfo method) {
        Unit unit = method.owner.unit;
        if (method.isDefault()) {
            int at = unit.start(method.property());
            snippet(unit, at, at);
        } else if (!method.isConstructor()) {
            snippet(unit, unit.start(method.tree), unit.end(method.tree));
        } else {
            int end = constructorEnd(method);
            int start = end < 0 ? unit.start(method.owner.tree) : constructorStart(method);
            snippet(unit, start, Math.max(start, end));
        }
    }

    /** A secondary constructor is a declaration like any other. */
    private static boolean isInHeader(Project.MethodInfo constructor) {
        return ((IrConstructor) constructor.tree).isPrimary();
    }

    private static int constructorStart(Project.MethodInfo method) {
        Unit unit = method.owner.unit;
        if (!isInHeader(method)) {
            return unit.start(method.tree);
        }
        int open = unit.parameters(method.owner.tree);
        return open >= 0 ? unit.constructorKeyword(open) : unit.superCall(method.owner.tree);
    }

    /** -1 for a constructor that is not in the text: a class without parameters and without arguments for the one above. */
    private static int constructorEnd(Project.MethodInfo method) {
        Unit unit = method.owner.unit;
        if (!isInHeader(method)) {
            return unit.end(method.tree);
        }
        int end = unit.superCallEnd(method.owner.tree);
        int open = unit.parameters(method.owner.tree);
        return end >= 0 ? end : open >= 0 ? unit.close(open) : -1;
    }

    private void writes(Unit unit, IrElement code) {
        List<FileWrites.Write> all = FileWrites.in(project, unit, code);
        if (!all.isEmpty()) {
            json.key("file_modes").open('[');
            for (FileWrites.Write write : all) {
                json.open('{').field("call", write.call()).field("line", write.line()).field("options", write.options()).key("mode").nothing()
                        .flag("in_function_literal", write.inFunction()).field("bound", write.bound()).optional("target", write.target())
                        .flag("folder", write.folder()).close('}');
            }
            json.close(']');
        }
    }

    // What only the JVM languages have.

    private void jvm(Project.TypeInfo type, List<String> modifiers) {
        String kind = type.isEnum() ? "enum" : type.isData() ? "data" : type.isInterface() ? "interface" : "class";
        json.key("jvm").open('{').field("kind", kind).field("binary_name", type.binaryName).strings("modifiers", modifiers);
        if (!type.isFile()) {
            bounds(type.tree.getTypeParameters());
            types("implements", type.tree.getSuperTypes().stream().filter(t -> Types.classOf(t).getKind() == ClassKind.INTERFACE).toList());
            types("permits", type.tree.getSealedSubclasses().stream().map(IrClassSymbol::getOwner).map(IrUtilsKt::getDefaultType)
                    .map(t -> (IrType) t).toList());
        }
        if (type.outer != null) {
            json.key("outer").open('{').field("name", type.outer.name).field("file", type.outer.unit.file).close('}');
        }
        json.flag("holds_outer", nesting.holdsOuter(type)).optional("local", type.method == null ? null : type.method.signature)
                .flag("anonymous", type.isAnonymous());
        captures(type);
        json.flag("changed", !changes.because(type).isEmpty()).optional("changed_because", changes.because(type))
                .flag("identity", changes.hasIdentity(type));
        if (type.isEnum()) {
            constants(type);
        }
        if (type.isInterface() && !type.fields.isEmpty()) {
            json.key("fields").open('[');
            fields(type);
            json.close(']');
        }
        List<Project.MethodInfo> constructors = type.methods.stream().filter(Project.MethodInfo::isConstructor).toList();
        if (!constructors.isEmpty()) {
            json.key("constructors").open('[');
            constructors.forEach(this::function);
            json.close(']');
        }
        starts(type);
        json.flag("lambda", flow.isLambda(type)).flag("file", type.isFile()).flag("object", type.instance != null);
        json.optional("components", type.components().stream().map(f -> f.name).toList());
        json.close('}');
    }

    private void types(String name, List<IrType> types) {
        if (!types.isEmpty()) {
            json.key(name).open('[');
            types.forEach(t -> this.types.write(json, t));
            json.close(']');
        }
    }

    private void captures(Project.TypeInfo type) {
        Set<IrValueDeclaration> all = nesting.captures(type);
        if (!all.isEmpty()) {
            json.key("captures").open('[');
            for (IrValueDeclaration variable : all) {
                json.open('{').field("name", Project.plainName(variable)).key("ty");
                types.write(json, variable.getType(), flow.mayBeNull(variable));
                json.flag("changed", nesting.isSet(variable)).close('}');
            }
            json.close(']');
        }
    }

    private void constants(Project.TypeInfo type) {
        json.key("constants").open('[');
        for (Project.FieldInfo constant : type.constants) {
            IrEnumEntry entry = (IrEnumEntry) constant.tree;
            Project.TypeInfo body = project.type(entry.getCorrespondingClass());
            int start = type.unit.start(entry);
            json.open('{').field("name", constant.name).field("source", type.unit.text.substring(start, type.unit.end(entry)))
                    .field("line", type.unit.line(start)).optional("body", body == null ? null : body.name).close('}');
        }
        json.close(']');
    }

    /** The steps that run when the class is first used and when an object is made, in order. */
    private void starts(Project.TypeInfo type) {
        if (type.instance != null || !type.starts.isEmpty()) {
            json.key("static_init").open('[');
            type.starts.forEach(s -> step(type, s));
            if (type.instance != null) {
                int start = type.unit.start(type.tree);
                json.open('{').field("field", type.instance.name);
                snippet(type.unit, start, type.unit.header(type.tree));
                json.close('}');
            }
            json.close(']').flag("static_plain", statics.isPlain(type));
            CallGraph.Unit unit = calls.startOf(type);
            Set<String> raises = new TreeSet<>(names(unit.raises));
            raises.addAll(names(unit.traps));
            json.optional("static_raises", raises);
        }
        if (!type.makes.isEmpty()) {
            json.key("instance_init").open('[');
            type.makes.forEach(s -> step(type, s));
            json.close(']');
        }
    }

    private void step(Project.TypeInfo type, Project.Step step) {
        json.open('{').optional("field", step.field() == null ? null : step.field().name);
        int end = type.unit.end(step.tree());
        if (step.tree() instanceof IrProperty property) {
            // Its accessors are methods of their own.
            boolean hasAccessor = Project.accessors(property).stream().map(project::method).anyMatch(m -> m != null && !m.isDefault());
            end = hasAccessor ? type.unit.last(step.code()) : end;
        }
        snippet(type.unit, type.unit.start(step.tree()), end);
        writes(type.unit, step.code());
        json.close('}');
    }
}
