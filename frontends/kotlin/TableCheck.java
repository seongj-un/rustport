import java.util.ArrayList;
import java.util.HashMap;
import java.util.HashSet;
import java.util.List;
import java.util.Map;
import java.util.Set;
import org.jetbrains.kotlin.backend.common.extensions.IrPluginContext;
import org.jetbrains.kotlin.ir.declarations.IrClass;
import org.jetbrains.kotlin.ir.declarations.IrDeclaration;
import org.jetbrains.kotlin.ir.declarations.IrEnumEntry;
import org.jetbrains.kotlin.ir.declarations.IrFunction;
import org.jetbrains.kotlin.ir.declarations.IrProperty;
import org.jetbrains.kotlin.ir.symbols.IrPropertySymbol;
import org.jetbrains.kotlin.ir.symbols.IrSimpleFunctionSymbol;
import org.jetbrains.kotlin.name.CallableId;
import org.jetbrains.kotlin.name.FqName;
import org.jetbrains.kotlin.name.Name;

/**
 * Whether the library of the compiler has every member that
 * {@link KotlinTable} names: one with a mistake in its name would only stop
 * the programs that use the real one. The tests ask it, no conversion does.
 */
final class TableCheck {
    private final Project project;
    private final IrPluginContext context;
    private final Map<String, Set<String>> known = new HashMap<>();

    TableCheck(Project project, IrPluginContext context) {
        this.project = project;
        this.context = context;
    }

    /** The members of the table that are not there. */
    List<String> missing() {
        List<String> all = new ArrayList<>();
        for (Library.Member each : project.library.all()) {
            boolean isKotlin = each.owner().equals("kotlin") || each.owner().startsWith("kotlin.");
            if (isKotlin && !known.computeIfAbsent(each.owner() + " " + each.name(), n -> members(each)).contains(each.text())) {
                all.add(each.path());
            }
        }
        return all;
    }

    private Set<String> members(Library.Member member) {
        Set<String> all = new HashSet<>();
        IrClass type = project.find(member.owner());
        if (type == null) {
            FqName in = new FqName(member.owner());
            List<String> names = new ArrayList<>(List.of(member.name()));
            if (member.name().matches("(get|set).+")) {
                String property = member.name().substring(3);
                names.addAll(List.of(property, Character.toLowerCase(property.charAt(0)) + property.substring(1)));
            }
            for (String name : names) {
                CallableId id = new CallableId(in, Name.identifier(name));
                for (IrSimpleFunctionSymbol each : context.finderForBuiltins().findFunctions(id)) {
                    all.add(project.library.signature(each.getOwner()));
                }
                for (IrPropertySymbol each : context.finderForBuiltins().findProperties(id)) {
                    accessors(each.getOwner(), all);
                }
            }
            return all;
        }
        for (IrDeclaration each : type.getDeclarations()) {
            if (each instanceof IrFunction function) {
                all.add(project.library.signature(function));
            } else if (each instanceof IrProperty property) {
                all.add(property.getName().asString());
                accessors(property, all);
            } else if (each instanceof IrEnumEntry entry) {
                all.add(entry.getName().asString());
            }
        }
        return all;
    }

    private void accessors(IrProperty property, Set<String> all) {
        Project.accessors(property).forEach(a -> all.add(project.library.signature(a)));
    }
}
