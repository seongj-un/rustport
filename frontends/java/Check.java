import com.sun.source.tree.AnnotationTree;
import com.sun.source.tree.AssertTree;
import com.sun.source.tree.BinaryTree;
import com.sun.source.tree.BlockTree;
import com.sun.source.tree.ClassTree;
import com.sun.source.tree.CompilationUnitTree;
import com.sun.source.tree.ExpressionStatementTree;
import com.sun.source.tree.ExpressionTree;
import com.sun.source.tree.IdentifierTree;
import com.sun.source.tree.ImportTree;
import com.sun.source.tree.LiteralTree;
import com.sun.source.tree.MemberReferenceTree;
import com.sun.source.tree.MemberSelectTree;
import com.sun.source.tree.MethodInvocationTree;
import com.sun.source.tree.MethodTree;
import com.sun.source.tree.NewArrayTree;
import com.sun.source.tree.NewClassTree;
import com.sun.source.tree.ParenthesizedTree;
import com.sun.source.tree.Tree;
import com.sun.source.tree.TypeCastTree;
import com.sun.source.tree.VariableTree;
import com.sun.source.util.TreePath;
import com.sun.source.util.TreePathScanner;
import java.util.ArrayList;
import java.util.Comparator;
import java.util.HashMap;
import java.util.HashSet;
import java.util.List;
import java.util.Map;
import java.util.Optional;
import java.util.Locale;
import java.util.Set;
import java.util.TreeMap;
import java.util.TreeSet;
import javax.lang.model.element.Element;
import javax.lang.model.element.ElementKind;
import javax.lang.model.element.ExecutableElement;
import javax.lang.model.element.Modifier;
import javax.lang.model.element.TypeElement;
import javax.lang.model.element.VariableElement;
import javax.lang.model.type.ArrayType;
import javax.lang.model.type.DeclaredType;
import javax.lang.model.type.TypeKind;
import javax.lang.model.type.TypeMirror;
import javax.lang.model.type.TypeVariable;
import javax.lang.model.type.WildcardType;
import javax.lang.model.util.ElementFilter;
import javax.lang.model.util.Elements;

/**
 * Reports everything outside the Java range. Both lists are of what is
 * allowed: the kinds of syntax here, and the types and members of
 * {@link LibraryTable}.
 */
