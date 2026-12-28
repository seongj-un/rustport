import com.sun.source.tree.ClassTree;
import com.sun.source.tree.MethodTree;
import com.sun.source.tree.Tree;
import com.sun.source.util.TreePath;
import com.sun.source.util.TreePathScanner;
import java.util.ArrayDeque;
import java.util.ArrayList;
import java.util.Deque;
import java.util.HashMap;
import java.util.LinkedHashSet;
import java.util.List;
import java.util.Map;
import java.util.Optional;
import java.util.Set;
import javax.lang.model.element.Element;
import javax.lang.model.element.ElementKind;
import javax.lang.model.element.ExecutableElement;
import javax.lang.model.element.Modifier;
import javax.lang.model.element.NestingKind;
import javax.lang.model.element.TypeElement;
import javax.lang.model.element.VariableElement;
import javax.lang.model.type.ArrayType;
import javax.lang.model.type.DeclaredType;
import javax.lang.model.type.TypeKind;
import javax.lang.model.type.TypeMirror;
import javax.lang.model.util.ElementFilter;
import javax.lang.model.util.Elements;
import javax.lang.model.util.Types;

/** The types and methods the project declares, and how they override. */
final class Project {
    /** Types nested deeper are not read: each holds the text of those inside it. */
    private static final int MAX_NESTING = 16;
    /** Methods of a map that compare its values too. */
    private static final Set<String> WHOLE_MAP = Set.of("containsValue", "equals", "hashCode", "putAll", "new");

    /** A class, record, enum or interface of the project. */
    static final class TypeInfo {
        final TypeElement element;
        final ClassTree tree;
        final Source.Unit unit;
        /** The name of its item: {@code Main.Item}, {@code Main.1Pair}, {@code Main.1}. */
        final String name;
        final String binaryName;
        /** The type around it. */
        final TypeInfo outer;
        /** The method whose body declares it; null for a member. */
        final MethodInfo method;
        final int depth;
        final List<MethodInfo> methods = new ArrayList<>();
        /** The project types it names after extends and implements, and those that name it. */
        final List<TypeInfo> above = new ArrayList<>();
        final List<TypeInfo> below = new ArrayList<>();

        TypeInfo(TypeElement element, ClassTree tree, Source.Unit unit, String binaryName, TypeInfo outer, MethodInfo method) {
            this.element = element;
            this.tree = tree;
            this.unit = unit;
            this.binaryName = binaryName;
            this.outer = outer;
            this.method = method;
            this.depth = outer == null ? 0 : outer.depth + 1;
            this.name = outer == null ? element.getSimpleName().toString()
                    : outer.name + "." + binaryName.substring(outer.binaryName.length() + 1);
        }

        boolean is(ElementKind kind) {
            return element.getKind() == kind;
        }

        /** The class of an enum constant with a body is an enum to the compiler; here it is a class. */
        boolean isEnum() {
            return element.getKind() == ElementKind.ENUM && element.getNestingKind() != NestingKind.ANONYMOUS;
        }

        boolean isRecord() {
            return element.getKind() == ElementKind.RECORD;
        }

        boolean isInterface() {
            return element.getKind().isInterface();
        }

        /** Declared in code: a local or an anonymous type. */
        boolean isLocal() {
            return Project.isLocal(element);
        }

        List<VariableElement> fields() {
            return ElementFilter.fieldsIn(element.getEnclosedElements());
        }

        /** The components' fields of a record, in order. */
        List<VariableElement> components() {
            return fields().stream().filter(f -> !f.getModifiers().contains(Modifier.STATIC)).toList();
        }

        /** Whether the method is the one a record has for a component. */
        boolean isAccessor(MethodInfo method) {
            return isRecord() && method.element.getParameters().isEmpty()
                    && components().stream().anyMatch(c -> c.getSimpleName().contentEquals(method.element.getSimpleName()));
        }

        @Override
        public String toString() {
            return name;
        }
    }

    /** A method or constructor with its declaration. */
    static final class MethodInfo {
        final ExecutableElement element;
        final MethodTree tree;
        final TypeInfo owner;
        String signature;
        /** What it overrides, in the project and in the JDK. */
        final Set<ExecutableElement> overrides = new LinkedHashSet<>();
        /** The project's methods that override it. */
        final List<MethodInfo> overriddenBy = new ArrayList<>();

