import com.sun.source.tree.CompilationUnitTree;
import com.sun.source.tree.LineMap;
import com.sun.source.tree.Tree;
import com.sun.source.util.JavacTask;
import com.sun.source.util.SourcePositions;
import com.sun.source.util.Trees;
import java.io.File;
import java.io.IOException;
import java.net.URI;
import java.net.URISyntaxException;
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
import java.util.Locale;
import java.util.Map;
import java.util.TreeMap;
import java.util.regex.Matcher;
import java.util.regex.Pattern;
import javax.tools.Diagnostic;
import javax.tools.DiagnosticCollector;
import javax.tools.JavaCompiler;
import javax.tools.JavaFileObject;
import javax.tools.SimpleJavaFileObject;
import javax.tools.StandardJavaFileManager;
import javax.tools.StandardLocation;
import javax.tools.ToolProvider;

/**
 * A source folder, read and attributed by the compiler of this JDK. Nothing of
 * the project is loaded or run: no annotation processors, no class or source
 * path, no output.
 */
final class Source {
    private static final int MAX_FILES = 2000;
    private static final long MAX_FILE = 4L << 20;
    private static final long MAX_TOTAL = 32L << 20;
    /** Characters of a line shown beside what is not supported. */
    private static final int EXCERPT = 120;
    /** Errors and dependencies named in one message. */
    private static final int SHOWN = 20;
    /** What the JDK reads for the bytes of a name that are no character. */
    private static final int UNREADABLE = 0xFFFD;

    private static final Pattern XML_DEPENDENCY = Pattern.compile("<dependency[\\s>]");
    /** A block that is not empty. */
    private static final Pattern GRADLE_DEPENDENCIES = Pattern.compile("\\bdependencies\\s*\\{\\s*(?=[^\\s}])");
    private static final Pattern MANIFEST_MAIN = Pattern.compile("(?m)^Main-Class:\\s*(\\S+)\\s*$");
    private static final Pattern MANIFEST_PATH = Pattern.compile("(?m)^Class-Path:\\s*\\S");

    /** One source file as the compiler read it. */
    record Unit(String file, CompilationUnitTree tree, String text, LineMap lines, SourcePositions positions) {
        long start(Tree at) {
            return positions.getStartPosition(tree, at);
        }

        long end(Tree at) {
            return positions.getEndPosition(tree, at);
        }

        int line(long offset) {
            return offset < 0 ? 0 : (int) lines.getLineNumber(offset);
        }

        int line(Tree at) {
            return line(start(at));
        }

        /** 1-based, in UTF-16 units: a tab is one. */
        int column(long offset) {
            return offset < 0 ? 0 : (int) (offset - lines.getStartPosition(line(offset))) + 1;
        }

        /** The start of a line without the blanks around it. */
        String excerpt(int line) {
            if (line < 1) {
                return "";
            }
            int from = (int) lines.getStartPosition(line);
            while (from < text.length() && (text.charAt(from) == ' ' || text.charAt(from) == '\t')) {
                from++;
            }
            int to = from;
            while (to < text.length() && text.charAt(to) != '\n' && text.charAt(to) != '\r' && to - from < EXCERPT) {
                to++;
            }
            if (to - from == EXCERPT && Character.isHighSurrogate(text.charAt(to - 1))) {
                to--;
            }
            return text.substring(from, to).stripTrailing();
        }

        String text(Tree at) {
            return text(start(at), end(at));
        }

        String text(long from, long to) {
            return from < 0 || to < from ? "" : text.substring((int) from, (int) to);
        }
    }

    /** A file handed to the compiler from memory: it is read once, here. */
    private static final class Text extends SimpleJavaFileObject {
        private final String text;

        Text(String file, String text) throws URISyntaxException {
            super(new URI("source", null, "/" + file, null), Kind.SOURCE);
            this.text = text;
        }

        /** The compiler gives the file back in a wrapper of its own. */
        static String file(JavaFileObject source) {
            return source.toUri().getPath().substring(1);
        }

        @Override
        public CharSequence getCharContent(boolean ignoreEncodingErrors) {
            return text;
        }
    }

    final Report report;
    final List<Unit> units = new ArrayList<>();
    /** The {@code Main-Class} of a manifest in the folder. */
    String manifestMain;
    JavacTask task;
    Trees trees;

    private final Path root;
    private final Map<String, String> texts = new TreeMap<>();
    private final List<String> dependencies = new ArrayList<>();
    private long total;

