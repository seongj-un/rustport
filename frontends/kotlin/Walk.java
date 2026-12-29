import kotlin.Unit;
import org.jetbrains.kotlin.ir.IrElement;
import org.jetbrains.kotlin.ir.visitors.IrVisitorVoid;
import org.jetbrains.kotlin.ir.visitors.IrVisitorsKt;

/** Goes over the compiler's tree, everything below what is not told apart. */
abstract class Walk extends IrVisitorVoid {
    @Override
    public void visitElement(IrElement element) {
        IrVisitorsKt.acceptChildrenVoid(element, this);
    }

    /** The class above has it, but Java does not see that. */
    @Override
    public final Object visitElement(IrElement element, Object data) {
        visitElement(element);
        return Unit.INSTANCE;
    }

    final void scan(IrElement element) {
        if (element != null) {
            IrVisitorsKt.acceptVoid(element, this);
        }
    }

    final void scan(Iterable<? extends IrElement> elements) {
        elements.forEach(this::scan);
    }

    final void children(IrElement element) {
        IrVisitorsKt.acceptChildrenVoid(element, this);
    }
}
