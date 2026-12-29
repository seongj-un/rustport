import java.io.File;
import java.io.IOException;
import java.nio.ByteBuffer;
import java.nio.charset.CharacterCodingException;
import java.nio.charset.StandardCharsets;
import java.nio.file.FileVisitResult;
import java.nio.file.FileVisitor;
import java.nio.file.Files;
import java.nio.file.LinkOption;
import java.nio.file.Path;
import java.nio.file.SimpleFileVisitor;
import java.nio.file.attribute.BasicFileAttributes;
import java.util.ArrayList;
import java.util.List;
import java.util.Map;
import java.util.TreeMap;
import java.util.regex.Matcher;
import java.util.regex.Pattern;

/** A source folder: the Kotlin files of the program, and what a program may not have beside them. */
final class Folder {
    private static final int MAX_FILES = 2000;
    private static final long MAX_FILE = 4L << 20;
    private static final long MAX_TOTAL = 32L << 20;
    /** Errors and dependencies named in one message. */
    private static final int SHOWN = 20;
    /** What the JDK reads for the bytes of a name that are no character. */
    private static final int UNREADABLE = 0xFFFD;

    private static final Pattern XML_DEPENDENCY = Pattern.compile("<dependency[\\s>](?s:.*?)(?:</dependency>|\\z)");
    /** A block that is not empty. */
    private static final Pattern GRADLE_DEPENDENCIES = Pattern.compile("\\bdependencies\\s*\\{\\s*(?=[^\\s}])");
    /** What every build of a Kotlin program names, or only its tests do: kotlin("stdlib"), kotlin-test, testImplementation(..). */
    private static final Pattern STANDARD = Pattern.compile("kotlin\\s*\\(\\s*\"(?:stdlib[\\w-]*|test[\\w-]*)\"|kotlin-(?:stdlib|test)\\b"
            + "|^\\s*test\\w+\\b|<scope>\\s*test\\s*</scope>");
    private static final Pattern MANIFEST_MAIN = Pattern.compile("(?m)^Main-Class:\\s*(\\S+)\\s*$");
    private static final Pattern MANIFEST_PATH = Pattern.compile("(?m)^Class-Path:\\s*\\S");

    final Path root;
    /** The files by their path below the folder, as they are. */
    final Map<String, String> texts = new TreeMap<>();
    /** The {@code Main-Class} of a manifest in the folder. */
    String manifestMain;

    private final Report report;
    private final List<String> dependencies = new ArrayList<>();
    private long total;

    Folder(Path root, Report report) {
        this.root = root;
        this.report = report;
    }

    void read() throws Refused, IOException {
        BasicFileAttributes top = Files.readAttributes(root, BasicFileAttributes.class, LinkOption.NOFOLLOW_LINKS);
        if (!top.isDirectory()) {
            throw new Refused("the source folder is not a folder: " + root);
        }
        walk();
        if (!dependencies.isEmpty()) {
            throw new Refused("only the standard library is supported, and a build file names dependencies: "
                    + shown(dependencies));
        }
    }

    private void walk() throws Refused, IOException {
        List<Refused> refused = new ArrayList<>();
        FileVisitor<Path> visitor = new SimpleFileVisitor<>() {
            @Override
            public FileVisitResult preVisitDirectory(Path dir, BasicFileAttributes attributes) throws IOException {
                String name = dir.getFileName().toString();
                if (!dir.equals(root) && name.startsWith(".")) {
                    return FileVisitResult.SKIP_SUBTREE;
                }
                if (isTestTree(dir)) {
                    report.note(relative(dir) + ": tests of the project, not read");
                    return FileVisitResult.SKIP_SUBTREE;
                }
                return FileVisitResult.CONTINUE;
            }

            @Override
            public FileVisitResult visitFile(Path file, BasicFileAttributes attributes) throws IOException {
                try {
                    take(file, attributes);
                    return FileVisitResult.CONTINUE;
                } catch (Refused e) {
                    refused.add(e);
                    return FileVisitResult.TERMINATE;
                }
            }
        };
        Files.walkFileTree(root, visitor);
        if (!refused.isEmpty()) {
            throw refused.get(0);
        }
    }

    /** {@code test/kotlin} beside {@code main/kotlin}, as Maven and Gradle lay a project out. */
    private boolean isTestTree(Path dir) {
        Path tests = dir.getParent();
        return !dir.equals(root) && (dir.endsWith("kotlin") || dir.endsWith("java")) && !tests.equals(root) && tests.endsWith("test")
                && Files.isDirectory(tests.resolveSibling("main").resolve("kotlin"), LinkOption.NOFOLLOW_LINKS);
    }

