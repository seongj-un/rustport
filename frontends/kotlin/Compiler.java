import java.io.IOException;
import java.io.UncheckedIOException;
import java.net.URISyntaxException;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.List;
import org.jetbrains.kotlin.backend.common.extensions.IrGenerationExtension;
import org.jetbrains.kotlin.backend.common.extensions.IrPluginContext;
import org.jetbrains.kotlin.cli.common.arguments.K2JVMCompilerArguments;
import org.jetbrains.kotlin.cli.common.messages.CompilerMessageSeverity;
import org.jetbrains.kotlin.cli.common.messages.CompilerMessageSourceLocation;
import org.jetbrains.kotlin.cli.common.messages.MessageCollector;
import org.jetbrains.kotlin.cli.jvm.K2JVMCompiler;
import org.jetbrains.kotlin.config.KotlinCompilerVersion;
import org.jetbrains.kotlin.config.Services;
import org.jetbrains.kotlin.ir.declarations.IrModuleFragment;
import org.jetbrains.kotlin.progress.CompilationCanceledException;

/**
 * Runs the Kotlin compiler in this JVM up to its own representation of the
 * program. That is where a plugin gets it, so this is one ({@link Registrar});
 * it stops the compiler there, before anything is written.
 */
final class Compiler {
    /** The only version whose representation the frontend knows. */
    static final String VERSION = "2.5.0";

    /** What reads the program. */
    interface Reader {
        void read(IrModuleFragment module, IrPluginContext context) throws Refused, IOException;
    }

    /** The compiler makes the plugin itself, so what it works for is here. */
    private static Reader reader;
    private static boolean done;
    /** A {@link Refused}, or what went wrong in the reader: the compiler would catch it and report it as its own. */
    private static Throwable failure;

    private Compiler() {}

    static IrGenerationExtension reader() {
        return new IrGenerationExtension() {
            @Override
            public void generate(IrModuleFragment module, IrPluginContext context) {
                try {
                    reader.read(module, context);
                    done = true;
                } catch (Refused | IOException | RuntimeException | Error e) {
                    failure = e;
                }
                throw new CompilationCanceledException();
            }
        };
    }

    /** The compiler's errors, with files below the folder. */
    private static final class Errors implements MessageCollector {
        private final Path root;
        private final List<String> all = new ArrayList<>();

        Errors(Path root) {
            this.root = root;
        }

        @Override
        public void clear() {}

        @Override
        public boolean hasErrors() {
            return !all.isEmpty();
        }

        @Override
        public void report(CompilerMessageSeverity severity, String message, CompilerMessageSourceLocation location) {
            if (severity.isError()) {
                String place = location == null ? "" : file(location.getPath()) + ":" + location.getLine() + ": ";
                all.add(place + message.strip().replaceAll("\\s*\\n\\s*", "; "));
            }
        }

        private String file(String path) {
            Path file = Path.of(path);
            return file.startsWith(root) ? root.relativize(file).toString() : path;
        }
    }

    static void run(Folder folder, Reader with) throws Refused, IOException {
        if (!KotlinCompilerVersion.VERSION.equals(VERSION)) {
            throw new Refused("Kotlin " + VERSION + " is needed, this is " + KotlinCompilerVersion.VERSION);
        }
        // Before any class of the compiler that prints: it would unpack a native library for colours.
        System.setProperty("kotlin.colors.enabled", "false");
        Path root = folder.root.toAbsolutePath();
        K2JVMCompilerArguments arguments = new K2JVMCompilerArguments();
        arguments.setFreeArgs(folder.texts.keySet().stream().map(file -> root.resolve(file).toString()).toList());
        arguments.setNoStdlib(true);
        arguments.setNoReflect(true);
        arguments.setClasspath(library().toString());
        arguments.setModuleName("main");
        arguments.setSuppressWarnings(true);
        arguments.setDisableDefaultScriptingPlugin(true);
        Path work = Files.createTempDirectory("plugin");
        arguments.setDestination(work.resolve("classes").toString());
        arguments.setPluginClasspaths(new String[] {plugin(work).toString()});
        Errors errors = new Errors(root);
        reader = with;
        new K2JVMCompiler().exec(errors, Services.EMPTY, arguments);
        if (failure instanceof Refused refused) {
            throw refused;
        }
        if (failure instanceof IOException broken) {
            throw broken;
        }
        if (failure instanceof UncheckedIOException broken) {
            throw broken.getCause();
        }
        if (failure instanceof RuntimeException wrong) {
            throw wrong;
        }
        if (failure instanceof Error wrong) {
            throw wrong;
        }
        if (!done) {
            // Its exit code says less: it is the one of a crash when the reader stops it.
            throw new Refused("the program does not compile: " + Folder.shown(errors.all));
        }
    }

    /** The standard library, beside the compiler. */
    private static Path library() throws Refused {
        try {
            Path compiler = Path.of(K2JVMCompiler.class.getProtectionDomain().getCodeSource().getLocation().toURI());
            return compiler.resolveSibling("kotlin-stdlib.jar");
        } catch (URISyntaxException e) {
            throw new Refused("the Kotlin compiler has no place of its own: " + e.getMessage());
        }
    }

    /**
     * A plugin folder with nothing but the name of the class to load, which
     * the compiler then finds among the classes that are there already.
     */
    private static Path plugin(Path work) throws IOException {
        Path folder = work.resolve("plugin");
        Path services = Files.createDirectories(folder.resolve("META-INF/services"));
        Files.writeString(services.resolve("org.jetbrains.kotlin.compiler.plugin.CompilerPluginRegistrar"), Registrar.class.getName() + "\n");
        return folder;
    }
}
