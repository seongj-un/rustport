import java.util.List;
import org.jetbrains.kotlin.ir.declarations.IrClass;
import org.jetbrains.kotlin.ir.declarations.IrConstructor;
import org.jetbrains.kotlin.ir.declarations.IrDeclaration;
import org.jetbrains.kotlin.ir.declarations.IrFunction;
import org.jetbrains.kotlin.ir.declarations.IrParameterKind;
import org.jetbrains.kotlin.ir.declarations.IrPackageFragment;
import org.jetbrains.kotlin.ir.declarations.IrValueDeclaration;
import org.jetbrains.kotlin.ir.declarations.IrValueParameter;
import org.jetbrains.kotlin.ir.declarations.IrVariable;
import org.jetbrains.kotlin.ir.expressions.IrCall;
import org.jetbrains.kotlin.ir.expressions.IrConst;
import org.jetbrains.kotlin.ir.expressions.IrExpression;
import org.jetbrains.kotlin.ir.expressions.IrFunctionAccessExpression;
import org.jetbrains.kotlin.ir.expressions.IrFunctionExpression;
import org.jetbrains.kotlin.ir.expressions.IrGetValue;
import org.jetbrains.kotlin.ir.expressions.IrRichFunctionReference;
import org.jetbrains.kotlin.ir.expressions.IrRichPropertyReference;
import org.jetbrains.kotlin.ir.expressions.IrStatementOrigin;
import org.jetbrains.kotlin.ir.expressions.IrStringConcatenation;
import org.jetbrains.kotlin.ir.expressions.IrTypeOperator;
import org.jetbrains.kotlin.ir.expressions.IrTypeOperatorCall;

/** What an expression of the compiler's tree is, where that takes more than its kind. */
final class Code {
    private Code() {}

    /** What a {@code for} asks of what it goes over. */
    static boolean isLoop(IrFunctionAccessExpression tree) {
        IrStatementOrigin origin = tree.getOrigin();
        return origin == IrStatementOrigin.Companion.getFOR_LOOP_ITERATOR() || origin == IrStatementOrigin.Companion.getFOR_LOOP_HAS_NEXT()
                || origin == IrStatementOrigin.Companion.getFOR_LOOP_NEXT();
    }

    /** The operation a call stands for, where Kotlin has no function for it: {@code EQEQ}, {@code less}; empty for any other. */
    static String intrinsic(IrExpression tree) {
        if (!(tree instanceof IrCall call) || !(call.getSymbol().getOwner().getParent() instanceof IrPackageFragment in)) {
            return "";
        }
        String name = call.getSymbol().getOwner().getName().asString();
        boolean isWhen = name.equals("throwNoWhenBranchMatchedException") && in.getPackageFqName().asString().equals("kotlin.internal");
        return isWhen || in.getPackageFqName().asString().equals("kotlin.internal.ir") ? name : "";
    }

    /** A call of a value that is a function: {@code f(x)}. */
    static boolean invokes(IrFunctionAccessExpression tree) {
        IrFunction called = tree.getSymbol().getOwner();
        return called.getName().asString().equals("invoke") && called.getParent() instanceof IrClass in
                && Types.kotlinName(in).matches("kotlin\\.(reflect\\.K)?Function\\d*");
    }

    /** The function of {@code by lazy { .. }}; null for another value. */
    static IrExpression lazy(IrExpression delegate) {
        return bare(delegate) instanceof IrCall call && call.getSymbol().getOwner().getName().asString().equals("lazy") && !call.getArguments().isEmpty()
                ? call.getArguments().get(call.getArguments().size() - 1) : null;
    }

    /** The class whose object a value is: {@code this}; null for any other value. */
    static IrClass selfOf(IrValueDeclaration value) {
        if (!(value instanceof IrValueParameter param) || param.getKind() != IrParameterKind.DispatchReceiver) {
            return null;
        }
        Object in = param.getParent();
        return in instanceof IrClass type ? type : in instanceof IrDeclaration member && member.getParent() instanceof IrClass type ? type : null;
    }

    static IrClass selfOf(IrExpression tree) {
        return bare(tree) instanceof IrGetValue read ? selfOf(read.getSymbol().getOwner()) : null;
    }