final class Check extends TreePathScanner<Void, Void> {
    /** By name: later JDKs have kinds this one does not. */
    private static final Set<String> SYNTAX = Set.of("COMPILATION_UNIT", "PACKAGE", "IMPORT", "CLASS", "INTERFACE", "ENUM", "RECORD",
            "METHOD", "VARIABLE", "MODIFIERS", "ANNOTATION", "TYPE_ANNOTATION", "ANNOTATED_TYPE", "TYPE_PARAMETER", "PARAMETERIZED_TYPE",
            "PRIMITIVE_TYPE", "ARRAY_TYPE", "UNION_TYPE", "EXTENDS_WILDCARD", "SUPER_WILDCARD", "UNBOUNDED_WILDCARD", "BLOCK",
            "EMPTY_STATEMENT", "EXPRESSION_STATEMENT", "IF", "WHILE_LOOP", "DO_WHILE_LOOP", "FOR_LOOP", "ENHANCED_FOR_LOOP",
            "LABELED_STATEMENT", "BREAK", "CONTINUE", "RETURN", "THROW", "TRY", "CATCH", "SWITCH", "SWITCH_EXPRESSION", "CASE", "YIELD",
            "ASSERT", "CONSTANT_CASE_LABEL", "PATTERN_CASE_LABEL", "DEFAULT_CASE_LABEL", "BINDING_PATTERN", "GUARDED_PATTERN",
            "PARENTHESIZED_PATTERN", "DECONSTRUCTION_PATTERN", "ANY_PATTERN", "IDENTIFIER", "MEMBER_SELECT", "MEMBER_REFERENCE",
            "METHOD_INVOCATION", "NEW_CLASS", "NEW_ARRAY", "ARRAY_ACCESS", "LAMBDA_EXPRESSION", "PARENTHESIZED", "CONDITIONAL_EXPRESSION",
            "TYPE_CAST", "INSTANCE_OF", "ASSIGNMENT", "MULTIPLY_ASSIGNMENT", "DIVIDE_ASSIGNMENT", "REMAINDER_ASSIGNMENT",
            "PLUS_ASSIGNMENT", "MINUS_ASSIGNMENT", "LEFT_SHIFT_ASSIGNMENT", "RIGHT_SHIFT_ASSIGNMENT", "UNSIGNED_RIGHT_SHIFT_ASSIGNMENT",
            "AND_ASSIGNMENT", "XOR_ASSIGNMENT", "OR_ASSIGNMENT", "POSTFIX_INCREMENT", "POSTFIX_DECREMENT", "PREFIX_INCREMENT",
            "PREFIX_DECREMENT", "UNARY_PLUS", "UNARY_MINUS", "BITWISE_COMPLEMENT", "LOGICAL_COMPLEMENT", "MULTIPLY", "DIVIDE", "REMAINDER",
            "PLUS", "MINUS", "LEFT_SHIFT", "RIGHT_SHIFT", "UNSIGNED_RIGHT_SHIFT", "LESS_THAN", "GREATER_THAN", "LESS_THAN_EQUAL",
            "GREATER_THAN_EQUAL", "EQUAL_TO", "NOT_EQUAL_TO", "AND", "XOR", "OR", "CONDITIONAL_AND", "CONDITIONAL_OR", "INT_LITERAL",
            "LONG_LITERAL", "FLOAT_LITERAL", "DOUBLE_LITERAL", "BOOLEAN_LITERAL", "CHAR_LITERAL", "STRING_LITERAL", "NULL_LITERAL");
    private static final Set<String> ANNOTATIONS = Set.of("java.lang.Override", "java.lang.FunctionalInterface",
            "java.lang.SuppressWarnings", "java.lang.Deprecated", "java.lang.SafeVarargs");
    /** The packages with types in the table; any other stops with its name. */
    private static final Set<String> PACKAGES = Set.of("java.lang", "java.util", "java.util.function", "java.util.stream", "java.io",
            "java.nio.file", "java.nio.charset", "java.math");
    /** Methods with a body of their own that a program may replace. */
    private static final Set<String> REPLACED = Set.of("java.lang.Object.equals(Object)", "java.lang.Object.hashCode()",
            "java.lang.Object.toString()", "java.lang.Record.equals(Object)", "java.lang.Record.hashCode()", "java.lang.Record.toString()",
            "java.lang.Enum.toString()", "java.lang.Throwable.getMessage()", "java.lang.Throwable.toString()",
            "java.util.Iterator.remove()");
    private static final Set<String> THREADS = Set.of("java.lang.Thread", "java.lang.ThreadLocal", "java.lang.Runtime");
    private static final Set<String> REFLECTION = Set.of("java.lang.Class", "java.lang.ClassLoader", "java.lang.Module",
            "java.lang.Package", "java.lang.StackWalker");
    private static final Set<String> CLOCK = Set.of("currentTimeMillis()", "nanoTime()");

    /** Places kept of one member, or of one with the same pattern. */
    private static final int PLACES = 3;
    /** The longest regular expression that is read, which each of its places is written with. */
    private static final int LONGEST_REGEX = 1000;
    /** The same for all of them, each counted once. */
    private static final int ALL_REGEXES = 100_000;

    /** A member of the JDK; {@code regex}: the regular expression it is given, empty for one that takes none. */
    record Used(String member, Optional<String> regex) {}

    /** A place that uses it. */
    record Use(String file, int line) {}

    private final Project project;
    private final Report report;
    /** What the program uses of the JDK, each member with the first places that do. */
    final Map<Used, TreeSet<Use>> uses = new TreeMap<>(Comparator.comparing(Used::member).thenComparing(u -> u.regex().isPresent())
            .thenComparing(u -> u.regex().orElse("")));
    /** The regular expressions so far, and whether each is one: it takes long to find out. */
    private final Map<String, Boolean> regexes = new HashMap<>();
    private long regexLength;
    private Source.Unit unit;