        MethodInfo(ExecutableElement element, MethodTree tree, TypeInfo owner) {
            this.element = element;
            this.tree = tree;
            this.owner = owner;
        }

        boolean isConstructor() {
            return element.getKind() == ElementKind.CONSTRUCTOR;
        }

        boolean isStatic() {
            return element.getModifiers().contains(Modifier.STATIC);
        }

        /** Without the parameters: {@code Main.Shape.area}, {@code Main.Shape.new}. */
        String place() {
            return owner.name + "." + (isConstructor() ? "new" : element.getSimpleName());
        }

        /** As messages name it: {@code Main.Shape.area()}. */
        String path() {
            return owner.name + "." + signature;
        }
    }

    final Source source;
    final Elements elements;
    final Types types;
    final Library library;
    /** Outer types before the types in them, in the order of the text. */
    final List<TypeInfo> declared = new ArrayList<>();
    private final Map<TypeElement, TypeInfo> byElement = new HashMap<>();
    private final Map<ExecutableElement, MethodInfo> methods = new HashMap<>();
    /** The project's methods that override a method of the JDK. */
    final Map<ExecutableElement, List<MethodInfo>> libraryOverrides = new HashMap<>();
    private final Map<TypeElement, Map<String, List<ExecutableElement>>> membersByName = new HashMap<>();
    private final Map<TypeElement, Optional<ExecutableElement>> functional = new HashMap<>();
    private final Map<String, TypeElement> named = new HashMap<>();
    private final TypeElement object;

    Project(Source source) {
        this.source = source;
        this.elements = source.task.getElements();
        this.types = source.task.getTypes();
        this.library = new Library(types);
        this.object = elements.getTypeElement("java.lang.Object");
        for (Source.Unit unit : source.units) {
            new Index(unit).scan(unit.tree(), null);
        }
        methods.values().forEach(m -> m.signature = signature(m.element));
        declared.forEach(this::linkSupertypes);
        declared.forEach(this::linkOverrides);
    }

    TypeInfo type(Element element) {
        return element instanceof TypeElement type ? byElement.get(type) : null;
    }

    /** Null for a method the compiler adds to a record or an enum, and for one of the JDK. */
    MethodInfo method(Element element) {
        return element instanceof ExecutableElement method ? methods.get(method) : null;
    }

    /** What a tree names or declares; null when it names nothing. */
    Element element(Source.Unit unit, Tree tree) {
        return source.trees.getElement(new TreePath(new TreePath(unit.tree()), tree));
    }

    /** The type of an expression; null for a tree that has none. */
    TypeMirror typeOf(Source.Unit unit, Tree tree) {
        return source.trees.getTypeMirror(new TreePath(new TreePath(unit.tree()), tree));
    }

    /** A constructor the text does not have. */
    boolean isImplicit(MethodInfo method) {
        return elements.getOrigin(method.element) != Elements.Origin.EXPLICIT;
    }

    /** {@code record Range(int lo, int hi) { Range { .. } }}: the text has no parameters. */
    boolean isCompact(MethodInfo method) {
        if (!method.owner.isRecord() || !method.isConstructor() || isImplicit(method)) {
            return false;
        }
        String text = method.owner.unit.text(method.tree);
        int body = (int) (method.owner.unit.start(method.tree.getBody()) - method.owner.unit.start(method.tree));
        return text.substring(0, body).stripTrailing().endsWith(method.owner.element.getSimpleName().toString());
    }

    boolean isProject(Element member) {
        Element at = member;
        while (at != null && !(at instanceof TypeElement)) {
            at = at.getEnclosingElement();
        }
        return byElement.containsKey(at);
    }

    /** No superclass but Object. */
    static boolean isNone(TypeMirror superclass) {
        TypeElement element = element(superclass);
        return element == null || element.getQualifiedName().contentEquals("java.lang.Object");
    }

    private static boolean isLocal(TypeElement element) {
        return element.getNestingKind() == NestingKind.LOCAL || element.getNestingKind() == NestingKind.ANONYMOUS;
    }

