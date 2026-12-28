import com.sun.source.tree.AnnotationTree;
import com.sun.source.tree.ClassTree;
import com.sun.source.tree.IdentifierTree;
import com.sun.source.tree.ImportTree;
import com.sun.source.tree.MemberReferenceTree;
import com.sun.source.tree.MemberSelectTree;
import com.sun.source.tree.NewClassTree;
import com.sun.source.tree.VariableTree;
import com.sun.source.util.TreePathScanner;
import java.util.ArrayDeque;
import java.util.ArrayList;
import java.util.Deque;
import java.util.HashMap;
import java.util.HashSet;
import java.util.LinkedHashMap;
import java.util.LinkedHashSet;
import java.util.List;
import java.util.Map;
import java.util.Set;
import javax.lang.model.element.Element;
import javax.lang.model.element.ElementKind;
import javax.lang.model.element.ExecutableElement;
import javax.lang.model.element.Modifier;
import javax.lang.model.element.TypeElement;
import javax.lang.model.element.VariableElement;

/** What a nested class takes from around it: the object of the class it is in, and variables of a method. */
final class Nesting extends TreePathScanner<Void, Void> {
    private record Taken(Project.TypeInfo by, VariableElement variable) {}

    private final Project project;
    private final Set<Project.TypeInfo> holdsOuter = new HashSet<>();
    /** In the order of the source, as the output is. */
    private final Map<Project.TypeInfo, Set<VariableElement>> captures = new LinkedHashMap<>();
    /** The class whose code declares a local variable. */
    private final Map<VariableElement, Project.TypeInfo> places = new HashMap<>();
    /** The classes whose code makes an object of a local class. */
    private final Map<Project.TypeInfo, Set<Project.TypeInfo>> makers = new HashMap<>();
    /** The nearest first. */
    private final Deque<Project.TypeInfo> open = new ArrayDeque<>();
    private Source.Unit unit;

    Nesting(Project project) {
        this.project = project;
    }

    void run() {
        for (Source.Unit each : project.source.units) {
            unit = each;
            scan(each.tree(), null);
        }
        // Who makes an object of a local class gives it what it takes: each thing goes once from a class to those that make it.
        Deque<Project.TypeInfo> outer = new ArrayDeque<>(holdsOuter);
        while (!outer.isEmpty()) {
            Project.TypeInfo type = outer.remove();
            for (Project.TypeInfo by : makers.getOrDefault(type, Set.of())) {
                if (type.depth <= by.depth && holdsOuter.add(by)) {
                    outer.add(by);
                }
            }
        }
        Deque<Taken> taken = new ArrayDeque<>();
        captures.forEach((type, all) -> all.forEach(v -> taken.add(new Taken(type, v))));
        while (!taken.isEmpty()) {
            Taken each = taken.remove();
            for (Project.TypeInfo by : makers.getOrDefault(each.by(), Set.of())) {
                if (places.get(each.variable()).depth < by.depth
                        && captures.computeIfAbsent(by, t -> new LinkedHashSet<>()).add(each.variable())) {
                    taken.add(new Taken(by, each.variable()));
                }
            }
        }
    }

    boolean holdsOuter(Project.TypeInfo type) {
        return holdsOuter.contains(type);
    }

    Set<VariableElement> captures(Project.TypeInfo type) {
        return captures.getOrDefault(type, Set.of());
    }

    /** A class whose objects belong to one of the class around it. */
    private static boolean isInner(TypeElement type) {
        return type.getKind() == ElementKind.CLASS && !type.getModifiers().contains(Modifier.STATIC) && type.getNestingKind().isNested();
    }

    @Override
    public Void visitImport(ImportTree tree, Void unused) {
        return null;
    }

    @Override
    public Void visitAnnotation(AnnotationTree tree, Void unused) {
        return null;
    }

    @Override
    public Void visitClass(ClassTree tree, Void unused) {
        Project.TypeInfo info = project.type(project.element(unit, tree));
        if (info == null) {
            return null;
        }
        open.push(info);
        Project.TypeInfo above = project.type(Project.element(info.element.getSuperclass()));
        if (above != null) {
            makes(above);
        }
        super.visitClass(tree, null);
        open.pop();
        return null;
    }

    @Override
    public Void visitVariable(VariableTree tree, Void unused) {
        if (project.element(unit, tree) instanceof VariableElement variable && !variable.getKind().isField()) {
            places.put(variable, open.peek());
        }
        return super.visitVariable(tree, null);
    }

    @Override
    public Void visitIdentifier(IdentifierTree tree, Void unused) {
        Element element = project.element(unit, tree);
        if (tree.getName().contentEquals("this") || tree.getName().contentEquals("super")) {
            return null;
        }
        if (element instanceof VariableElement variable && !variable.getKind().isField()) {
            Project.TypeInfo place = places.get(variable);
            for (Project.TypeInfo type : open) {
                if (type == place || place == null) {
                    break;
                }
                captures.computeIfAbsent(type, t -> new LinkedHashSet<>()).add(variable);
            }
        } else if (element != null && (element.getKind() == ElementKind.FIELD || element.getKind() == ElementKind.METHOD)
                && !element.getModifiers().contains(Modifier.STATIC)) {
            reaches((TypeElement) element.getEnclosingElement());
        }
        return null;
    }

    /** The object of the nearest class around that is one of {@code owner} is used. */
    private void reaches(TypeElement owner) {
        List<Project.TypeInfo> between = new ArrayList<>();
        for (Project.TypeInfo type : open) {
            if (project.isSubtype(type.element, owner)) {
                holdsOuter.addAll(between);
                return;
            }
            between.add(type);
        }
    }

    @Override
    public Void visitMemberSelect(MemberSelectTree tree, Void unused) {
        if (tree.getIdentifier().contentEquals("this") || tree.getIdentifier().contentEquals("super")) {
            if (project.element(unit, tree.getExpression()) instanceof TypeElement outer && project.type(outer) != null
                    && !outer.getKind().isInterface()) {
                reaches(outer);
            }
            return null;
        }
        return super.visitMemberSelect(tree, null);
    }

    @Override
    public Void visitNewClass(NewClassTree tree, Void unused) {
        ExecutableElement constructor = (ExecutableElement) project.element(unit, tree);
        Project.TypeInfo type = project.type(constructor.getEnclosingElement());
        if (type != null && tree.getEnclosingExpression() == null) {
            makes(type);
        }
        return super.visitNewClass(tree, null);
    }

    @Override
    public Void visitMemberReference(MemberReferenceTree tree, Void unused) {
        Element element = project.element(unit, tree);
        if (element != null && element.getKind() == ElementKind.CONSTRUCTOR && project.type(element.getEnclosingElement()) != null) {
            makes(project.type(element.getEnclosingElement()));
        }
        return super.visitMemberReference(tree, null);
    }

    private void makes(Project.TypeInfo type) {
        if (type.isLocal()) {
            open.stream().filter(t -> t != type && t.depth >= type.depth)
                    .forEach(t -> makers.computeIfAbsent(type, m -> new LinkedHashSet<>()).add(t));
        } else if (isInner(type.element) && type.outer != null) {
            reaches(type.outer.element);
        }
    }
}