    Check(Project project) {
        this.project = project;
        this.report = project.source.report;
    }

    void run() {
        for (Source.Unit each : project.source.units) {
            unit = each;
            scan(each.tree(), null);
        }
    }

    private void outside(Tree at, String construct) {
        report.unsupported(unit, at, construct);
    }

    private TypeMirror type(Tree tree) {
        return project.source.trees.getTypeMirror(new TreePath(getCurrentPath(), tree));
    }

    private Element element(Tree tree) {
        return project.source.trees.getElement(new TreePath(getCurrentPath(), tree));
    }

    private Tree parent() {
        return getCurrentPath().getParentPath().getLeaf();
    }

    @Override
    public Void scan(Tree tree, Void unused) {
        if (tree != null && !SYNTAX.contains(tree.getKind().name())) {
            outside(tree, switch (tree.getKind().name()) {
                case "SYNCHRONIZED" -> "synchronized block";
                case "ANNOTATION_TYPE" -> "annotation type";
                default -> "syntax outside the Java range (" + tree.getKind().name().toLowerCase(Locale.ROOT) + ")";
            });
            return null;
        }
        if (tree != null && Modern.isRecordPattern(tree)) {
            Project.TypeInfo record = project.type(Project.element(type(Modern.recordType(tree))));
            // The pattern would run the program's code, and wrap what it throws.
            if (record != null && record.methods.stream().anyMatch(m -> record.component(m) != null)) {
                outside(tree, "record pattern on a record with an accessor of its own (" + record.name + ")");
            }
        }
        return super.scan(tree, null);
    }

    // Declarations.

    @Override
    public Void visitCompilationUnit(CompilationUnitTree tree, Void unused) {
        for (Tree type : tree.getTypeDecls()) {
            if (type instanceof ClassTree declared && isCompact(declared)) {
                outside(type, "compact source file (code outside a class)");
                return null;
            }
        }
        return super.visitCompilationUnit(tree, null);
    }

    /** JDK 25: the class around such code is not in the text. */
    private boolean isCompact(ClassTree tree) {
        Element element = project.source.trees.getElement(new TreePath(getCurrentPath(), tree));
        return element != null && project.elements.getOrigin(element) != Elements.Origin.EXPLICIT;
    }

    @Override
    public Void visitImport(ImportTree tree, Void unused) {
        if (Modern.isModule(tree)) {
            outside(tree, "module import");
        }
        return null;
    }

    @Override
    public Void visitClass(ClassTree tree, Void unused) {
        Project.TypeInfo info = project.type(element(tree));
        if (info == null) {
            return null;
        }
        above(tree, info.element.getSuperclass(), "extend");
        info.element.getInterfaces().forEach(i -> above(tree, i, "implement"));
        for (Project.MethodInfo method : info.methods) {
            for (ExecutableElement over : method.overrides) {
                if (!project.isProject(over) && !mayReplace(over)) {
                    outside(method.tree, "a method of the Java runtime overridden (" + path(over) + ")");
                }
            }
            for (ExecutableElement given : method.givenByLibrary) {
                called(method.tree, (TypeElement) given.getEnclosingElement(), given, null);
            }
        }
        return super.visitClass(tree, null);
    }

    private void above(ClassTree tree, TypeMirror type, String word) {
        TypeElement element = Project.element(type);
        if (element == null || project.type(element) != null) {
            return;
        }
        if (!isBase(element) && project.library.knows(element) && !project.library.is(element, word)) {
            outside(tree, "a type of the Java runtime the program may not " + word + " (" + element.getQualifiedName() + ")");
        }
        raw(tree, type);
    }

    /** A class that is above others without being written. */
    private static boolean isBase(TypeElement type) {
        String name = type.getQualifiedName().toString();
        return name.equals("java.lang.Object") || name.equals("java.lang.Enum") || name.equals("java.lang.Record");
    }

