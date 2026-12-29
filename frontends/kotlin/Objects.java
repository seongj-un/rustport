import java.util.ArrayList;
import java.util.Collection;
import java.util.HashSet;
import java.util.List;
import java.util.Set;
import org.jetbrains.kotlin.descriptors.ClassKind;
import org.jetbrains.kotlin.ir.declarations.IrClass;
import org.jetbrains.kotlin.ir.declarations.IrDeclaration;
import org.jetbrains.kotlin.ir.declarations.IrDeclarationWithName;
import org.jetbrains.kotlin.ir.declarations.IrFile;
import org.jetbrains.kotlin.ir.declarations.IrFunction;
import org.jetbrains.kotlin.ir.declarations.IrProperty;
import org.jetbrains.kotlin.ir.declarations.IrSimpleFunction;
import org.jetbrains.kotlin.ir.declarations.IrValueDeclaration;
import org.jetbrains.kotlin.ir.declarations.IrValueParameter;
import org.jetbrains.kotlin.ir.expressions.IrExpression;
import org.jetbrains.kotlin.ir.expressions.IrFunctionAccessExpression;
import org.jetbrains.kotlin.ir.expressions.IrGetField;
import org.jetbrains.kotlin.ir.expressions.IrGetObjectValue;
import org.jetbrains.kotlin.ir.expressions.IrGetValue;
import org.jetbrains.kotlin.ir.expressions.IrSetField;

/**
 * Which objects of the program ({@code object A}, {@code companion object})
 * are used as values. One that is not is only a name for what is in it: its
 * members are as good as static ones, and those of a companion object as
 * static members of the class around it.
 */
final class Objects extends Walk {
    private final Set<IrClass> all = new HashSet<>();
    private final Set<IrClass> values = new HashSet<>();

    static Set<IrClass> onlyNames(Collection<IrFile> files) {
        Objects objects = new Objects();
        objects.scan(files);
        objects.all.removeAll(objects.values);
        return objects.all;
    }

    /** {@code object A} or a companion object, not {@code object : B { .. }}. */
    static boolean isNamed(IrClass type) {
        return type.getKind() == ClassKind.OBJECT && !type.getName().isSpecial();
    }

    @Override
    public void visitClass(IrClass type) {
        if (isNamed(type)) {
            all.add(type);
            boolean above = Types.supertypes(type).stream().anyMatch(t -> !Types.kotlinName(t).equals("kotlin.Any"));
            if (above || type.isData() || overrides(type) || type.isCompanion() && clashes(type)) {
                values.add(type);
            }
        }
        children(type);
    }

    private static boolean overrides(IrClass type) {
        return functions(type).stream().anyMatch(f -> !f.isFakeOverride() && !f.getOverriddenSymbols().isEmpty());
    }

    private static List<IrSimpleFunction> functions(IrClass type) {
        List<IrSimpleFunction> all = new ArrayList<>();
        for (IrDeclaration each : type.getDeclarations()) {
            if (each instanceof IrSimpleFunction function) {
                all.add(function);
            } else if (each instanceof IrProperty property) {
                all.addAll(Project.accessors(property));
            }
        }
        return all;
    }

    /** Whether the class around a companion object has a member of a name of its own: together they would be two of one name. */
    private static boolean clashes(IrClass companion) {
        Set<String> own = new HashSet<>();
        for (IrDeclaration each : companion.getDeclarations()) {
            String name = member(each);
            if (name != null) {
                own.add(name);
            }
        }
        return companion.getParent() instanceof IrClass around && around.getDeclarations().stream().anyMatch(d -> own.contains(member(d)));
    }

    private static String member(IrDeclaration declaration) {
        boolean inherited = declaration instanceof IrSimpleFunction function && function.isFakeOverride();
        boolean isMember = declaration instanceof IrProperty || declaration instanceof IrSimpleFunction && !inherited
                || declaration instanceof IrClass type && !type.isCompanion();
        return isMember ? ((IrDeclarationWithName) declaration).getName().asString() : null;
    }

    // Uses: everywhere but before the dot of a member of its own.

    @Override
    public void visitGetObjectValue(IrGetObjectValue tree) {
        values.add(tree.getSymbol().getOwner());
    }

    @Override
    public void visitGetValue(IrGetValue tree) {
        IrValueDeclaration value = tree.getSymbol().getOwner();
        IrClass type = value instanceof IrValueParameter && value.getName().asString().equals("<this>") ? Types.classOf(value.getType()) : null;
        if (type != null && isNamed(type)) {
            values.add(type);
        }
    }

    @Override
    public void visitFunctionAccess(IrFunctionAccessExpression tree) {
        IrFunction called = tree.getSymbol().getOwner();
        boolean inherited = called instanceof IrSimpleFunction function && function.isFakeOverride();
        List<IrValueParameter> params = called.getParameters();
        for (int i = 0; i < tree.getArguments().size(); i++) {
            IrExpression given = tree.getArguments().get(i);
            boolean isReceiver = i < params.size() && params.get(i) == called.getDispatchReceiverParameter() && !inherited;
            if (!isReceiver || !isSelf(given)) {
                scan(given);
            }
        }
    }

    @Override
    public void visitGetField(IrGetField tree) {
        if (!isSelf(tree.getReceiver())) {
            scan(tree.getReceiver());
        }
    }

    @Override
    public void visitSetField(IrSetField tree) {
        if (!isSelf(tree.getReceiver())) {
            scan(tree.getReceiver());
        }
        scan(tree.getValue());
    }

    private static boolean isSelf(IrExpression tree) {
        return tree instanceof IrGetObjectValue || tree instanceof IrGetValue;
    }
}
