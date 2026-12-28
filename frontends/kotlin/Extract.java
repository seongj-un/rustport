import java.io.BufferedWriter;
import java.io.FileDescriptor;
import java.io.FileOutputStream;
import java.io.IOException;
import java.io.OutputStream;
import java.io.OutputStreamWriter;
import java.io.PrintStream;
import java.io.Writer;
import java.nio.charset.StandardCharsets;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.List;
import java.util.Map;
import java.util.Set;
import java.util.TreeSet;
import org.jetbrains.kotlin.backend.common.extensions.IrPluginContext;
import org.jetbrains.kotlin.ir.declarations.IrFile;
import org.jetbrains.kotlin.ir.declarations.IrModuleFragment;
import org.jetbrains.kotlin.ir.declarations.IrSimpleFunction;
import org.jetbrains.kotlin.ir.declarations.IrValueParameter;
import org.jetbrains.kotlin.ir.util.AdditionalIrUtilsKt;
import org.jetbrains.kotlin.name.FqName;

/**
 * The Kotlin frontend: reads a source folder with the Kotlin compiler on the
 * class path and writes the intermediate representation to standard output.
 *
 * <p>{@code java -cp extract.jar:kotlin-compiler.jar Extract [--main shop.MainKt]
 * <folder>}. A folder it does not read ends in status 1 with {@code extract: ...}
 * on standard error; what it reads and cannot represent is in
 * {@code unsupported}. It runs nothing of the project.
 */
public final class Extract {
    /** The compiler and the scans go as deep as the expressions. */
    private static final long STACK = 64L << 20;
    /** The version that the expected values of the runtime come from. */
    private static final int JDK = 25;
    private static final int OLDEST = 17;
    private static final int SHOWN = 5;
    private static final FqName STATIC = new FqName("kotlin.jvm.JvmStatic");

    private String problem;

    private Extract() {}