    private boolean mayReplace(ExecutableElement method) {
        TypeElement owner = (TypeElement) method.getEnclosingElement();
        return REPLACED.contains(path(method)) || owner.getKind().isInterface() && project.library.is(owner, "implement")
                && method.getModifiers().contains(Modifier.ABSTRACT);
    }

    private String path(ExecutableElement method) {
        return ((TypeElement) method.getEnclosingElement()).getQualifiedName() + "." + project.library.signature(method);
    }

    @Override
    public Void visitMethod(MethodTree tree, Void unused) {
        Set<Modifier> modifiers = tree.getModifiers().getFlags();
        if (modifiers.contains(Modifier.SYNCHRONIZED)) {
            outside(tree, "synchronized method");
        }
        if (modifiers.contains(Modifier.NATIVE)) {
            outside(tree, "native method");
        }
        if (tree.getReceiverParameter() != null) {
            outside(tree, "receiver parameter");
        }
        if (tree.getReturnType() != null) {
            raw(tree, type(tree.getReturnType()));
        }
        if (tree.getBody() != null && startsLate(tree.getBody())) {
            outside(tree, "statements before super(..) or this(..)");
        }
        return super.visitMethod(tree, null);
    }

    private static boolean startsLate(BlockTree body) {
        MethodInvocationTree call = Construction.constructorCall(body);
        return call != null && !(body.getStatements().get(0) instanceof ExpressionStatementTree first && first.getExpression() == call);
    }

    @Override
    public Void visitVariable(VariableTree tree, Void unused) {
        if (tree.getModifiers().getFlags().contains(Modifier.VOLATILE)) {
            outside(tree, "volatile field");
        }
        Element element = project.source.trees.getElement(getCurrentPath());
        if (element != null) {
            raw(tree, element.asType());
            surrogate(tree, ((VariableElement) element).getConstantValue());
        }
        return super.visitVariable(tree, null);
    }

    @Override
    public Void visitAnnotation(AnnotationTree tree, Void unused) {
        TypeElement type = Project.element(type(tree.getAnnotationType()));
        if (type == null || !ANNOTATIONS.contains(type.getQualifiedName().toString())) {
            outside(tree, "annotation (" + tree.getAnnotationType() + ")");
        }
        return null;
    }

    @Override
    public Void visitAssert(AssertTree tree, Void unused) {
        report.note(unit.file() + ":" + unit.line(tree) + ": assert is not run, as java runs a program without -ea");
        return super.visitAssert(tree, null);
    }

    // Types.

    /** A generic type without its arguments: what it holds is not known. */
    private void raw(Tree at, TypeMirror type) {
        if (isRaw(type, 0)) {
            outside(at, "raw type (" + type + ")");
        }
    }

    private static boolean isRaw(TypeMirror type, int depth) {
        if (depth > 8 || type == null) {
            return false;
        }
        return switch (type.getKind()) {
            case ARRAY -> isRaw(((ArrayType) type).getComponentType(), depth + 1);
            case WILDCARD -> isRaw(((WildcardType) type).getExtendsBound(), depth + 1)
                    || isRaw(((WildcardType) type).getSuperBound(), depth + 1);
            case DECLARED -> {
                List<? extends TypeMirror> args = ((DeclaredType) type).getTypeArguments();
                yield args.isEmpty() && !Project.element(type).getTypeParameters().isEmpty()
                        || args.stream().anyMatch(a -> isRaw(a, depth + 1));
            }
            default -> false;
        };
    }

    /** Reports a type of the JDK that the table does not have. */
    private boolean isKnown(Tree at, TypeElement type) {
        if (project.type(type) != null || project.library.knows(type)) {
            return true;
        }
        String name = type.getQualifiedName().toString();
        String in = project.elements.getPackageOf(type).getQualifiedName().toString();
        if (THREADS.contains(name)) {
            outside(at, "threads and the running JVM (" + name + ")");
        } else if (REFLECTION.contains(name)) {
            outside(at, "reflection (" + name + ")");
        } else if (!PACKAGES.contains(in)) {
            outside(at, "package outside the Java range (" + in + ")");
        } else {
            outside(at, Report.NOT_IN_RUNTIME + " (" + name + ")");
        }
        return false;
    }

