import java.util.ArrayDeque;
import java.util.ArrayList;
import java.util.Deque;
import java.util.HashMap;
import java.util.HashSet;
import java.util.List;
import java.util.Map;
import java.util.Optional;
import java.util.Set;
import javax.lang.model.element.ElementKind;
import javax.lang.model.element.ExecutableElement;
import javax.lang.model.element.TypeElement;
import javax.lang.model.type.ArrayType;
import javax.lang.model.type.DeclaredType;
import javax.lang.model.type.TypeKind;
import javax.lang.model.type.TypeMirror;
import javax.lang.model.util.Types;

/** {@link LibraryTable} by type and member. */
final class Library {
    /** A member: its text in the table, its words and its unchecked exceptions. */
    record Member(String owner, String text, Set<String> words, List<String> raises) {
        boolean is(String word) {
            return words.contains(word);
        }

        /** As {@code library_calls} names it: {@code java.util.List.get(int)}. */
        String path() {
            return owner + "." + text;
        }
    }

    private record Entry(Set<String> words, Map<String, Member> members) {}

    private record Lookup(TypeElement start, ExecutableElement method) {}

    private final Types types;
    private final Map<String, Entry> entries = new HashMap<>();
    /** The exceptions of the table by simple name. */
    private final Map<String, String> exceptions = new HashMap<>();
    private final Map<Lookup, Optional<Member>> found = new HashMap<>();
    private final Map<ExecutableElement, String> signatures = new HashMap<>();

    Library(Types types) {
        this.types = types;
        for (String part : LibraryTable.ALL) {
            part.lines().filter(l -> l.startsWith("= ")).forEach(line -> {
                String[] words = line.substring(2).split(" ");
                entries.put(words[0], new Entry(new HashSet<>(List.of(words)), new HashMap<>()));
                if (words[0].endsWith("Exception") || words[0].endsWith("Error")) {
                    exceptions.put(words[0].substring(words[0].lastIndexOf('.') + 1), words[0]);
                }
            });
        }
        for (String part : LibraryTable.ALL) {
            String type = null;
            for (String line : part.split("\n")) {
                if (line.startsWith("= ")) {
                    type = line.substring(2).split(" ")[0];
                    continue;
                }
                for (String member : line.split(";")) {
                    if (!member.isBlank()) {
                        add(type, member.strip());
                    }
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

    boolean knows(TypeElement type) {
        return entries.containsKey(type.getQualifiedName().toString());
    }

    /** Whether the table gives the type this word. */
    boolean is(TypeElement type, String word) {
        Entry entry = entries.get(type.getQualifiedName().toString());
        return entry != null && entry.words().contains(word);
    }

    /** A field, or null when the table does not have it. */
    Member field(TypeElement owner, String name) {
        Entry entry = entries.get(owner.getQualifiedName().toString());
        return entry == null ? null : entry.members().get(name);
    }

    /**
     * A method or constructor as called on a value of {@code start}: the entry
     * of that type, or of the nearest type above it that has one. Null when no
     * type has it.
     */
    Member method(TypeElement start, ExecutableElement method) {
        return found.computeIfAbsent(new Lookup(start, method), this::find).orElse(null);
    }

    private Optional<Member> find(Lookup lookup) {
        String signature = signature(lookup.method());
        String any = signature.substring(0, signature.indexOf('(')) + "(*)";
        Deque<TypeElement> queue = new ArrayDeque<>(List.of(lookup.start(), (TypeElement) lookup.method().getEnclosingElement()));
        Set<TypeElement> seen = new HashSet<>();
        while (!queue.isEmpty()) {
            TypeElement type = queue.poll();
            if (!seen.add(type)) {
                continue;
            }
            Entry entry = entries.get(type.getQualifiedName().toString());
            if (entry != null) {
                Member member = entry.members().getOrDefault(signature, entry.members().get(any));
                if (member != null) {
                    return Optional.of(member);
                }
            }
            if (lookup.method().getKind() == ElementKind.CONSTRUCTOR) {
                break;
            }
            for (TypeMirror above : types.directSupertypes(type.asType())) {
                queue.add((TypeElement) ((DeclaredType) above).asElement());
            }
        }
        return Optional.empty();
    }

    /** The name and the simple names of the erased parameter types. */
    String signature(ExecutableElement method) {
        return signatures.computeIfAbsent(method, m -> {
            StringBuilder text = new StringBuilder(m.getKind() == ElementKind.CONSTRUCTOR ? "new" : m.getSimpleName()).append('(');
            for (int i = 0; i < m.getParameters().size(); i++) {
                text.append(i == 0 ? "" : ",").append(simpleName(types.erasure(m.getParameters().get(i).asType())));
            }
            return text.append(')').toString();
        });
    }

    private static String simpleName(TypeMirror erased) {
        if (erased.getKind() == TypeKind.ARRAY) {
            return simpleName(((ArrayType) erased).getComponentType()) + "[]";
        }
        if (erased.getKind() == TypeKind.DECLARED) {
            return ((DeclaredType) erased).asElement().getSimpleName().toString();
        }
        return erased.toString();
    }
}