    Source(Path root, Report report) {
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
        if (!texts.isEmpty()) {
            compile();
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

    /** {@code test/java} beside {@code main/java}, as Maven and Gradle lay a project out. */
    private boolean isTestTree(Path dir) {
        Path tests = dir.getParent();
        return !dir.equals(root) && dir.endsWith("java") && !tests.equals(root) && tests.endsWith("test")
                && Files.isDirectory(tests.resolveSibling("main").resolve("java"), LinkOption.NOFOLLOW_LINKS);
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
        if (last.endsWith(".jar")) {
            dependencies.add(name);
        } else if (last.equals("module-info.java")) {
            report.unsupported(name, "module declaration (module-info.java)");
        } else if (last.endsWith(".java")) {
            total += attributes.size();
            if (texts.size() == MAX_FILES || total > MAX_TOTAL) {
                throw new Refused("more than " + MAX_FILES + " Java files or " + MAX_TOTAL + " bytes");
            }
            if (name.codePoints().anyMatch(c -> Character.isISOControl(c) || c == UNREADABLE)) {
                throw new Refused("file name with a control character, or not in UTF-8: " + name);
            }
            if (texts.put(name, content(file, name, attributes)) != null) {
                throw new Refused("two files with one name: " + name);
            }
        } else if (last.endsWith(".kt") || last.endsWith(".kts") && !last.startsWith("build.") && !last.startsWith("settings.")) {
            report.unsupported(name, "source file of another language (Kotlin)");
        } else if (last.equals("pom.xml") || last.equals("ivy.xml")) {
            buildFile(name, withoutComments(content(file, name, attributes), "<!--", "-->", null), XML_DEPENDENCY);
        } else if (last.endsWith(".gradle") || last.endsWith(".gradle.kts")) {
            buildFile(name, withoutComments(content(file, name, attributes), "/*", "*/", "//"), GRADLE_DEPENDENCIES);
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
        int line = 1;
        int counted = 0;
        while (places.find()) {
            // A Gradle match ends where the first dependency starts.
            int at = dependency == GRADLE_DEPENDENCIES ? places.end() : places.start();
            line += (int) code.substring(counted, at).chars().filter(c -> c == '\n').count();
            counted = at;
            dependencies.add(name + ":" + line);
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

    private void compile() throws Refused, IOException {
        JavaCompiler javac = ToolProvider.getSystemJavaCompiler();
        if (javac == null) {
            throw new Refused("this Java has no compiler: a JDK is needed");
        }
        DiagnosticCollector<JavaFileObject> problems = new DiagnosticCollector<>();
        StandardJavaFileManager manager = javac.getStandardFileManager(problems, Locale.ENGLISH, StandardCharsets.UTF_8);
        for (var place : List.of(StandardLocation.CLASS_PATH, StandardLocation.SOURCE_PATH, StandardLocation.ANNOTATION_PROCESSOR_PATH)) {
            manager.setLocation(place, List.of());
        }
        List<Text> files = new ArrayList<>();
        for (var entry : texts.entrySet()) {
            try {
                files.add(new Text(entry.getKey(), entry.getValue()));
            } catch (URISyntaxException e) {
                throw new Refused("the name of a file cannot be used: " + entry.getKey());
            }
        }
        List<String> options = List.of("-proc:none", "-implicit:none", "-Xlint:none", "-nowarn");
        task = (JavacTask) javac.getTask(null, manager, problems, options, null, files);
        trees = Trees.instance(task);
        SourcePositions positions = trees.getSourcePositions();
        for (CompilationUnitTree tree : task.parse()) {
            String file = Text.file(tree.getSourceFile());
            units.add(new Unit(file, tree, texts.get(file), tree.getLineMap(), positions));
        }
        refuse(problems);
        task.analyze();
        refuse(problems);
        for (Unit unit : units) {
            Escapes.check(unit, report);
        }
    }

    private static void refuse(DiagnosticCollector<JavaFileObject> problems) throws Refused {
        List<String> errors = new ArrayList<>();
        for (Diagnostic<? extends JavaFileObject> problem : problems.getDiagnostics()) {
            if (problem.getKind() == Diagnostic.Kind.ERROR) {
                String file = problem.getSource() == null ? "" : Text.file(problem.getSource()) + ":" + problem.getLineNumber() + ": ";
                errors.add(file + problem.getMessage(Locale.ENGLISH).strip().replaceAll("\\s*\\n\\s*", "; "));
            }
        }
        if (!errors.isEmpty()) {
            throw new Refused("the program does not compile: " + shown(errors));
        }
    }

    private static String shown(List<String> all) {
        String rest = all.size() > SHOWN ? "\n(" + (all.size() - SHOWN) + " more)" : "";
        return "\n" + String.join("\n", all.subList(0, Math.min(SHOWN, all.size()))) + rest;
    }
}