    /** A type of the JDK by its full name. */
    TypeElement named(String name) {
        return named.computeIfAbsent(name, elements::getTypeElement);
    }

    /** The type as a message names it: the compiler numbers what a wildcard stands for by chance. */
    TypeMirror plain(TypeMirror type) {
        return type.toString().contains("capture#") ? types.erasure(type) : type;
    }

    /** The project type or JDK type a type names; null for type variables, arrays and primitives. */
    static TypeElement element(TypeMirror type) {
        return type != null && type.getKind() == TypeKind.DECLARED ? (TypeElement) ((DeclaredType) type).asElement() : null;
    }

    private final class Index extends TreePathScanner<Void, Void> {
        private final Source.Unit unit;
        private final Deque<TypeInfo> open = new ArrayDeque<>();
        private MethodInfo method;

        Index(Source.Unit unit) {
            this.unit = unit;
        }

        @Override
        public Void visitClass(ClassTree tree, Void unused) {
            TypeElement element = (TypeElement) source.trees.getElement(getCurrentPath());
            if (element == null) {
                return null;
            }
            TypeInfo info = new TypeInfo(element, tree, unit, elements.getBinaryName(element).toString(), open.peek(),
                    isLocal(element) ? method : null);
            if (info.depth > MAX_NESTING) {
                source.report.unsupported(unit, tree, "types nested more than " + MAX_NESTING + " deep");
                return null;
            }
            declared.add(info);
            byElement.put(element, info);
            MethodInfo around = method;
            method = null;
            open.push(info);
            super.visitClass(tree, null);
            open.pop();
            method = around;
            return null;
        }

        @Override
        public Void visitMethod(MethodTree tree, Void unused) {
            ExecutableElement element = (ExecutableElement) source.trees.getElement(getCurrentPath());
            MethodInfo info = new MethodInfo(element, tree, open.peek());
            open.peek().methods.add(info);
            methods.put(element, info);
            method = info;
            super.visitMethod(tree, null);
            method = null;
            return null;
        }
    }

    /** {@code add(int,java.lang.String)}: tells the overloads of a class apart. */
    String signature(ExecutableElement method) {
        String name = method.getKind() == ElementKind.CONSTRUCTOR ? method.getEnclosingElement().getSimpleName().toString()
                : method.getSimpleName().toString();
        List<String> params = method.getParameters().stream().map(p -> erasedName(p.asType())).toList();
        return name + "(" + String.join(",", params) + ")";
    }

    /** The name of an erased type, a project type by its item. */
    String erasedName(TypeMirror type) {
        TypeMirror erased = types.erasure(type);
        if (erased.getKind() == TypeKind.ARRAY) {
            return erasedName(((ArrayType) erased).getComponentType()) + "[]";
        }
        TypeInfo info = type(element(erased));
        return info == null ? erased.toString() : info.name;
    }

    private void linkSupertypes(TypeInfo info) {
        List<TypeMirror> named = new ArrayList<>(info.element.getInterfaces());
        named.add(info.element.getSuperclass());
        for (TypeMirror above : named) {
            TypeInfo target = type(element(above));
            if (target != null) {
                info.above.add(target);
                target.below.add(info);
            }
        }
    }

    private void linkOverrides(TypeInfo info) {
        Set<TypeElement> above = supertypes(info.element);
        for (MethodInfo method : info.methods) {
            Set<Modifier> modifiers = method.element.getModifiers();
            if (!method.isConstructor() && !modifiers.contains(Modifier.STATIC) && !modifiers.contains(Modifier.PRIVATE)) {
                link(method, above, info.element);
            }
        }
        // A class may take the method an interface asks for from its superclass,
        // which does not know the interface.
        if (!info.isInterface() && type(element(info.element.getSuperclass())) != null && !info.element.getInterfaces().isEmpty()) {
            for (TypeInfo base = type(element(info.element.getSuperclass())); base != null;
                    base = type(element(base.element.getSuperclass()))) {
                for (MethodInfo method : base.methods) {
                    if (!method.isConstructor() && method.element.getModifiers().contains(Modifier.PUBLIC)) {
                        link(method, above, info.element);
                    }
                }
            }
        }
    }

