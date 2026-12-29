import com.sun.source.tree.BlockTree;
import com.sun.source.tree.ClassTree;
import com.sun.source.tree.ExpressionTree;
import com.sun.source.tree.ImportTree;
import com.sun.source.tree.MemberSelectTree;
import com.sun.source.tree.NewClassTree;
import com.sun.source.tree.Tree;
import com.sun.source.tree.VariableTree;
import java.util.ArrayList;
import java.util.Collection;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import java.util.Set;
import java.util.TreeSet;
import javax.lang.model.element.Element;
import javax.lang.model.element.ElementKind;
import javax.lang.model.element.ExecutableElement;
import javax.lang.model.element.Modifier;
import javax.lang.model.element.NestingKind;
import javax.lang.model.element.TypeElement;
import javax.lang.model.element.TypeParameterElement;
import javax.lang.model.element.VariableElement;
import javax.lang.model.type.TypeMirror;

/** Writes the declarations of the project as the IR has them (docs/ir.md). */
final class Items {
    private final Json json;
    private final Project project;
    private final Shapes shapes;
    private final Construction construction;
    private final Flow flow;
    private final Statics statics;
    private final Calls calls;
    private final Changes changes;
    private final Nesting nesting;

    Items(Json json, Project project, Shapes shapes, Construction construction, Flow flow, Statics statics, Calls calls,
            Changes changes, Nesting nesting) {
        this.json = json;
        this.project = project;
        this.shapes = shapes;
        this.construction = construction;
        this.flow = flow;
        this.statics = statics;
        this.calls = calls;
        this.changes = changes;
        this.nesting = nesting;
    }

    void write() {
        Map<Source.Unit, List<Project.TypeInfo>> byFile = new HashMap<>();
        project.declared.forEach(t -> byFile.computeIfAbsent(t.unit, u -> new ArrayList<>()).add(t));
        for (Source.Unit unit : project.source.units) {
            json.open('{').field("file", unit.file()).key("imports").open('[');
            unit.tree().getImports().stream().filter(i -> !Modern.isModule(i)).forEach(this::imported);
            json.close(']').key("items").open('[');
            byFile.getOrDefault(unit, List.of()).forEach(this::type);
            json.close(']').key("statements").open('[').close(']');
            if (unit.tree().getPackageName() != null) {
                String name = unit.tree().getPackageName().toString();
                int slash = unit.file().lastIndexOf('/');
                json.key("package").open('{').field("dir", slash < 0 ? "" : unit.file().substring(0, slash))
                        .field("name", name.substring(name.lastIndexOf('.') + 1)).field("path", name).close('}');
            }
            json.close('}');
        }
    }

    private void imported(ImportTree tree) {
        MemberSelectTree select = (MemberSelectTree) tree.getQualifiedIdentifier();
        String name = select.getIdentifier().toString();
        boolean all = name.equals("*");
        ExpressionTree from = all || tree.isStatic() ? select.getExpression() : select;
        TypeElement type = project.elements.getTypeElement(from.toString());
        Project.TypeInfo info = project.type(type);
        json.open('{').field("from", from.toString()).field("file", info == null ? null : info.unit.file()).key("names").open('[');
        if (!all) {
            json.open('{').field("name", name).field("alias", name).field("type_only", !tree.isStatic()).close('}');
        }
        json.close(']').close('}');
    }