    public static void main(String[] args) throws InterruptedException {
        // The compiler may print; only the result belongs on standard output.
        System.setOut(new PrintStream(OutputStream.nullOutputStream(), false, StandardCharsets.UTF_8));
        Extract extract = new Extract();
        Thread thread = new Thread(null, () -> extract.guarded(args), "extract", STACK);
        thread.start();
        thread.join();
        if (extract.problem != null) {
            System.err.println("extract: " + extract.problem);
        }
        // Threads of the compiler may still be there.
        System.err.flush();
        Runtime.getRuntime().halt(extract.problem == null ? 0 : 1);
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
        } catch (RuntimeException | LinkageError e) {
            StackTraceElement[] at = e.getStackTrace();
            problem = "internal error: " + e + (at.length == 0 ? "" : " at " + at[0]);
        }
    }

    private static void run(String[] args) throws Refused, IOException {
        boolean named = args.length == 3 && args[0].equals("--main");
        boolean checksTable = args.length == 2 && args[0].equals("--check-table");
        if (!named && !checksTable && args.length != 1) {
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
        Folder folder = new Folder(Path.of(args[args.length - 1]), report);
        folder.read();
        try (Writer out = new BufferedWriter(new OutputStreamWriter(new FileOutputStream(FileDescriptor.out), StandardCharsets.UTF_8), 1 << 16)) {
            Json json = new Json(out);
            if (folder.texts.isEmpty()) {
                if (report.isEmpty()) {
                    throw new Refused("no Kotlin file in the source folder");
                }
                write(json, report, null, null, null);
            } else {
                Compiler.run(folder, (module, context) -> {
                    if (checksTable) {
                        checkTable(context, report);
                    }
                    read(json, folder, report, module, context, named ? args[1] : null);
                });
            }
            out.write('\n');
        }
    }

    private static void checkTable(IrPluginContext context, Report report) throws Refused {
        List<String> missing = new TableCheck(new Project(List.of(), context, report), context).missing();
        if (!missing.isEmpty()) {
            throw new Refused(missing.size() + " members of KotlinTable are not in the library: " + String.join(", ", missing));
        }
    }

    private static void read(Json json, Folder folder, Report report, IrModuleFragment module, IrPluginContext context, String named)
            throws Refused {
        List<Unit> units = new ArrayList<>();
        Path root = folder.root.toAbsolutePath();
        Map<String, String> texts = folder.texts;
        for (IrFile each : module.getFiles()) {
            String file = root.relativize(Path.of(each.getFileEntry().getName())).toString();
            units.add(new Unit(file, Unit.asRead(texts.get(file)), each));
        }
        units.sort((a, b) -> a.file.compareTo(b.file));
        Project project = new Project(units, context, report);
        Project.MethodInfo main = main(project, named != null ? named : folder.manifestMain);
        Check check = new Check(project);
        check.run();
        write(json, report, main, check, analysed(json, project));
    }

    private static void write(Json json, Report report, Project.MethodInfo main, Check check, Items items) {
        json.open('{').field("schema_version", 2).field("lang", "kotlin").field("frontend", "kotlinc " + Compiler.VERSION);
        json.key("modules").open('[');
        if (items != null) {
            items.write();
        }
        json.close(']').key("unsupported").open('[');
        for (Report.Entry entry : report.entries()) {
            json.open('{').field("file", entry.file()).field("line", entry.line()).field("column", entry.column())
                    .field("construct", entry.construct()).field("excerpt", entry.excerpt()).close('}');
        }
        json.close(']').optional("notes", report.notes());
        if (main != null) {
            json.field("entry", main.owner.unit.file);
        }
        if (check != null && !check.uses.isEmpty()) {
            Set<String> members = new TreeSet<>();
            check.uses.keySet().forEach(u -> members.add(u.member()));
            json.optional("library_calls", members).key("library_uses").open('[');
            check.uses.forEach((used, places) -> places.forEach(p -> json.open('{').field("member", used.member()).field("file", p.file())
                    .field("line", p.line()).optional("regex", used.regex().orElse(null)).close('}')));
            json.close(']');
        }
        if (items != null) {
            json.key("main_class").open('{').field("name", main.owner.name).field("file", main.owner.unit.file).close('}');
        }
        json.close('}');
    }

    /**
     * What the scans find. Code outside the range may be more than they can
     * take: then null, so that the list of what is outside still comes out.
     */
    private static Items analysed(Json json, Project project) {
        try {
            return analyse(json, project);
        } catch (RuntimeException | StackOverflowError e) {
            if (project.report.isEmpty()) {
                throw e;
            }
            project.report.note("no modules: the source was not read further because of what is not supported");
            return null;
        }
    }

    private static Items analyse(Json json, Project project) {
        Construction construction = new Construction(project);
        Statics statics = new Statics(project);
        Flow flow = new Flow(project, construction);
        flow.run();
        flow.report();
        // Its class makes it, so that is when its code runs, and not when it is asked for.
        project.declared.stream().filter(t -> t.instance != null && isCompanion(t) && !statics.isPlain(t))
                .forEach(t -> project.report.unsupported(t.unit, t.tree.getStartOffset(), "companion object used as a value that runs code"));
        Calls calls = new Calls(project, flow, statics);
        calls.run();
        Set<Project.FieldInfo> readEarly = calls.readEarly();
        flow.readEarly(readEarly);
        calls.solve();
        Changes changes = new Changes(project, construction, readEarly);
        changes.run();
        Nesting nesting = new Nesting(project);
        nesting.run();
        return new Items(json, project, construction, flow, statics, calls, changes, nesting);
    }

    // The start of the program.

    /** The {@code fun main()} or {@code fun main(args: Array<String>)} the program starts from. */
    private static Project.MethodInfo main(Project project, String named) throws Refused {
        List<Project.MethodInfo> found = new ArrayList<>();
        List<String> others = new ArrayList<>();
        for (Project.TypeInfo type : project.declared) {
            List<Project.MethodInfo> all = type.methods.stream().filter(m -> m.name.equals("main") && !m.isConstructor()).toList();
            List<Project.MethodInfo> starts = all.stream().filter(Extract::isMain).toList();
            // Of two in one file the one with the arguments is started.
            starts.stream().max((a, b) -> Integer.compare(a.parameters().size(), b.parameters().size())).ifPresent(found::add);
            all.stream().filter(m -> !starts.contains(m)).forEach(m -> others.add(type.unit.file + ":" + type.unit.line(type.unit.start(m.tree))));
        }
        if (named != null) {
            List<Project.MethodInfo> all = List.copyOf(found);
            found.removeIf(m -> !m.owner.binaryName.equals(named) && !(isCompanion(m.owner) && m.owner.outer.binaryName.equals(named)));
            if (found.isEmpty()) {
                throw new Refused("no fun main() in the class " + named + (all.isEmpty() ? "" : "; there is one in " + names(all)));
            }
        }
        if (found.isEmpty()) {
            throw new Refused("no fun main() in the source folder" + (others.isEmpty() ? "" : "; a main function in another form is not started: "
                    + String.join(", ", others.subList(0, Math.min(others.size(), SHOWN)))));
        }
        if (found.size() > 1) {
            throw new Refused("more than one class has a main function, name one of them: " + names(found));
        }
        return found.get(0);
    }

    private static boolean isCompanion(Project.TypeInfo type) {
        return type.tree != null && type.tree.isCompanion();
    }

    private static String names(List<Project.MethodInfo> mains) {
        return String.join(", ", mains.stream().map(m -> m.owner.binaryName).sorted().toList());
    }

    private static boolean isMain(Project.MethodInfo method) {
        IrSimpleFunction function = (IrSimpleFunction) method.tree;
        List<IrValueParameter> params = method.parameters();
        boolean isStatic = method.owner.isFile() || AdditionalIrUtilsKt.hasAnnotation(function.getAnnotations(), STATIC);
        boolean takesAny = params.isEmpty() && method.owner.isFile()
                || params.size() == 1 && method.signature.equals("main(java.lang.String[])");
        return isStatic && takesAny && !Project.isPrivate(function.getVisibility()) && Types.isUnit(function.getReturnType());
    }
}
