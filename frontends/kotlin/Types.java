import java.util.ArrayDeque;
import java.util.ArrayList;
import java.util.Deque;
import java.util.HashMap;
import java.util.HashSet;
import java.util.LinkedHashSet;
import java.util.List;
import java.util.Map;
import java.util.Set;
import org.jetbrains.kotlin.builtins.jvm.JavaToKotlinClassMap;
import org.jetbrains.kotlin.ir.declarations.IrClass;
import org.jetbrains.kotlin.ir.declarations.IrTypeParameter;
import org.jetbrains.kotlin.ir.types.IrSimpleType;
import org.jetbrains.kotlin.ir.types.IrType;
import org.jetbrains.kotlin.ir.types.IrTypeArgument;
import org.jetbrains.kotlin.ir.types.IrTypeProjection;
import org.jetbrains.kotlin.ir.types.SimpleTypeNullability;
import org.jetbrains.kotlin.ir.util.AdditionalIrUtilsKt;
import org.jetbrains.kotlin.name.ClassId;
import org.jetbrains.kotlin.name.FqName;
import org.jetbrains.kotlin.types.Variance;

/** What the compiler's types are on the JVM: the names of classes there, and how the IR writes a type. */
final class Types {
    /** Longer chains of bounds than any written one. */
    private static final int MAX_DEPTH = 12;
    private static final FqName FLEXIBLE = new FqName("kotlin.internal.ir.FlexibleNullability");
    private static final Map<String, String> PRIMITIVES = Map.of("kotlin.Byte", "byte", "kotlin.Short", "short", "kotlin.Int", "int",
            "kotlin.Long", "long", "kotlin.Float", "float", "kotlin.Double", "double", "kotlin.Char", "char", "kotlin.Boolean", "boolean");
    private static final Map<String, String> UNSIGNED = Map.of("kotlin.UByte", "byte", "kotlin.UShort", "short", "kotlin.UInt", "int",
            "kotlin.ULong", "long");
    private static final Map<String, String> ARRAYS = arrays();
    static final String OBJECT = "java.lang.Object";
    static final String STRING = "java.lang.String";

    private final Project project;
    private final Map<IrClass, String> names = new HashMap<>();
    private final Map<IrClass, Set<String>> above = new HashMap<>();

    Types(Project project) {
        this.project = project;
    }

    /** The element of {@code kotlin.IntArray} and the others with one of their own. */
    private static Map<String, String> arrays() {
        Map<String, String> all = new HashMap<>();
        PRIMITIVES.keySet().forEach(name -> all.put(name + "Array", name));
        UNSIGNED.keySet().forEach(name -> all.put(name + "Array", name));
        return all;
    }

    // Classes.

    /** The class or interface of a value; null for type parameters. */
    static IrClass classOf(IrType type) {
        return type instanceof IrSimpleType simple && simple.getClassifier().getOwner() instanceof IrClass found ? found : null;
    }

    static IrTypeParameter parameter(IrType type) {
        return type instanceof IrSimpleType simple && simple.getClassifier().getOwner() instanceof IrTypeParameter found ? found : null;
    }

    /** What a value of the type is at least: for a type parameter its bound. */
    static IrType bound(IrType type) {
        IrType at = type;
        for (int i = 0; i < MAX_DEPTH && parameter(at) != null; i++) {
            List<IrType> bounds = parameter(at).getSuperTypes();
            if (bounds.isEmpty()) {
                break;
            }
            at = bounds.get(0);
        }
        return at;
    }

    static String kotlinName(IrClass type) {
        return AdditionalIrUtilsKt.getKotlinFqName(type).asString();
    }

    private static String kotlinName(IrType type) {
        IrClass found = classOf(type);
        return found == null ? "" : kotlinName(found);
    }