    @Override
    public Void visitIdentifier(IdentifierTree tree, Void unused) {
        name(tree, element(tree));
        return null;
    }

    @Override
    public Void visitMemberSelect(MemberSelectTree tree, Void unused) {
        Element element = element(tree);
        if (tree.getIdentifier().contentEquals("class")) {
            if (!isEnumClass()) {
                outside(tree, "reflection (class literal)");
            }
            return null;
        }
        if (element instanceof TypeElement) {
            name(tree, element);
            return null;
        }
        name(tree, element);
        return super.visitMemberSelect(tree, null);
    }

    /** {@code new EnumMap<>(Color.class)}, {@code EnumSet.allOf(Color.class)}. */
    private boolean isEnumClass() {
        Tree around = parent();
        TypeElement owner = around instanceof NewClassTree || around instanceof MethodInvocationTree
                ? (TypeElement) project.source.trees.getElement(getCurrentPath().getParentPath()).getEnclosingElement() : null;
        return owner != null && (owner.getQualifiedName().contentEquals("java.util.EnumMap")
                || owner.getQualifiedName().contentEquals("java.util.EnumSet"));
    }

    private void name(Tree tree, Element element) {
        if (element instanceof TypeElement type) {
            isKnown(tree, type);
        } else if (element instanceof VariableElement variable && variable.getKind().isField() && !project.isProject(variable)
                && !isOfArray(tree) && !variable.getSimpleName().contentEquals("this") && !variable.getSimpleName().contentEquals("super")) {
            TypeElement owner = (TypeElement) variable.getEnclosingElement();
            Library.Member field = project.library.field(owner, variable.getSimpleName().toString());
            if (field != null) {
                uses(tree, field.path());
            } else if (isKnown(tree, owner)) {
                outside(tree, Report.NOT_IN_RUNTIME + " (" + owner.getQualifiedName() + "." + variable.getSimpleName() + ")");
            }
        }
    }

    private boolean isOfArray(Tree tree) {
        return tree instanceof MemberSelectTree select && type(select.getExpression()) != null
                && type(select.getExpression()).getKind() == TypeKind.ARRAY;
    }

    // Calls.

    @Override
    public Void visitMethodInvocation(MethodInvocationTree tree, Void unused) {
        ExecutableElement called = (ExecutableElement) element(tree);
        ExpressionTree select = tree.getMethodSelect();
        ExpressionTree on = select instanceof MemberSelectTree member ? member.getExpression() : null;
        boolean isBase = called.getKind() == ElementKind.CONSTRUCTOR && isBase((TypeElement) called.getEnclosingElement());
        if (!project.isProject(called) && !isBase) {
            boolean onSuper = on instanceof IdentifierTree name && name.getName().contentEquals("super");
            String signature = project.library.signature(called);
            if (signature.equals("getClass()") && isCompared()) {
                uses(tree, "java.lang.Object.getClass()");
            } else if (on != null && type(on) != null && type(on).getKind() == TypeKind.ARRAY) {
                if (signature.equals("clone()")) {
                    uses(tree, "array.clone()");
                } else {
                    outside(tree, "method of an array (" + signature + ")");
                }
            } else if (onSuper && isObject(called) && (signature.equals("toString()") || signature.equals("hashCode()"))) {
                outside(tree, "text or hash code that differs from run to run (super." + signature + ")");
            } else {
                called(tree, start(on, called), called, tree.getArguments());
            }
        }
        scan(tree.getTypeArguments(), null);
        if (on != null) {
            scan(on, null);
        }
        scan(tree.getArguments(), null);
        return null;
    }

    private void uses(Tree at, String member) {
        uses(at, member, null);
    }

    private void uses(Tree at, String member, String regex) {
        Tree named = at instanceof MethodInvocationTree call ? call.getMethodSelect() : at;
        // In a chain over several lines, the line with the name.
        boolean last = named instanceof MemberSelectTree || named instanceof MemberReferenceTree;
        TreeSet<Use> places = uses.computeIfAbsent(new Used(member, Optional.ofNullable(regex)),
                u -> new TreeSet<>(Comparator.comparing(Use::file).thenComparing(Use::line)));
        places.add(new Use(unit.file(), last ? unit.line(unit.end(named) - 1) : unit.line(named)));
        if (places.size() > PLACES) {
            places.pollLast();
        }
    }

