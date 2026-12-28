import java.util.ArrayList;
import java.util.Arrays;
import java.util.HashMap;
import java.util.HashSet;
import java.util.List;
import java.util.Map;
import java.util.Optional;
import java.util.Set;
import org.jetbrains.kotlin.ir.declarations.IrClass;
import org.jetbrains.kotlin.ir.declarations.IrConstructor;
import org.jetbrains.kotlin.ir.declarations.IrFunction;
import org.jetbrains.kotlin.ir.declarations.IrSimpleFunction;
import org.jetbrains.kotlin.ir.declarations.IrValueParameter;
import org.jetbrains.kotlin.ir.expressions.IrFunctionAccessExpression;
import org.jetbrains.kotlin.ir.symbols.IrPropertySymbol;
import org.jetbrains.kotlin.ir.symbols.IrSimpleFunctionSymbol;
import org.jetbrains.kotlin.ir.util.AdditionalIrUtilsKt;

/**
 * The tables of the libraries by type and member: {@link LibraryTable} for
 * the JDK, {@link KotlinTable} for the standard library of Kotlin. A member
 * has the name it has on the JVM: {@code java.lang.String.charAt(int)} for
 * {@code text[0]}, {@code java.util.Map.keySet()} for {@code map.keys}.
 */
final class Library {
    /** A member: its text in the table, its words and its exceptions. */
    record Member(String owner, String text, Set<String> words, List<String> raises) {
        boolean is(String word) {
            return words.contains(word);
        }

        /** As {@code library_calls} names it: {@code java.util.List.get(int)}. */
        String path() {
            return owner + "." + text;
        }

        String name() {
            int params = text.indexOf('(');
            return params < 0 ? text : text.substring(0, params);
        }
    }

    private record Entry(Set<String> words, Map<String, Member> members) {}

    private record Lookup(IrClass start, IrFunction method) {}

    /** Arithmetic and the like: part of the language, not calls of a library. */
    private static final Set<String> OPERATORS = Set.of("plus", "minus", "times", "div", "rem", "unaryMinus", "unaryPlus", "inc", "dec",
            "and", "or", "xor", "inv", "shl", "shr", "ushr", "not", "compareTo", "toByte", "toShort", "toInt", "toLong", "toFloat",
            "toDouble", "toChar", "toUByte", "toUShort", "toUInt", "toULong", "equals", "rangeTo", "rangeUntil");
    private static final Set<String> NUMBERS = Set.of("java.lang.Byte", "java.lang.Short", "java.lang.Integer", "java.lang.Long",
            "java.lang.Float", "java.lang.Double", "java.lang.Character", "java.lang.Boolean");
    private static final Map<String, String> CONVERSIONS = Map.of("toByte", "byteValue", "toShort", "shortValue", "toInt", "intValue",
            "toLong", "longValue", "toFloat", "floatValue", "toDouble", "doubleValue");

    private final Types types;
    private final Map<String, Entry> entries = new HashMap<>();
    /** The exceptions of the tables by simple name. */
    private final Map<String, String> exceptions = new HashMap<>();
    private final Map<Lookup, Optional<Member>> found = new HashMap<>();
    private final Map<IrFunction, String> signatures = new HashMap<>();

    Library(Types types) {
        this.types = types;
        List<String> parts = new ArrayList<>(Arrays.asList(LibraryTable.ALL));
        parts.addAll(Arrays.asList(KotlinTable.ALL));
        for (String part : parts) {
            part.lines().filter(l -> l.startsWith("= ")).forEach(line -> {
                String[] words = line.substring(2).split(" ");
                entries.computeIfAbsent(words[0], w -> new Entry(new HashSet<>(), new HashMap<>())).words().addAll(List.of(words));
                if (words[0].endsWith("Exception") || words[0].endsWith("Error") || words[0].endsWith(".Throwable")) {
                    exceptions.put(words[0].substring(words[0].lastIndexOf('.') + 1), words[0]);
                }
            });
        }
        for (String part : parts) {
            read(part);
        }
    }

