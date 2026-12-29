import java.lang.reflect.Executable;
import java.lang.reflect.Type;
import java.lang.reflect.TypeVariable;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.HashMap;
import java.util.HashSet;
import java.util.LinkedHashSet;
import java.util.List;
import java.util.Map;
import java.util.Set;
import org.jetbrains.kotlin.ir.declarations.IrClass;
import org.jetbrains.kotlin.ir.declarations.IrConstructor;
import org.jetbrains.kotlin.ir.declarations.IrFunction;
import org.jetbrains.kotlin.ir.expressions.IrFunctionAccessExpression;

/**
 * The exceptions of the libraries. Kotlin does not tell checked ones apart
 * and leaves the {@code throws} clauses of the JDK out of what it reads, so
 * they are asked of the JDK this runs on. No class is initialised for it.
 */
final class Throwing {
    private final Project project;
    private final Map<String, Named> named = new HashMap<>();
    private final Map<IrFunction, List<Type>> clauses = new HashMap<>();

    Throwing(Project project) {
        this.project = project;
    }

    /** The class of an exception by its name on the JVM. */
    Named named(String name) {
        return named.computeIfAbsent(name, n -> {
            IrClass type = project.find(n);
            if (type == null) {
                throw new IllegalStateException("no class " + n);
            }
            return new Named(n, names(type));
        });
    }

    Named named(IrClass type) {
        Project.TypeInfo info = project.type(type);
        String name = info != null && info.tree == type ? info.binaryName : project.types.name(type);
        return named.computeIfAbsent(name, n -> new Named(n, names(type)));
    }

    private Set<String> names(IrClass type) {
        Set<String> all = new LinkedHashSet<>();
        List<IrClass> queue = new ArrayList<>(List.of(type));
        for (int i = 0; i < queue.size(); i++) {
            Project.TypeInfo info = project.type(queue.get(i));
            all.add(info != null ? info.binaryName : project.types.name(queue.get(i)));
            queue.addAll(Types.supertypes(queue.get(i)));
        }
        return all;
    }

    static boolean isUnchecked(Named exception) {
        return exception.above().contains("java.lang.RuntimeException") || exception.above().contains("java.lang.Error");
    }

    /** The checked exceptions of a call into the JDK. */
    List<Named> checked(IrFunctionAccessExpression tree, IrFunction called) {
        List<Named> all = new ArrayList<>();
        for (Type each : clauses.computeIfAbsent(called, this::clause)) {
            IrClass type = null;
            if (each instanceof TypeVariable<?> variable) {
                for (int i = 0; i < called.getTypeParameters().size() && tree != null; i++) {
                    if (called.getTypeParameters().get(i).getName().asString().equals(variable.getName())) {
                        type = Types.classOf(Types.bound(tree.getTypeArguments().get(i)));
                    }
                }
            } else {
                type = project.find(each.getTypeName());
            }
            Named exception = type == null ? null : named(type);
            if (exception != null && (each instanceof TypeVariable || !isUnchecked(exception))) {
                all.add(exception);
            }
        }
        return all;
    }

    private List<Type> clause(IrFunction called) {
        IrFunction real = Project.target(called);
        if (!(real.getParent() instanceof IrClass owner) || !project.types.name(owner).startsWith("java")) {
            return List.of();
        }
        String signature = project.library.signature(real);
        Class<?> type = load(project.types.name(owner));
        if (type == null) {
            return List.of();
        }
        List<Executable> all = new ArrayList<>(real instanceof IrConstructor ? Arrays.asList(type.getDeclaredConstructors())
                : Arrays.stream(type.getDeclaredMethods()).filter(m -> !m.isBridge()).toList());
        Set<Type> found = new HashSet<>();
        for (Executable each : all) {
            String name = real instanceof IrConstructor ? "new" : each.getName();
            String params = String.join(",", Arrays.stream(each.getParameterTypes()).map(Class::getSimpleName).toList());
            if (signature.equals(name + "(" + params + ")")) {
                found.addAll(Arrays.asList(each.getGenericExceptionTypes()));
            }
        }
        return List.copyOf(found);
    }

    /** {@code java.util.Map.Entry} is {@code java.util.Map$Entry} here. */
    private static Class<?> load(String name) {
        String at = name;
        while (true) {
            try {
                return Class.forName(at, false, ClassLoader.getPlatformClassLoader());
            } catch (ClassNotFoundException e) {
                int dot = at.lastIndexOf('.');
                if (dot < 0) {
                    return null;
                }
                at = at.substring(0, dot) + "$" + at.substring(dot + 1);
            }
        }
    }
}