    private static boolean isObject(ExecutableElement method) {
        return ((TypeElement) method.getEnclosingElement()).getQualifiedName().contentEquals("java.lang.Object");
    }

    /** {@code getClass() != other.getClass()}, which asks only whether the classes are the same. */
    private boolean isCompared() {
        return parent() instanceof BinaryTree compared && isClassOf(compared.getLeftOperand()) && isClassOf(compared.getRightOperand());
    }

    private static boolean isClassOf(ExpressionTree tree) {
        return tree instanceof MethodInvocationTree call && call.getArguments().isEmpty()
                && call.getMethodSelect().toString().matches("(.*\\.)?getClass");
    }

    /** The type a method is looked up in: the one of the value, or the class around. */
    private TypeElement start(ExpressionTree on, ExecutableElement called) {
        TypeMirror type = on == null ? null : type(on);
        while (type != null && type.getKind() == TypeKind.TYPEVAR) {
            type = ((TypeVariable) type).getUpperBound();
        }
        TypeElement element = Project.element(type);
        return element != null ? element : (TypeElement) called.getEnclosingElement();
    }

    private void called(Tree at, TypeElement start, ExecutableElement called, List<? extends ExpressionTree> args) {
        TypeElement owner = (TypeElement) called.getEnclosingElement();
        Library.Member member = called.getSimpleName().contentEquals("getClass") ? null : project.library.method(start, called);
        if (member != null) {
            uses(at, member.path(), member.is("regex") ? regex(at, args) : null);
            if (member.is("format")) {
                format(at, called, args);
            }
            return;
        }
        if (!isKnown(at, owner)) {
            return;
        }
        String path = path(called);
        if (owner.getQualifiedName().contentEquals("java.lang.System") && CLOCK.contains(project.library.signature(called))) {
            outside(at, Report.LOCAL_TIME + " (" + path + ")");
        } else if (owner.getQualifiedName().contentEquals("java.nio.file.Files") || owner.getQualifiedName().contentEquals("java.io.File")) {
            outside(at, Report.FILE_OPERATION + " (" + path + ")");
        } else if (isObject(called)) {
            String name = called.getSimpleName().toString();
            outside(at, (name.equals("getClass") ? "reflection (" : name.equals("clone") ? "copy by Object.clone (" : "threads and the running JVM (")
                    + path + ")");
        } else {
            outside(at, Report.NOT_IN_RUNTIME + " (" + path + ")");
        }
    }

    private void format(Tree at, ExecutableElement called, List<? extends ExpressionTree> args) {
        boolean formatted = called.getSimpleName().contentEquals("formatted");
        int first = formatted ? 0 : called.getParameters().size() - 1;
        ExpressionTree format = formatted ? ((MemberSelectTree) ((MethodInvocationTree) at).getMethodSelect()).getExpression()
                : args == null ? null : args.get(first - 1);
        Object text = format == null ? null : Formats.constant(project, unit, format);
        if (!(text instanceof String known)) {
            outside(at, "format string made at run time");
            return;
        }
        List<TypeMirror> types = new ArrayList<>();
        for (ExpressionTree arg : args.subList(first, args.size())) {
            types.add(project.plain(type(arg)));
        }
        if (types.size() == 1 && types.get(0).getKind() == TypeKind.ARRAY && !((ArrayType) types.get(0)).getComponentType().getKind().isPrimitive()) {
            outside(at, "format arguments in an array");
            return;
        }
        String problem = Formats.problem(known, types);
        if (problem != null) {
            outside(at, "format outside the Java range (" + problem + ")");
        }
    }