    /** {@code [Iterable Sequence]} on the line before {@code sum()}: {@code sum(Iterable)} and {@code sum(Sequence)}. */
    private void read(String part) {
        String type = null;
        String[] on = {};
        for (String line : part.split("\n")) {
            if (line.startsWith("= ")) {
                type = line.substring(2).split(" ")[0];
                on = new String[] {};
                continue;
            }
            if (line.startsWith("[")) {
                on = line.substring(1, line.length() - 1).split(" ");
                continue;
            }
            for (String member : line.split(";")) {
                String text = member.strip();
                if (text.isEmpty()) {
                    continue;
                }
                if (on.length == 0) {
                    add(type, text);
                }
                for (String receiver : on) {
                    int open = text.indexOf('(') + 1;
                    add(type, text.substring(0, open) + receiver + (text.charAt(open) == ')' ? "" : ",") + text.substring(open));
                }
            }
        }
    }

    private void add(String type, String text) {
        String[] words = text.split(" ");
        Set<String> flags = new HashSet<>();
        List<String> raises = new ArrayList<>();
        for (int i = 1; i < words.length; i++) {
            if (Character.isUpperCase(words[i].charAt(0))) {
                String exception = exceptions.get(words[i]);
                if (exception == null) {
                    throw new IllegalStateException("no such exception in the table: " + text);
                }
                raises.add(exception);
            } else {
                flags.add(words[i]);
            }
        }
        entries.get(type).members().put(words[0], new Member(type, words[0], flags, List.copyOf(raises)));
    }

    /** Every member with its type, for the check that the libraries have it. */
    List<Member> all() {
        return entries.values().stream().flatMap(e -> e.members().values().stream()).toList();
    }

    Set<String> names() {
        return entries.keySet();
    }

    boolean knows(String type) {
        return entries.containsKey(type);
    }

    /** Whether a table gives the type this word. */
    boolean is(String type, String word) {
        Entry entry = entries.get(type);
        return entry != null && entry.words().contains(word);
    }


    /** A field, or null when the table does not have it. */
    Member field(String owner, String name) {
        Entry entry = entries.get(owner);
        return entry == null ? null : entry.members().get(name);
    }

    /**
     * A function as called on a value of {@code start}: the entry of that
     * type, or of the nearest type above it that has one; {@code start} is
     * null for what is called on nothing. Null when no type has it.
     */
    Member method(IrClass start, IrFunction method) {
        return found.computeIfAbsent(new Lookup(start, own(method)), this::find).orElse(null);
    }

    /** The member a call names; null when no type has it. */
    Member member(IrFunctionAccessExpression call) {
        IrFunction called = call.getSymbol().getOwner();
        boolean onValue = called.getDispatchReceiverParameter() != null && call.getArguments().get(0) != null;
        return method(onValue ? Types.classOf(Types.bound(call.getArguments().get(0).getType())) : null, called);
    }

    /** The library's own declaration of what a class of the program has from it. */
    private static IrFunction own(IrFunction method) {
        return Project.isInFile(method) ? Project.target(method) : method;
    }

    private Optional<Member> find(Lookup lookup) {
        String signature = signature(lookup.method());
        String any = signature.substring(0, signature.indexOf('(')) + "(*)";
        List<String> owners = new ArrayList<>();
        if (lookup.start() != null && !(lookup.method() instanceof IrConstructor)) {
            owners.addAll(types.above(lookup.start()));
        }
        owners.add(owner(lookup.method()));
        if (!(lookup.method() instanceof IrConstructor) && lookup.method().getParent() instanceof IrClass declared && !isFile(declared)) {
            owners.addAll(types.above(declared));
        }
        for (String owner : owners) {
            Entry entry = entries.get(owner);
            Member member = entry == null ? null : entry.members().getOrDefault(signature, entry.members().get(any));
            if (member != null) {
                return Optional.of(member);
            }
        }
        // EnumMap.get(Enum) is Map.get(Object): a table names the one above.
        if (lookup.method() instanceof IrSimpleFunction own) {
            for (IrSimpleFunctionSymbol above : own.getOverriddenSymbols()) {
                Optional<Member> member = find(new Lookup(lookup.start(), above.getOwner()));
                if (member.isPresent()) {
                    return member;
                }
            }
        }
        return Optional.empty();
    }