    /** The name the class has in the table and the IR: {@code java.util.List}, {@code java.util.Map.Entry}, {@code kotlin.Pair}. */
    String name(IrClass type) {
        return names.computeIfAbsent(type, t -> {
            String name = kotlinName(t).replaceFirst("^kotlin\\.reflect\\.KFunction(?=\\d)", "kotlin.Function");
            // The interfaces of functions keep the short name they have in Kotlin.
            ClassId java = name.matches("kotlin\\.Function\\d+") ? null
                    : JavaToKotlinClassMap.INSTANCE.mapKotlinToJava(new FqName(name).toUnsafe());
            return java == null ? name : java.asFqNameString();
        });
    }

    /** {@code java.util.Map$Entry}. */
    String binaryName(IrClass type) {
        String name = name(type);
        int nested = 0;
        for (Object at = type.getParent(); at instanceof IrClass outer; at = outer.getParent()) {
            nested++;
        }
        StringBuilder binary = new StringBuilder(name);
        for (int at = name.lastIndexOf('.'); nested > 0 && at >= 0; at = name.lastIndexOf('.', at - 1), nested--) {
            binary.setCharAt(at, '$');
        }
        return binary.toString();
    }

    /** The name of the class of a value; that of Object for a type parameter without a bound, null for an array. */
    String name(IrType type) {
        IrClass found = classOf(bound(type));
        return found == null || isArray(found) ? null : name(found);
    }

    boolean is(IrType type, String name) {
        return name.equals(name(type));
    }

    static boolean isArray(IrClass type) {
        String name = kotlinName(type);
        return name.equals("kotlin.Array") || ARRAYS.containsKey(name);
    }

    static boolean isArray(IrType type) {
        return classOf(type) != null && isArray(classOf(type));
    }

    /** The names of the class and of everything above it, nearest first. */
    Set<String> above(IrClass type) {
        Set<String> known = above.get(type);
        if (known == null) {
            known = new LinkedHashSet<>();
            Deque<IrClass> queue = new ArrayDeque<>(List.of(type));
            Set<IrClass> seen = new HashSet<>();
            while (!queue.isEmpty()) {
                IrClass at = queue.poll();
                if (seen.add(at)) {
                    known.add(name(at));
                    supertypes(at).forEach(queue::add);
                }
            }
            known.add(OBJECT);
            above.put(type, known);
        }
        return known;
    }

    static List<IrClass> supertypes(IrClass type) {
        List<IrClass> all = new ArrayList<>();
        for (IrType each : type.getSuperTypes()) {
            if (classOf(each) != null) {
                all.add(classOf(each));
            }
        }
        return all;
    }

    /** Whether a value of the type is one of the class with this name. */
    boolean isSubtype(IrType type, String name) {
        IrType at = bound(type);
        return classOf(at) != null && !isArray(at) && above(classOf(at)).contains(name);
    }

    /** Whether every value of the one type is one of the other, by their classes. */
    boolean isUpcast(IrType from, IrType to) {
        if (isNullable(from) && !isNullable(to)) {
            return false;
        }
        if (isNothing(from)) {
            return true;
        }
        if (parameter(to) != null) {
            return parameter(from) == parameter(to);
        }
        String name = name(to);
        return name == null ? isArray(from) && erased(from).equals(erased(to)) : name.equals(OBJECT) || isSubtype(from, name);
    }

    // Values.

    /** {@code T!}: Java gave it and says nothing of null. */
    static boolean isFlexible(IrType type) {
        return AdditionalIrUtilsKt.hasAnnotation(type.getAnnotations(), FLEXIBLE);
    }

    /** {@code T?}. */
    static boolean isNullable(IrType type) {
        return isMarked(type) && !isFlexible(type);
    }

    /** Whether a parameter of the type takes null: {@code T} does, unless it is one of {@code T : Any}. */
    static boolean takesNull(IrType type) {
        return isNullable(type) || isFlexible(type) || parameter(type) != null && parameter(type).getSuperTypes().stream().allMatch(Types::takesNull);
    }