    /** The regular expression of a call; null for one that is not known, which is outside the range. */
    private String regex(Tree at, List<? extends ExpressionTree> args) {
        Object text = args == null ? null : Formats.constant(project, unit, args.get(0));
        if (!(text instanceof String known)) {
            outside(at, Report.REGEX + ": made at run time");
            return null;
        }
        if (known.length() > LONGEST_REGEX) {
            outside(at, Report.REGEX + ": longer than " + LONGEST_REGEX + " characters");
            return null;
        }
        Boolean compiles = regexes.get(known);
        if (compiles == null) {
            regexLength += known.length();
            if (regexLength > ALL_REGEXES) {
                outside(at, Report.REGEX + ": more than " + ALL_REGEXES + " characters in all of them");
                return null;
            }
            compiles = Formats.isRegex(known);
            regexes.put(known, compiles);
        }
        if (!compiles) {
            outside(at, Report.REGEX + ": not a regular expression");
        }
        return known;
    }

    @Override
    public Void visitNewClass(NewClassTree tree, Void unused) {
        ExecutableElement constructor = (ExecutableElement) element(tree);
        raw(tree, type(tree));
        TypeElement made = Project.element(type(tree.getIdentifier()));
        if (made != null && project.type(made) == null && !made.getKind().isInterface()) {
            called(tree, made, tree.getClassBody() == null ? constructor : above(made, constructor), tree.getArguments());
        }
        return super.visitNewClass(tree, null);
    }

    /** The constructor an anonymous class calls. */
    private ExecutableElement above(TypeElement made, ExecutableElement constructor) {
        for (ExecutableElement each : ElementFilter.constructorsIn(made.getEnclosedElements())) {
            if (project.library.signature(each).equals(project.library.signature(constructor))) {
                return each;
            }
        }
        return constructor;
    }

    @Override
    public Void visitMemberReference(MemberReferenceTree tree, Void unused) {
        Element element = element(tree);
        TypeMirror on = type(tree.getQualifierExpression());
        if (on != null && on.getKind() == TypeKind.ARRAY) {
            if (tree.getMode() == MemberReferenceTree.ReferenceMode.INVOKE) {
                outside(tree, "method of an array (" + tree.getName() + ")");
            }
        } else if (element instanceof ExecutableElement called && !project.isProject(called)) {
            called(tree, start(tree.getQualifierExpression(), called), called, null);
        }
        return super.visitMemberReference(tree, null);
    }

    // Expressions.

    @Override
    public Void visitLiteral(LiteralTree tree, Void unused) {
        surrogate(tree, tree.getValue());
        return null;
    }

    /** Half a character: no string of the converted program can hold it. */
    private void surrogate(Tree at, Object value) {
        if (value instanceof String text && text.codePoints().anyMatch(c -> c >= Character.MIN_SURROGATE && c <= Character.MAX_SURROGATE)) {
            outside(at, Report.UNPAIRED_SURROGATE + " in a string");
        }
    }

    @Override
    public Void visitTypeCast(TypeCastTree tree, Void unused) {
        TypeMirror target = type(tree);
        TypeMirror value = type(tree.getExpression());
        raw(tree, target);
        if (target.getKind() == TypeKind.INTERSECTION) {
            outside(tree, "cast to several types");
        } else if (!target.getKind().isPrimitive() && value != null) {
            // The type of the cast itself has a captured type where a ? is written.
            TypeMirror written = type(tree.getType());
            if (!isChecked(tree, value, written)) {
                outside(tree, "cast that Java does not check (" + written + ")");
            }
        }
        return super.visitTypeCast(tree, null);
    }

    /** Whether the JVM finds a value of another type at the cast itself. */
    private boolean isChecked(TypeCastTree tree, TypeMirror value, TypeMirror target) {
        if (value.getKind() == TypeKind.NULL || value.getKind().isPrimitive() || project.types.isSubtype(value, target)) {
            return true;
        }
        if (target.getKind() == TypeKind.TYPEVAR) {
            return false;
        }
        if (target.getKind() == TypeKind.ARRAY) {
            TypeMirror element = ((ArrayType) target).getComponentType();
            // (T[]) new Object[n]: the one way to make an array of a type parameter.
            return isReifiable(element) || element.getKind() == TypeKind.TYPEVAR && bare(tree.getExpression()) instanceof NewArrayTree;
        }
        return isReifiable(target) || isDecided(value, target);
    }

