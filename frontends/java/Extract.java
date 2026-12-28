import java.io.BufferedWriter;
import java.io.FileDescriptor;
import java.io.FileOutputStream;
import java.io.IOException;
import java.io.OutputStreamWriter;
import java.io.Writer;
import java.nio.charset.StandardCharsets;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.List;
import java.util.Set;
import javax.lang.model.element.ElementKind;
import javax.lang.model.element.Modifier;
import javax.lang.model.element.VariableElement;
import javax.lang.model.type.TypeKind;
import javax.lang.model.type.TypeMirror;

/**
 * The Java frontend: reads a source folder with the compiler of this JDK and
 * writes the intermediate representation to standard output.
 *
 * <p>{@code java -cp extract.jar Extract [--main shop.Main] <folder>}. A
 * folder it does not read ends in status 1 with {@code extract: ...} on
 * standard error; what it reads and cannot represent is in
 * {@code unsupported}. It runs nothing of the project.
 */
public final class Extract {
    /** The compiler and the scans go as deep as the expressions. */
    private static final long STACK = 64L << 20;
    /** The version that the expected values of the runtime come from. */
    private static final int JDK = 25;
    private static final int OLDEST = 17;

    private String problem;

    private Extract() {}

    public static void main(String[] args) throws InterruptedException {
        Extract extract = new Extract();
        Thread thread = new Thread(null, () -> extract.guarded(args), "extract", STACK);
        thread.start();
        thread.join();
        if (extract.problem != null) {
            System.err.println("extract: " + extract.problem);
            System.exit(1);
        }
    }

    private void guarded(String[] args) {
        try {
            run(args);
        } catch (Refused | IOException e) {
            problem = e.getMessage();
        } catch (StackOverflowError e) {
            problem = "the source is nested too deep to read";
        } catch (OutOfMemoryError e) {
            problem = "out of memory: the source folder is too large";
        } catch (RuntimeException e) {
            StackTraceElement[] at = e.getStackTrace();
            problem = "internal error: " + e + (at.length == 0 ? "" : " at " + at[0]);
        }
    }

    private void run(String[] args) throws Refused, IOException {
        boolean named = args.length == 3 && args[0].equals("--main");
        if (!named && args.length != 1) {
            throw new Refused("usage: Extract [--main <class>] <source folder>");
        }
        int version = Runtime.version().feature();
        if (version < OLDEST) {
            throw new Refused("JDK " + OLDEST + " or later is needed, this is " + version);
        }
        Report report = new Report();
        if (version != JDK) {
            report.note("read with JDK " + version + "; the runtime follows JDK " + JDK + ", and older ones print some numbers differently");
        }
        Source source = new Source(Path.of(args[args.length - 1]), report);
        source.read();
        try (Writer out = new BufferedWriter(new OutputStreamWriter(new FileOutputStream(FileDescriptor.out), StandardCharsets.UTF_8), 1 << 16)) {
            write(new Json(out), source, named ? args[1] : null);
            out.write('\n');
        }
    }

    private void write(Json json, Source source, String named) throws Refused {
        Check check = null;
        Project.MethodInfo main = null;
        Items items = null;
        if (!source.units.isEmpty()) {
            Project project = new Project(source);
            main = main(project, named != null ? named : source.manifestMain);
            check = new Check(project);
            check.run();
            items = analysed(json, project);
        }
        json.open('{').field("schema_version", 2).field("lang", "java").field("frontend", "javac " + System.getProperty("java.version"));
        json.key("modules").open('[');
        if (items != null) {
            items.write();
        }
        json.close(']').key("unsupported").open('[');
        for (Report.Entry entry : source.report.entries()) {
            json.open('{').field("file", entry.file()).field("line", entry.line()).field("column", entry.column())
                    .field("construct", entry.construct()).field("excerpt", entry.excerpt()).close('}');
        }
        json.close(']').optional("notes", source.report.notes());
        if (main != null) {
            json.field("entry", main.owner.unit.file());
        }
        if (check != null) {
            uses(json, check);
        }
        if (items != null) {
            json.key("main_class").open('{').field("name", main.owner.name).field("file", main.owner.unit.file()).close('}');
        }
        json.close('}');
    }