    private void link(MethodInfo method, Set<TypeElement> above, TypeElement in) {
        String name = method.element.getSimpleName().toString();
        for (TypeElement type : above) {
            for (ExecutableElement other : members(type).getOrDefault(name, List.of())) {
                if (other != method.element && elements.overrides(method.element, other, in) && method.overrides.add(other)) {
                    MethodInfo overridden = methods.get(other);
                    if (overridden != null) {
                        overridden.overriddenBy.add(method);
                    } else {
                        libraryOverrides.computeIfAbsent(other, o -> new ArrayList<>()).add(method);
                    }
                }
            }
        }
    }

    /** Every type above one, nearest first, {@code Object} among them. */
    Set<TypeElement> supertypes(TypeElement type) {
        Set<TypeElement> all = new LinkedHashSet<>();
        Deque<TypeElement> queue = new ArrayDeque<>(List.of(type));
        while (!queue.isEmpty()) {
            for (TypeMirror above : types.directSupertypes(queue.poll().asType())) {
                TypeElement element = element(above);
                if (element != null && all.add(element)) {
                    queue.add(element);
                }
            }
        }
        return all;
    }

    private Map<String, List<ExecutableElement>> members(TypeElement type) {
        return membersByName.computeIfAbsent(type, t -> {
            Map<String, List<ExecutableElement>> byName = new HashMap<>();
            for (ExecutableElement method : ElementFilter.methodsIn(t.getEnclosedElements())) {
                byName.computeIfAbsent(method.getSimpleName().toString(), n -> new ArrayList<>()).add(method);
            }
            return byName;
        });
    }

    /** The one method a functional interface asks for; null for any other type. */
    ExecutableElement functionalMethod(TypeElement type) {
        if (!type.getKind().isInterface()) {
            return null;
        }
        return functional.computeIfAbsent(type, t -> {
            List<TypeElement> all = new ArrayList<>(List.of(t));
            all.addAll(supertypes(t));
            List<ExecutableElement> asked = new ArrayList<>();
            for (TypeElement at : all) {
                for (ExecutableElement method : ElementFilter.methodsIn(at.getEnclosedElements())) {
                    if (method.getModifiers().contains(Modifier.ABSTRACT) && !isOfObject(method)
                            && asked.stream().noneMatch(m -> m == method || elements.overrides(m, method, t))) {
                        asked.add(method);
                    }
                }
            }
            return asked.size() == 1 ? Optional.of(asked.get(0)) : Optional.empty();
        }).orElse(null);
    }

    /** Such as {@code Comparator.equals}, which every object has. */
    private boolean isOfObject(ExecutableElement method) {
        return members(object).getOrDefault(method.getSimpleName().toString(), List.of()).stream()
                .anyMatch(m -> m.getParameters().size() == method.getParameters().size());
    }

    /** The types whose equals, hashCode or compareTo a call of the JDK runs: of a map, its keys only. */
    List<TypeMirror> compared(String method, TypeMirror on, List<TypeMirror> args) {
        boolean keys = element(on) != null && isSubtype(element(on), "java.util.Map") && ((DeclaredType) on).getTypeArguments().size() == 2
                && !WHOLE_MAP.contains(method);
        List<TypeMirror> all = new ArrayList<>(keys ? args.subList(0, Math.min(1, args.size())) : args);
        if (on != null) {
            all.add(keys ? ((DeclaredType) on).getTypeArguments().get(0) : on);
        }
        return all;
    }

    boolean isSubtype(TypeElement type, String name) {
        TypeElement target = named(name);
        return target != null && types.isSubtype(types.erasure(type.asType()), types.erasure(target.asType()));
    }

    boolean isSubtype(TypeElement type, TypeElement above) {
        return types.isSubtype(types.erasure(type.asType()), types.erasure(above.asType()));
    }

    boolean isThrowable(TypeElement type) {
        return isSubtype(type, "java.lang.Throwable");
    }

    boolean isUnchecked(TypeElement type) {
        return isSubtype(type, "java.lang.RuntimeException") || isSubtype(type, "java.lang.Error");
    }
}