    private void type(Project.TypeInfo type) {
        boolean isInterface = type.isInterface();
        json.open('{').field("item", isInterface ? "interface" : "class").field("name", type.name);
        json.field("exported", type.element.getModifiers().contains(Modifier.PUBLIC));
        params(type.element.getTypeParameters());
        if (!isInterface) {
            TypeMirror above = type.element.getSuperclass();
            json.key("extends");
            if (Project.isNone(above) || type.isRecord() || type.isEnum()) {
                json.nothing();
            } else {
                shapes.write(json, shapes.supertype(type.element, above));
            }
            json.strings("error_chain", errorChain(type.element));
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
        snippet(type.unit, type.tree);
        jvm(type);
        json.close('}');
    }

    /** The names of the classes above an exception, up to Throwable. */
    private List<String> errorChain(TypeElement type) {
        List<String> chain = new ArrayList<>();
        for (TypeElement at = type; project.isThrowable(at) && !at.getQualifiedName().contentEquals("java.lang.Throwable");) {
            at = Project.element(at.getSuperclass());
            chain.add(binaryName(at));
        }
        return chain;
    }

    private String binaryName(TypeElement type) {
        return project.elements.getBinaryName(type).toString();
    }

    private void params(List<? extends TypeParameterElement> params) {
        json.strings("type_params", params.stream().map(p -> p.getSimpleName().toString()).toList());
    }

    /** The bounds of the type parameters that have some. */
    private void bounds(List<? extends TypeParameterElement> params) {
        List<? extends TypeParameterElement> bound = params.stream().filter(p -> !p.getBounds().stream().allMatch(Project::isNone)).toList();
        if (!bound.isEmpty()) {
            json.key("type_bounds").open('[');
            for (TypeParameterElement param : bound) {
                json.open('{').field("name", param.getSimpleName().toString()).key("bounds").open('[');
                shapes.boundsOf(param).forEach(b -> shapes.write(json, b.at(Graph.NONE)));
                json.close(']').close('}');
            }
            json.close(']');
        }
    }

    private void snippet(Source.Unit unit, Tree tree) {
        long start = unit.start(tree);
        long end = Math.max(start, unit.end(tree));
        if (end == start && tree instanceof ClassTree type) {
            // The class of a file that declares none: the text is that of its members.
            List<? extends Tree> members = type.getMembers().stream().filter(m -> unit.end(m) > unit.start(m)).toList();
            start = members.stream().mapToLong(unit::start).min().orElse(start);
            end = members.stream().mapToLong(unit::end).max().orElse(end);
        }
        int line = unit.line(start);
        json.key("snippet").open('{').key("span").open('{').field("line", line).field("column", unit.column(start))
                .field("end_line", end > start ? unit.line(end - 1) : line).close('}').field("source", unit.text(start, end)).close('}');
    }

    private void fields(Project.TypeInfo type) {
        for (Tree member : type.tree.getMembers()) {
            if (member instanceof VariableTree tree && project.element(type.unit, tree) instanceof VariableElement field
                    && field.getKind() == ElementKind.FIELD) {
                field(type, tree, field);
            }
        }
    }

    private void field(Project.TypeInfo type, VariableTree tree, VariableElement field) {
        Set<Modifier> modifiers = field.getModifiers();
        String initializer = tree.getInitializer() == null ? null : type.unit.text(tree.getInitializer());
        json.open('{').field("name", field.getSimpleName().toString()).key("ty");
        shapes.write(json, flow.declared(field));
        json.field("optional", false).field("readonly", modifiers.contains(Modifier.FINAL)).field("is_static", modifiers.contains(Modifier.STATIC))
                .field("private", modifiers.contains(Modifier.PRIVATE)).field("initializer", initializer).flag("mutated", changes.isMutated(field));
        literal(field.getConstantValue());
        json.close('}');
    }

    /** The value of a compile-time constant; NaN and the infinities have no JSON number and are their names. */
    private void literal(Object value) {
        if (value == null) {
            return;
        }
        json.key("literal");
        if (value instanceof Double number && !Double.isFinite(number) || value instanceof Float real && !Float.isFinite(real)) {
            json.value(value.toString());
        } else if (value instanceof String text) {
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
        json.field("is_static", method.isStatic()).field("private", method.element.getModifiers().contains(Modifier.PRIVATE))
                .field("mutates_this", changes.setsOwnField(method)).close('}');
    }

    private void function(Project.MethodInfo method) {
        ExecutableElement element = method.element;
        CallGraph.Unit unit = calls.anyOf(method);
        String name = method.isConstructor() ? method.owner.element.getSimpleName().toString() : element.getSimpleName().toString();
        json.open('{').field("name", name).field("exported", element.getModifiers().contains(Modifier.PUBLIC));
        params(element.getTypeParameters());
        json.key("params").open('[');
        List<? extends VariableElement> params = element.getParameters();
        for (int i = 0; i < params.size(); i++) {
            json.open('{').field("name", params.get(i).getSimpleName().toString()).key("ty");
            shapes.write(json, flow.declared(params.get(i)));
            json.field("optional", false).field("rest", element.isVarArgs() && i == params.size() - 1).field("default", null)
                    .field("pattern", null).field("mutated", false).close('}');
        }
        json.close(']').key("returns");
        shapes.write(json, flow.result(element));
        json.field("generator", false).field("is_async", false).field("arrow", false).field("throws", !unit.raises.isEmpty());
        snippet(method.owner.unit, method.tree);
        json.optional("raises", names(unit.raises)).optional("throws_because", unit.because);
        writes(method.owner.unit, method.tree);
        json.key("jvm").open('{').field("signature", method.signature);
        bounds(element.getTypeParameters());
        modifiers(element);
        json.optional("declared_throws", element.getThrownTypes().stream().map(this::thrown).toList());
        json.optional("traps", names(calls.of(method).traps));
        json.optional("overrides", method.overrides.stream().map(this::path).sorted().toList());
        json.flag("overridden", method.isReplaced()).flag("compact", project.isCompact(method))
                .flag("implicit", project.isImplicit(method))
                .flag("leaks_this", method.isConstructor() && construction.givesOut(method)).close('}').close('}');
    }

    private String thrown(TypeMirror type) {
        TypeElement element = Project.element(type);
        return element == null ? type.toString() : binaryName(element);
    }

    /** {@code Main.Shape.area()} of the project, {@code java.lang.Object.toString()} of the JDK. */
    private String path(ExecutableElement method) {
        Project.MethodInfo info = project.method(method);
        TypeElement owner = (TypeElement) method.getEnclosingElement();
        return info != null ? info.path() : owner.getQualifiedName() + "." + project.library.signature(method);
    }

    private Collection<String> names(Set<TypeElement> exceptions) {
        Set<String> names = new TreeSet<>();
        exceptions.forEach(e -> names.add(binaryName(e)));
        return names;
    }

    private void writes(Source.Unit unit, Tree code) {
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

    private void modifiers(Element element) {
        json.strings("modifiers", element.getModifiers().stream().map(Modifier::toString).toList());
    }

    // What only the JVM languages have.

    private void jvm(Project.TypeInfo type) {
        String kind = type.isEnum() ? "enum" : type.isRecord() ? "record" : type.isInterface() ? "interface" : "class";
        json.key("jvm").open('{').field("kind", kind).field("binary_name", type.binaryName);
        modifiers(type.element);
        bounds(type.element.getTypeParameters());
        types("implements", type.element.getInterfaces().stream().map(i -> shapes.supertype(type.element, i)).toList());
        types("permits", type.element.getPermittedSubclasses().stream().map(shapes::fresh).toList());
        if (type.outer != null) {
            json.key("outer");
            reference(type.outer);
        }
        json.flag("holds_outer", nesting.holdsOuter(type)).optional("local", type.method == null ? null : type.method.signature)
                .flag("anonymous", type.element.getNestingKind() == NestingKind.ANONYMOUS);
        captures(type);
        json.flag("changed", !changes.because(type).isEmpty()).optional("changed_because", changes.because(type))
                .flag("identity", changes.hasIdentity(type)).flag("lambda", calls.isLambda(type));
        if (type.isEnum()) {
            constants(type);
        }
        if (type.isInterface() && !type.fields().isEmpty()) {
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
        json.close('}');
    }

    private void types(String name, List<Shapes.Shape> types) {
        if (!types.isEmpty()) {
            json.key(name).open('[');
            types.forEach(t -> shapes.write(json, t));
            json.close(']');
        }
    }

    private void reference(Project.TypeInfo type) {
        json.open('{').field("name", type.name).field("file", type.unit.file()).close('}');
    }

    private void captures(Project.TypeInfo type) {
        Set<VariableElement> all = nesting.captures(type);
        if (!all.isEmpty()) {
            json.key("captures").open('[');
            for (VariableElement variable : all) {
                json.open('{').field("name", variable.getSimpleName().toString()).key("ty");
                shapes.write(json, flow.declared(variable));
                json.close('}');
            }
            json.close(']');
        }
    }

    private void constants(Project.TypeInfo type) {
        json.key("constants").open('[');
        for (Tree member : type.tree.getMembers()) {
            if (member instanceof VariableTree constant && project.element(type.unit, member).getKind() == ElementKind.ENUM_CONSTANT) {
                NewClassTree made = (NewClassTree) constant.getInitializer();
                Project.TypeInfo body = made.getClassBody() == null ? null : project.type(project.element(type.unit, made.getClassBody()));
                json.open('{').field("name", constant.getName().toString()).field("source", type.unit.text(constant))
                        .field("line", type.unit.line(constant)).optional("body", body == null ? null : body.name).close('}');
            }
        }
        json.close(']');
    }

    /** The steps that run when the class is first used and when an object is made, in order. */
    private void starts(Project.TypeInfo type) {
        List<Tree> first = statics.steps(type);
        List<Tree> each = new ArrayList<>();
        for (Tree member : type.tree.getMembers()) {
            boolean field = member instanceof VariableTree variable && variable.getInitializer() != null
                    && !project.element(type.unit, variable).getModifiers().contains(Modifier.STATIC);
            if (field || member instanceof BlockTree block && !block.isStatic()) {
                each.add(member);
            }
        }
        steps(type, "static_init", first);
        if (!first.isEmpty()) {
            json.flag("static_plain", statics.isPlain(type));
            CallGraph.Unit unit = calls.startOf(type);
            Set<String> raises = new TreeSet<>(names(unit.raises));
            raises.addAll(names(unit.traps));
            json.optional("static_raises", raises);
        }
        steps(type, "instance_init", each);
    }

    private void steps(Project.TypeInfo type, String name, List<Tree> steps) {
        if (!steps.isEmpty()) {
            json.key(name).open('[');
            for (Tree step : steps) {
                json.open('{').optional("field", step instanceof VariableTree field ? field.getName().toString() : null);
                snippet(type.unit, step);
                writes(type.unit, step);
                json.close('}');
            }
            json.close(']');
        }
    }
}