    private static void uses(Json json, Check check) {
        json.optional("library_calls", check.uses.keySet().stream().map(Check.Used::member).distinct().toList());
        if (!check.uses.isEmpty()) {
            json.key("library_uses").open('[');
            check.uses.forEach((used, places) -> {
                for (Check.Use use : places) {
                    json.open('{').field("member", used.member()).field("file", use.file()).field("line", use.line());
                    used.regex().ifPresent(r -> json.field("regex", r));
                    json.close('}');
                }
            });
            json.close(']');
        }
    }

    /**
     * What the scans find. Code outside the range may be more than they can
     * take: then null, so that the list of what is outside still comes out.
     */
    private static Items analysed(Json json, Project project) {
        try {
            return analyse(json, project);
        } catch (RuntimeException | StackOverflowError e) {
            if (project.source.report.isEmpty()) {
                throw e;
            }
            project.source.report.note("no modules: the source was not read further because of what is not supported");
            return null;
        }
    }

    private static Items analyse(Json json, Project project) {
        Shapes shapes = new Shapes(project, new Graph());
        Construction construction = new Construction(project);
        Statics statics = new Statics(project, construction);
        Callbacks callbacks = new Callbacks(project);
        Flow flow = new Flow(project, shapes, construction, statics, callbacks);
        flow.run();
        flow.report();
        Calls calls = new Calls(project, shapes, flow, statics, callbacks);
        calls.run();
        Set<VariableElement> readEarly = calls.readEarly();
        flow.readEarly(readEarly);
        calls.solve();
        Changes changes = new Changes(project, construction, readEarly);
        changes.run();
        Nesting nesting = new Nesting(project);
        nesting.run();
        return new Items(json, project, shapes, construction, flow, statics, calls, changes, nesting);
    }

    /** The {@code public static void main(String[])} the program starts from. */
    private static Project.MethodInfo main(Project project, String named) throws Refused {
        List<Project.MethodInfo> found = new ArrayList<>();
        List<String> others = new ArrayList<>();
        for (Project.TypeInfo type : project.declared) {
            for (Project.MethodInfo method : type.methods) {
                if (method.element.getSimpleName().contentEquals("main") && method.element.getKind() == ElementKind.METHOD) {
                    if (isMain(method)) {
                        found.add(method);
                    } else {
                        others.add(type.unit.file() + ":" + type.unit.line(method.tree));
                    }
                }
            }
        }
        if (named != null) {
            List<Project.MethodInfo> all = List.copyOf(found);
            found.removeIf(m -> !m.owner.binaryName.equals(named) && !m.owner.element.getQualifiedName().contentEquals(named));
            if (found.isEmpty()) {
                throw new Refused("no public static void main(String[]) in the class " + named + (all.isEmpty() ? "" : "; there is one in " + names(all)));
            }
        }
        if (found.isEmpty()) {
            throw new Refused("no public static void main(String[]) in the source folder"
                    + (others.isEmpty() ? "" : "; a main method in another form is not started: "
                            + String.join(", ", others.subList(0, Math.min(others.size(), 5)))));
        }
        if (found.size() > 1) {
            throw new Refused("more than one class has a main method, name one of them: " + names(found));
        }
        return found.get(0);
    }

    private static String names(List<Project.MethodInfo> mains) {
        return String.join(", ", mains.stream().map(m -> m.owner.binaryName).sorted().toList());
    }

    private static boolean isMain(Project.MethodInfo method) {
        Set<Modifier> modifiers = method.element.getModifiers();
        List<? extends TypeMirror> params = method.element.getParameters().stream().map(p -> p.asType()).toList();
        return modifiers.contains(Modifier.PUBLIC) && modifiers.contains(Modifier.STATIC) && method.element.getReturnType().getKind() == TypeKind.VOID
                && params.size() == 1 && params.get(0).toString().equals("java.lang.String[]");
    }
}