    /** {@code T?} and {@code T!}. */
    static boolean isMarked(IrType type) {
        return type instanceof IrSimpleType simple && simple.getNullability() == SimpleTypeNullability.MARKED_NULLABLE;
    }

    /** {@code int} for Int and for UInt; null for anything else, {@code Int?} too. */
    static String primitive(IrType type) {
        String name = isMarked(type) ? "" : kotlinName(type);
        return PRIMITIVES.getOrDefault(name, UNSIGNED.get(name));
    }

    /** The same for {@code Int?} and {@code Int!}. */
    static String unboxed(IrType type) {
        String name = kotlinName(type);
        return PRIMITIVES.getOrDefault(name, UNSIGNED.get(name));
    }


    static boolean isWhole(IrType type) {
        String name = unboxed(type);
        return name != null && !name.equals("float") && !name.equals("double") && !name.equals("boolean");
    }

    static boolean isUnit(IrType type) {
        return kotlinName(type).equals("kotlin.Unit") && !isMarked(type);
    }

    static boolean isNothing(IrType type) {
        return kotlinName(type).equals("kotlin.Nothing");
    }

    static boolean isString(IrType type) {
        return kotlinName(type).equals("kotlin.String");
    }

    static boolean isFunction(IrType type) {
        return kotlinName(type).matches("kotlin\\.(reflect\\.K)?Function\\d+");
    }

    /** What is between the angle brackets; for {@code *} null. */
    static List<IrType> arguments(IrType type) {
        List<IrType> all = new ArrayList<>();
        if (type instanceof IrSimpleType simple) {
            for (IrTypeArgument each : simple.getArguments()) {
                all.add(each instanceof IrTypeProjection given ? given.getType() : null);
            }
        }
        return all;
    }

    /** What an array holds. */
    static IrType element(IrType array) {
        List<IrType> arguments = arguments(array);
        return arguments.isEmpty() ? null : arguments.get(0);
    }

    // Names in signatures.

    /** The name of the erased type, a type of the program by its item: {@code int}, {@code java.util.List}, {@code Row[]}. */
    String erased(IrType type) {
        String primitive = primitive(type);
        if (primitive != null) {
            // Not the one of the JVM: f(Int) and f(UInt) are two functions.
            return UNSIGNED.containsKey(kotlinName(type)) ? kotlinName(type) : primitive;
        }
        IrType at = bound(type);
        IrClass found = classOf(at);
        if (found == null || Types.isNothing(at)) {
            return found == null ? OBJECT : "java.lang.Void";
        }
        if (isArray(found)) {
            String own = ARRAYS.get(kotlinName(found));
            IrType element = element(at);
            return (own != null ? PRIMITIVES.getOrDefault(own, own) : element == null ? OBJECT : boxed(element)) + "[]";
        }
        Project.TypeInfo info = project.type(found);
        return info != null ? info.name : name(found);
    }

    /** The same where only an object can be: {@code java.lang.Integer} for Int. */
    private String boxed(IrType type) {
        IrClass found = classOf(type);
        return primitive(type) != null && found != null ? name(found) : erased(type);
    }

    /** The erased type as the tables name it: {@code int}, {@code List}, {@code Object[]}. */
    static String simple(String erased) {
        return erased.substring(erased.lastIndexOf('.') + 1);
    }

    // The IR.

    void write(Json json, IrType type) {
        write(json, type, isNullable(type));
    }

    private void write(Json json, IrType type, boolean nullable) {
        write(json, type, nullable, null, null);
    }

    /**
     * {@code nullable}: whether null can be there, which the type alone does
     * not say of a value of Java. {@code places} say it of what the value holds.
     */
    void write(Json json, IrType type, boolean nullable, Shapes.Shape places, Graph graph) {
        if (nullable) {
            json.open('{').field("kind", "jvm_nullable").key("target");
        }
        boolean boxed = unboxed(type) != null && isMarked(type);
        plain(json, type, boxed, places, graph);
        if (nullable) {
            json.close('}');
        }
    }

