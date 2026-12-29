import org.jetbrains.kotlin.backend.common.extensions.IrGenerationExtension;
import org.jetbrains.kotlin.compiler.plugin.CompilerPluginRegistrar;
import org.jetbrains.kotlin.config.CompilerConfiguration;

/** What the Kotlin compiler loads as its plugin: hands the program's representation to {@link Compiler}. */
public final class Registrar extends CompilerPluginRegistrar {
    @Override
    public String getPluginId() {
        return "rustport.extract";
    }

    @Override
    public boolean getSupportsK2() {
        return true;
    }

    @Override
    public void registerExtensions(ExtensionStorage storage, CompilerConfiguration configuration) {
        storage.registerExtension(IrGenerationExtension.Companion, Compiler.reader());
    }
}