    private void take(Path file, BasicFileAttributes attributes) throws Refused, IOException {
        String name = relative(file);
        if (attributes.isSymbolicLink()) {
            throw new Refused("link in the source folder (links are not followed): " + name);
        }
        if (!attributes.isRegularFile()) {
            throw new Refused("not a regular file: " + name);
        }
        String last = file.getFileName().toString();
        if (last.endsWith(".jar") && !last.equals("gradle-wrapper.jar")) {
            dependencies.add(name);
        } else if (last.endsWith(".kt")) {
            total += attributes.size();
            if (texts.size() == MAX_FILES || total > MAX_TOTAL) {
                throw new Refused("more than " + MAX_FILES + " Kotlin files or " + MAX_TOTAL + " bytes");
            }
            if (name.codePoints().anyMatch(c -> Character.isISOControl(c) || c == UNREADABLE)) {
                throw new Refused("file name with a control character, or not in UTF-8: " + name);
            }
            if (texts.put(name, content(file, name, attributes)) != null) {
                throw new Refused("two files with one name: " + name);
            }
        } else if (last.endsWith(".java")) {
            report.unsupported(name, "source file of another language (Java)");
        } else if (last.equals("pom.xml") || last.equals("ivy.xml")) {
            buildFile(name, withoutComments(content(file, name, attributes), "<!--", "-->", null), XML_DEPENDENCY);
        } else if (last.endsWith(".gradle") || last.endsWith(".gradle.kts")) {
            buildFile(name, withoutComments(content(file, name, attributes), "/*", "*/", "//"), GRADLE_DEPENDENCIES);
        } else if (last.endsWith(".kts")) {
            report.unsupported(name, "script (.kts)");
        } else if (last.equals("MANIFEST.MF")) {
            manifest(name, content(file, name, attributes));
        }
    }

    private String relative(Path file) {
        String name = root.relativize(file).toString();
        // Elsewhere a backslash is a character of the name like any other.
        return File.separatorChar == '\\' ? name.replace('\\', '/') : name;
    }

    private static String content(Path file, String name, BasicFileAttributes attributes) throws Refused, IOException {
        if (attributes.size() > MAX_FILE) {
            throw new Refused("file larger than " + MAX_FILE + " bytes: " + name);
        }
        byte[] bytes;
        try (var in = Files.newInputStream(file, LinkOption.NOFOLLOW_LINKS)) {
            bytes = in.readNBytes((int) MAX_FILE);
        }
        try {
            return StandardCharsets.UTF_8.newDecoder().decode(ByteBuffer.wrap(bytes)).toString();
        } catch (CharacterCodingException e) {
            throw new Refused("not a UTF-8 text: " + name);
        }
    }

    /** Adds the places where a build file names a dependency, comments left out. */
    private void buildFile(String name, String code, Pattern dependency) {
        Matcher places = dependency.matcher(code);
        while (places.find()) {
            if (dependency == XML_DEPENDENCY) {
                named(name, code, places.start(), places.end());
                continue;
            }
            // Each line of the block, up to the brace that closes it.
            int open = 1;
            int start = places.end();
            for (int at = start; at < code.length() && open > 0; at++) {
                char c = code.charAt(at);
                open += c == '{' ? 1 : c == '}' ? -1 : 0;
                if (c == '\n' || open == 0) {
                    named(name, code, start, at);
                    start = at + 1;
                }
            }
        }
    }

    private void named(String name, String code, int from, int to) {
        String text = code.substring(from, to);
        if (text.chars().anyMatch(Character::isLetter) && !STANDARD.matcher(text).find()) {
            int blank = 0;
            while (Character.isWhitespace(text.charAt(blank))) {
                blank++;
            }
            dependencies.add(name + ":" + (1 + code.substring(0, from + blank).chars().filter(c -> c == '\n').count()));
        }
    }

    /** The text with nothing but the line breaks of its comments; {@code line} starts one that ends with the line. */
    private static String withoutComments(String text, String open, String close, String line) {
        StringBuilder code = new StringBuilder(text.length());
        boolean closes = true;
        int at = 0;
        while (at < text.length()) {
            int end = at;
            if (closes && text.startsWith(open, at)) {
                int found = text.indexOf(close, at + open.length());
                closes = found >= 0;
                end = closes ? found + close.length() : at;
            } else if (line != null && text.startsWith(line, at)) {
                int found = text.indexOf('\n', at);
                end = found < 0 ? text.length() : found;
            }
            if (end == at) {
                code.append(text.charAt(at++));
            }
            for (; at < end; at++) {
                if (text.charAt(at) == '\n') {
                    code.append('\n');
                }
            }
        }
        return code.toString();
    }

    private void manifest(String name, String text) {
        Matcher main = MANIFEST_MAIN.matcher(text);
        if (main.find()) {
            manifestMain = main.group(1);
        }
        if (MANIFEST_PATH.matcher(text).find()) {
            dependencies.add(name + " (Class-Path)");
        }
    }

    static String shown(List<String> all) {
        String rest = all.size() > SHOWN ? "\n(" + (all.size() - SHOWN) + " more)" : "";
        return "\n" + String.join("\n", all.subList(0, Math.min(SHOWN, all.size()))) + rest;
    }
}
