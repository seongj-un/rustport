import java.util.ArrayList;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import javax.lang.model.element.ExecutableElement;
import javax.lang.model.element.TypeElement;
import javax.lang.model.util.ElementFilter;

/**
 * The methods that the JDK runs by itself, in one table: {@link Calls} asks
 * what can fail in them, {@link Flow} what they may set. When it asks a value
 * for its text, its hash code or its order is in {@link LibraryTable} (the
 * words text, equals, hash and order); here is what else it runs. Functions
 * are apart: what gets one runs it or keeps it.
 */
final class Callbacks {
    private static final String ITERATOR = "java.lang.Iterable.iterator";
    private static final String HAS_NEXT = "java.util.Iterator.hasNext";
    private static final String NEXT = "java.util.Iterator.next";
    private static final String LOCALIZED = "java.lang.Throwable.getLocalizedMessage";
    private static final String MESSAGE = "java.lang.Throwable.getMessage";
    private static final String TEXT = "java.lang.Throwable.toString";

    /** By a method of the JDK: what it runs of the object it is called on, and of what that gives. */
    private static final Map<String, List<String>> RUN_BY = Map.of(
            "java.lang.Iterable.forEach", List.of(ITERATOR, HAS_NEXT, NEXT),
            "java.util.Iterator.forEachRemaining", List.of(HAS_NEXT, NEXT),
            // The text of an exception is its message.
            "java.lang.Object.toString", List.of(LOCALIZED, MESSAGE),
            TEXT, List.of(LOCALIZED, MESSAGE),
            LOCALIZED, List.of(MESSAGE),
            "java.lang.Throwable.printStackTrace", List.of(TEXT, LOCALIZED, MESSAGE, "java.lang.Throwable.getCause"));
    /** By the type that is asked for: what a loop, a try statement or a method of the JDK runs of the object it gets. */
    private static final Map<String, List<String>> RUN_OF = Map.of(
            "java.lang.Iterable", List.of(ITERATOR, HAS_NEXT, NEXT),
            "java.util.Iterator", List.of(HAS_NEXT, NEXT, "java.util.Iterator.remove"),
            "java.lang.Comparable", List.of("java.lang.Comparable.compareTo"),
            "java.lang.AutoCloseable", List.of("java.lang.AutoCloseable.close"));

    private final Project project;
    private final Map<String, ExecutableElement> named = new HashMap<>();
    private final Map<ExecutableElement, List<ExecutableElement>> runBy = new HashMap<>();
    private final Map<TypeElement, List<ExecutableElement>> runOf = new HashMap<>();

    Callbacks(Project project) {
        this.project = project;
    }

    /** What a method of the JDK runs of the object it is called on. */
    List<ExecutableElement> runBy(ExecutableElement called) {
        return runBy.computeIfAbsent(called, c -> {
            String name = ((TypeElement) c.getEnclosingElement()).getQualifiedName() + "." + c.getSimpleName();
            return RUN_BY.getOrDefault(name, List.of()).stream().map(this::method).toList();
        });
    }

    /** What is run of an object where one of this type of the JDK is asked for. */
    List<ExecutableElement> runOf(TypeElement asked) {
        return runOf.computeIfAbsent(asked, type -> {
            List<ExecutableElement> all = new ArrayList<>();
            RUN_OF.forEach((name, methods) -> {
                if (project.isSubtype(type, name)) {
                    methods.forEach(m -> all.add(method(m)));
                }
            });
            all.sort((a, b) -> a.getSimpleName().toString().compareTo(b.getSimpleName().toString()));
            return all;
        });
    }

    /** A method of the JDK by its full name; of several with the name the first. */
    ExecutableElement method(String path) {
        return named.computeIfAbsent(path, p -> {
            int end = p.lastIndexOf('.');
            return ElementFilter.methodsIn(project.named(p.substring(0, end)).getEnclosedElements()).stream()
                    .filter(m -> m.getSimpleName().contentEquals(p.substring(end + 1))).findFirst().orElseThrow();
        });
    }
}