    private static ExpressionTree bare(ExpressionTree tree) {
        return tree instanceof ParenthesizedTree inner ? bare(inner.getExpression()) : tree;
    }

    private static boolean isReifiable(TypeMirror type) {
        return switch (type.getKind()) {
            case TYPEVAR -> false;
            case ARRAY -> isReifiable(((ArrayType) type).getComponentType());
            case DECLARED -> Shapes.arguments((DeclaredType) type).stream().allMatch(a -> a instanceof WildcardType w
                    && w.getExtendsBound() == null && w.getSuperBound() == null);
            default -> true;
        };
    }

    /** {@code (ArrayList<String>) list} of a {@code List<String>}: the arguments follow from the value's. */
    private boolean isDecided(TypeMirror value, TypeMirror target) {
        TypeElement from = Project.element(value);
        TypeElement to = Project.element(target);
        if (from == null || to == null || ((DeclaredType) value).getTypeArguments().isEmpty()) {
            return false;
        }
        List<TypeMirror> queue = new ArrayList<>(List.of(target));
        Set<TypeElement> seen = new HashSet<>();
        for (int i = 0; i < queue.size(); i++) {
            if (Project.element(queue.get(i)) == from) {
                boolean all = to.getTypeParameters().size() <= from.getTypeParameters().size();
                return all && project.types.isSameType(queue.get(i), value);
            }
            // Two ways up to one type have the same arguments for it.
            if (seen.add(Project.element(queue.get(i)))) {
                queue.addAll(project.types.directSupertypes(queue.get(i)));
            }
        }
        return false;
    }

    @Override
    public Void visitBinary(BinaryTree tree, Void unused) {
        if (tree.getKind() == Tree.Kind.EQUAL_TO || tree.getKind() == Tree.Kind.NOT_EQUAL_TO) {
            TypeMirror left = type(tree.getLeftOperand());
            TypeMirror right = type(tree.getRightOperand());
            boolean objects = !left.getKind().isPrimitive() && !right.getKind().isPrimitive()
                    && left.getKind() != TypeKind.NULL && right.getKind() != TypeKind.NULL;
            boolean constants = Formats.constant(project, unit, tree.getLeftOperand()) != null
                    && Formats.constant(project, unit, tree.getRightOperand()) != null;
            boolean classes = isClassOf(tree.getLeftOperand()) && isClassOf(tree.getRightOperand());
            if (objects && !constants && !classes && (isValue(left) || isValue(right) || !hasIdentity(left) && !hasIdentity(right))) {
                outside(tree, "== on objects that are not of a class of the program (" + project.plain(left) + ", "
                        + project.plain(right) + ")");
            }
        }
        if (tree.getKind() == Tree.Kind.PLUS && !type(tree).getKind().isPrimitive()) {
            joins(tree.getLeftOperand());
            joins(tree.getRightOperand());
        }
        return super.visitBinary(tree, null);
    }

    /** {@code text + '\ud83d'}. */
    private void joins(ExpressionTree operand) {
        if (type(operand).getKind() == TypeKind.CHAR && Formats.constant(project, unit, operand) instanceof Character unit) {
            surrogate(operand, unit.toString());
        }
    }

    /** Strings and boxed numbers: whether two are one object is the JVM's choice. */
    private boolean isValue(TypeMirror type) {
        TypeElement element = Project.element(type);
        String name = element == null ? "" : element.getQualifiedName().toString();
        return name.equals("java.lang.String") || name.equals("java.lang.Number") || element != null && isBoxed(type);
    }

    private boolean isBoxed(TypeMirror type) {
        try {
            return project.types.unboxedType(type) != null;
        } catch (IllegalArgumentException e) {
            return false;
        }
    }

    private boolean hasIdentity(TypeMirror type) {
        TypeElement element = Project.element(type);
        return type.getKind() == TypeKind.ARRAY || element != null && (project.type(element) != null || element.getKind() == ElementKind.ENUM);
    }
}