    /** Without the conversions the compiler adds. */
    static IrExpression bare(IrExpression tree) {
        IrExpression at = tree;
        while (at instanceof IrTypeOperatorCall cast && (cast.getOperator() == IrTypeOperator.IMPLICIT_CAST
                || cast.getOperator() == IrTypeOperator.IMPLICIT_NOTNULL || cast.getOperator() == IrTypeOperator.IMPLICIT_COERCION_TO_UNIT
                || cast.getOperator() == IrTypeOperator.SAM_CONVERSION)) {
            at = cast.getArgument();
        }
        return at;
    }

    /** A lambda or an anonymous function; null for anything else. */
    static IrFunctionExpression lambda(IrExpression tree) {
        return bare(tree) instanceof IrFunctionExpression function ? function : null;
    }

    /** The code of a function written as a value, a reference to one too; null for anything else. */
    static IrFunction function(IrExpression tree) {
        IrExpression at = bare(tree);
        return at instanceof IrFunctionExpression written ? written.getFunction()
                : at instanceof IrRichFunctionReference named ? named.getInvokeFunction()
                : at instanceof IrRichPropertyReference read ? read.getGetterFunction() : null;
    }

    /** The variable of {@code x == null}; null for any other condition. */
    static IrValueDeclaration comparedWithNull(IrExpression tree) {
        return tree instanceof IrCall call && intrinsic(call).equals("EQEQ") && isNull(call.getArguments().get(1))
                && bare(call.getArguments().get(0)) instanceof IrGetValue read ? read.getSymbol().getOwner() : null;
    }

    static boolean isNull(IrExpression tree) {
        return bare(tree) instanceof IrConst constant && constant.getValue() == null;
    }

    /** Whether the function given for a parameter runs while the call does: the call's code and its own become one. */
    static boolean runsInPlace(IrFunction called, int i) {
        return isInlined(called, i) && !called.getParameters().get(i).isCrossinline();
    }

    /** Whether the code of the function given for a parameter becomes part of the call's: then it is no function on the JVM. */
    static boolean isInlined(IrFunction called, int i) {
        List<IrValueParameter> params = called.getParameters();
        // Array(3) { .. } is none by its declaration.
        boolean fills = called instanceof IrConstructor && called.getParent() instanceof IrClass of && Types.isArray(of);
        return (called.isInline() || fills) && i < params.size() && Types.isFunction(params.get(i).getType()) && !params.get(i).isNoinline();
    }

    /**
     * The text of a format or of a regular expression; null for one made at
     * run time. A {@code val} with a text of its own is known here as one
     * with {@code const} is: whoever reads it too early finds null.
     */
    static String text(Project project, IrExpression tree) {
        Object known = constant(project, tree);
        Project.Access read = known == null && bare(tree) instanceof IrFunctionAccessExpression call ? project.access(call) : null;
        if (read != null && !read.sets() && read.field().property != null && !read.field().property.isVar() && read.field().initializer() != null) {
            known = constant(project, read.field().initializer());
        }
        return known instanceof String text ? text : null;
    }

    /** The value of an expression that has only one; null for any other. */
    static Object constant(Project project, IrExpression tree) {
        IrExpression at = bare(tree);
        if (at instanceof IrConst constant) {
            return constant.getValue();
        }
        if (at instanceof IrStringConcatenation parts) {
            StringBuilder text = new StringBuilder();
            for (IrExpression each : parts.getArguments()) {
                Object part = constant(project, each);
                if (part == null || part instanceof Float || part instanceof Double) {
                    return null;
                }
                text.append(part);
            }
            return text.toString();
        }
        if (at instanceof IrGetValue read && read.getSymbol().getOwner() instanceof IrVariable local && !local.isVar() && local.getInitializer() != null) {
            return constant(project, local.getInitializer());
        }
        if (!(at instanceof IrFunctionAccessExpression call)) {
            return null;
        }
        Project.Access access = project.access(call);
        if (access != null) {
            return access.sets() ? null : access.field().constant();
        }
        List<IrExpression> args = call.getArguments();
        String name = call.getSymbol().getOwner().getName().asString();
        boolean joins = name.equals("plus") && project.library.isOperator(call.getSymbol().getOwner()) && args.get(0) != null
                && constant(project, args.get(0)) instanceof String;
        if (joins) {
            Object right = constant(project, args.get(1));
            return right == null || right instanceof Float || right instanceof Double ? null : constant(project, args.get(0)).toString() + right;
        }
        Object value = name.equals("unaryMinus") && args.size() == 1 ? constant(project, args.get(0)) : null;
        return value instanceof Integer number ? (Object) (-number) : value instanceof Long number ? (Object) (-number) : null;
    }
}