    /** What functions outside of classes are compiled into: Kotlin does not name it. */
    private static boolean isFile(IrClass type) {
        String origin = type.getOrigin().toString();
        return origin.contains("FILE_CLASS") || origin.contains("MULTIFILE");
    }

    /** The class that has the function, or for one outside of classes its package: {@code kotlin.collections}. */
    String owner(IrFunction method) {
        if (method.getParent() instanceof IrClass in) {
            if (!isFile(in)) {
                return types.name(in);
            }
            String name = Types.kotlinName(in);
            return name.substring(0, Math.max(0, name.lastIndexOf('.')));
        }
        return AdditionalIrUtilsKt.getKotlinFqName(method.getParent()).asString();
    }

    /** The name and the simple names of the erased parameter types, the receiver of an extension first. */
    String signature(IrFunction method) {
        return signatures.computeIfAbsent(method, m -> {
            StringBuilder text = new StringBuilder(name(m)).append('(');
            boolean first = true;
            for (IrValueParameter param : m.getParameters()) {
                if (param != m.getDispatchReceiverParameter()) {
                    text.append(first ? "" : ",").append(Types.simple(types.erased(param.getType())));
                    first = false;
                }
            }
            return text.append(')').toString();
        });
    }

    /** {@code java.lang.Object.toString()}. */
    String path(IrFunction method) {
        IrFunction own = own(method);
        return owner(own) + "." + signature(own);
    }

    /** The name on the JVM. */
    String name(IrFunction method) {
        if (method instanceof IrConstructor) {
            return "new";
        }
        IrPropertySymbol property = ((IrSimpleFunction) method).getCorrespondingPropertySymbol();
        String name = property != null ? property.getOwner().getName().asString() : method.getName().asString();
        String special = method.getParent() instanceof IrClass in && !isFile(in) ? special(in, name, property != null) : null;
        if (special != null) {
            return special;
        }
        return property == null ? name : Project.accessor(name, property.getOwner().getSetter() == method);
    }

    /** What Kotlin calls otherwise than the JDK. */
    private String special(IrClass in, String name, boolean isProperty) {
        String owner = types.name(in);
        Set<String> above = types.above(in);
        if (above.contains("java.lang.CharSequence")) {
            return isProperty ? name.equals("length") ? name : null : name.equals("get") ? "charAt" : null;
        }
        if (above.contains("java.util.Collection") || above.contains("java.util.Map")) {
            return switch (name) {
                case "size", "values" -> isProperty ? name : null;
                case "keys" -> isProperty ? "keySet" : null;
                case "entries" -> isProperty ? "entrySet" : null;
                case "removeAt" -> isProperty ? null : "remove";
                default -> null;
            };
        }
        if (owner.equals("java.lang.Enum")) {
            return isProperty && (name.equals("name") || name.equals("ordinal")) ? name : null;
        }
        return above.contains("java.lang.Number") ? CONVERSIONS.get(name) : null;
    }

    /** {@code a + b} and {@code a.toLong()} on numbers, {@code "a" + b}. */
    boolean isOperator(IrFunction method) {
        if (!(method.getParent() instanceof IrClass in)) {
            return false;
        }
        String owner = types.name(in);
        String name = method.getName().asString();
        return NUMBERS.contains(owner) && OPERATORS.contains(name) || owner.equals(Types.STRING) && name.equals("plus");
    }
}