    private void plain(Json json, IrType type, boolean boxed, Shapes.Shape places, Graph graph) {
        String primitive = unboxed(type);
        if (boxed) {
            json.open('{').field("kind", "jvm_boxed").key("of");
        }
        json.open('{');
        IrClass found = classOf(type);
        if (primitive != null) {
            primitive(json, kotlinName(found), primitive);
        } else if (parameter(type) != null) {
            json.field("kind", "type_param").field("name", parameter(type).getName().asString());
        } else if (found == null) {
            json.field("kind", "other").field("text", "unknown");
        } else if (isNothing(type)) {
            json.field("kind", "never");
        } else if (isString(type)) {
            json.field("kind", "string");
        } else if (isArray(found)) {
            json.field("kind", "jvm_array").key("element");
            String own = ARRAYS.get(kotlinName(found));
            if (own == null) {
                argument(json, ((IrSimpleType) type).getArguments().get(0), true, part(places, 0), graph);
            } else {
                json.open('{');
                primitive(json, own, PRIMITIVES.get(own));
                json.close('}');
            }
        } else {
            Project.TypeInfo info = project.type(found);
            if (info == null) {
                json.field("kind", "runtime").field("name", name(found));
            } else {
                json.field("kind", "named").field("name", info.name).field("file", info.unit.file);
            }
            json.key("args").open('[');
            // Behind its own an inner class has those of the class around it, which Java does not write.
            List<IrTypeArgument> args = ((IrSimpleType) type).getArguments();
            for (int i = 0; i < Math.min(args.size(), found.getTypeParameters().size()); i++) {
                argument(json, args.get(i), false, part(places, i), graph);
            }
            json.close(']');
        }
        json.close('}');
        if (boxed) {
            json.close('}');
        }
    }

    /** Kotlin's unsigned numbers keep their own name: no type of Java is one. */
    private static void primitive(Json json, String kotlin, String name) {
        if (UNSIGNED.containsKey(kotlin)) {
            json.field("kind", "runtime").field("name", kotlin).key("args").open('[').close(']');
            return;
        }
        switch (name) {
            case "boolean" -> json.field("kind", "boolean");
            case "char" -> json.field("kind", "jvm_char");
            case "float", "double" -> json.field("kind", "jvm_float").field("bits", name.equals("float") ? 32 : 64);
            default -> json.field("kind", "jvm_int").field("bits", switch (name) {
                case "byte" -> 8;
                case "short" -> 16;
                case "int" -> 32;
                default -> 64;
            });
        }
    }

    private static Shapes.Shape part(Shapes.Shape places, int i) {
        return places == null || i >= places.args().length ? null : places.args()[i];
    }

    /** {@code array}: {@code Array<out T>} is written as the array it is, its element cannot be told from the outside. */
    private void argument(Json json, IrTypeArgument argument, boolean array, Shapes.Shape places, Graph graph) {
        IrType type = argument instanceof IrTypeProjection given ? given.getType() : null;
        Variance variance = argument instanceof IrTypeProjection given ? given.getVariance() : null;
        boolean plain = type != null && (array || variance == Variance.INVARIANT);
        if (!plain) {
            json.open('{').field("kind", "jvm_wildcard");
            json.field("bound", type == null ? "none" : variance == Variance.IN_VARIANCE ? "super" : "extends").key("target");
        }
        if (type == null) {
            json.nothing();
        } else {
            // The compiler does not look at what goes into a List<String>.
            boolean nullable = isNullable(type) || places != null && parameter(type) == null && graph.has(places.node(), Graph.NULL);
            if (nullable) {
                json.open('{').field("kind", "jvm_nullable").key("target");
            }
            plain(json, type, unboxed(type) != null, places, graph);
            if (nullable) {
                json.close('}');
            }
        }
        if (!plain) {
            json.close('}');
        }
    }
}
