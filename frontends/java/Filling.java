import com.sun.source.tree.AssertTree;
import com.sun.source.tree.AssignmentTree;
import com.sun.source.tree.BinaryTree;
import com.sun.source.tree.BreakTree;
import com.sun.source.tree.CaseTree;
import com.sun.source.tree.CatchTree;
import com.sun.source.tree.ClassTree;
import com.sun.source.tree.CompoundAssignmentTree;
import com.sun.source.tree.ConditionalExpressionTree;
import com.sun.source.tree.ContinueTree;
import com.sun.source.tree.DoWhileLoopTree;
import com.sun.source.tree.EnhancedForLoopTree;
import com.sun.source.tree.ExpressionTree;
import com.sun.source.tree.ForLoopTree;
import com.sun.source.tree.IdentifierTree;
import com.sun.source.tree.IfTree;
import com.sun.source.tree.LabeledStatementTree;
import com.sun.source.tree.LambdaExpressionTree;
import com.sun.source.tree.MemberReferenceTree;
import com.sun.source.tree.MemberSelectTree;
import com.sun.source.tree.MethodInvocationTree;
import com.sun.source.tree.NewClassTree;
import com.sun.source.tree.ParenthesizedTree;
import com.sun.source.tree.ReturnTree;
import com.sun.source.tree.SwitchExpressionTree;
import com.sun.source.tree.SwitchTree;
import com.sun.source.tree.ThrowTree;
import com.sun.source.tree.Tree;
import com.sun.source.tree.TryTree;
import com.sun.source.tree.UnaryTree;
import com.sun.source.tree.VariableTree;
import com.sun.source.tree.WhileLoopTree;
import com.sun.source.tree.YieldTree;
import com.sun.source.util.TreeScanner;
import java.util.ArrayDeque;
import java.util.ArrayList;
import java.util.BitSet;
import java.util.Deque;
import java.util.HashMap;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import javax.lang.model.element.Element;
import javax.lang.model.element.ExecutableElement;
import javax.lang.model.element.Modifier;
import javax.lang.model.element.VariableElement;

/**
 * Walks through the code of a constructor in the order it runs and keeps the
 * fields that are set on every way to the place, as the compiler does for
 * final fields: a return, a throw, a break and a continue leave with what is
 * set there. A field counts as set first when it is set wherever the object
 * can be seen: where the constructor ends, where it gives the object to
 * other code, and where it reads the field itself.
 */
final class Filling extends TreeScanner<Void, Void> {
    /** What a jump leads to: a loop, a switch or a labeled statement; or a try statement whose finally block runs on the way. */
    private static final class Frame {
        final String label;
        final Kind kind;
        /** What is set where a break ({@code left}) and a continue ({@code again}) come from; null when none does. */
        BitSet left;
        BitSet again;
        /** The jumps that wait for the finally block, by where they lead. */
        final Map<Exit, BitSet> waiting = new LinkedHashMap<>();

        Frame(Kind kind, String label) {
            this.kind = kind;
            this.label = label;
        }
    }

    private enum Kind { LOOP, SWITCH, VALUE, LABEL, TRY }

    /** Where a jump leads; {@code to} is null for the end of the constructor. */
    private record Exit(Frame to, boolean again) {}

    private final Project project;
    private final Project.TypeInfo type;
    private final Map<VariableElement, Integer> places = new HashMap<>();
    /** The initialisers and blocks that run after {@code super(..)}; null while they are walked through. */
    private final Filling before;
    /** Whether the constructor it calls first gives the object out. */
    private final boolean givenAbove;

    /** The fields set on every way to here; all of them where no way leads. */
    private BitSet set = new BitSet();
    /** The same where the condition walked through last is true, and where it is false. */
    private BitSet whenTrue;
    private BitSet whenFalse;
    /** The fields that were set wherever the object could be seen. */
    private final BitSet first;
    /** The fields set where other code may have seen the object. */
    private final BitSet late = new BitSet();
    /** Every field that is set, in the order of the text. */
    private final List<Integer> all = new ArrayList<>();
    private boolean given;
    private final Deque<Frame> frames = new ArrayDeque<>();
    /** The label of the statement that comes next. */
    private String label;

    Filling(Project project, Project.TypeInfo type, List<VariableElement> fields, Filling before, boolean givenAbove) {
        this.project = project;
        this.type = type;
        this.before = before;
        this.givenAbove = givenAbove;
        fields.forEach(f -> places.put(f, places.size()));
        this.first = everything();
    }

    boolean isGiven() {
        return given;
    }

    BitSet first() {
        return first;
    }

    BitSet late() {
        return late;
    }

    /** What is set on both ways; null is no way. */
    static BitSet both(BitSet a, BitSet b) {
        if (a == null || b == null) {
            return a == null ? b : a;
        }
        BitSet both = (BitSet) a.clone();
        both.and(b);
        return both;
    }

    private static BitSet copy(BitSet set) {
        return (BitSet) set.clone();
    }

    private BitSet everything() {
        BitSet all = new BitSet();
        all.set(0, places.size());
        return all;
    }

    // What happens to the object.

    /** The class above is done: the initialisers and blocks run. */
    void start() {
        if (givenAbove) {
            gives();
        }
        first.and(before.first);
        set.or(before.set);
        if (given) {
            before.all.forEach(late::set);
        } else {
            late.or(before.late);
        }
        all.addAll(before.all);
        given |= before.given;
    }

    /** The constructor ends here. */
    void end() {
        jump(null, false);
    }

    void sets(VariableElement field) {
        int place = places.get(field);
        set.set(place);
        all.add(place);
        if (given) {
            late.set(place);
        }
    }

    private void reads(VariableElement field) {
        int place = places.get(field);
        if (!set.get(place)) {
            first.clear(place);
        }
    }

    /** Other code gets the object. */
    private void gives() {
        first.and(set);
        given = true;
    }

    /** The field of this object that {@code f} or {@code this.f} names; null for anything else. */
    private VariableElement own(ExpressionTree tree) {
        boolean named = tree instanceof IdentifierTree
                || tree instanceof MemberSelectTree select && Construction.isSelf(select.getExpression());
        return named && project.element(type.unit, tree) instanceof VariableElement field && places.containsKey(field) ? field : null;
    }

    private static ExpressionTree bare(ExpressionTree tree) {
        ExpressionTree at = tree;
        while (at instanceof ParenthesizedTree inner) {
            at = inner.getExpression();
        }
        return at;
    }

    @Override
    public Void visitVariable(VariableTree tree, Void unused) {
        scan(tree.getInitializer(), null);
        if (tree.getInitializer() != null && project.element(type.unit, tree) instanceof VariableElement field && places.containsKey(field)) {
            sets(field);
        }
        return null;
    }

    @Override
    public Void visitAssignment(AssignmentTree tree, Void unused) {
        ExpressionTree target = bare(tree.getVariable());
        VariableElement field = own(target);
        if (field == null) {
            target(target);
        }
        scan(tree.getExpression(), null);
        if (field != null) {
            sets(field);
        }
        return null;
    }

    /** What runs before a value goes to something else than a field of the object. */
    private void target(ExpressionTree target) {
        if (target instanceof MemberSelectTree select) {
            if (!Construction.isSelf(select.getExpression())) {
                scan(select.getExpression(), null);
            }
        } else if (!(target instanceof IdentifierTree)) {
            scan(target, null);
        }
    }

    @Override
    public Void visitCompoundAssignment(CompoundAssignmentTree tree, Void unused) {
        changes(tree.getVariable(), tree.getExpression());
        return null;
    }

    /** {@code f += value} and {@code f++}. */
    private void changes(ExpressionTree variable, ExpressionTree value) {
        ExpressionTree target = bare(variable);
        VariableElement field = own(target);
        if (field == null) {
            target(target);
        } else {
            reads(field);
        }
        scan(value, null);
        if (field != null) {
            sets(field);
        }
    }

    @Override
    public Void visitIdentifier(IdentifierTree tree, Void unused) {
        if (Construction.isSelf(tree)) {
            gives();
        } else {
            VariableElement field = own(tree);
            if (field != null) {
                reads(field);
            }
        }
        return null;
    }

    @Override
    public Void visitMemberSelect(MemberSelectTree tree, Void unused) {
        if (Construction.isSelf(tree.getExpression()) && project.element(type.unit, tree) instanceof VariableElement) {
            // A field of a class above was set before.
            VariableElement field = own(tree);
            if (field != null) {
                reads(field);
            }
        } else if (isNamedSelf(tree)) {
            gives();
        } else {
            scan(tree.getExpression(), null);
        }
        return null;
    }

    /** {@code Main.this} in Main itself, not in a class inside it, and {@code Named.super}. */
    private boolean isNamedSelf(MemberSelectTree tree) {
        return tree.getIdentifier().contentEquals("super")
                || tree.getIdentifier().contentEquals("this") && project.element(type.unit, tree.getExpression()) == type.element;
    }

    @Override
    public Void visitMethodInvocation(MethodInvocationTree tree, Void unused) {
        ExpressionTree select = tree.getMethodSelect();
        String constructor = Construction.constructor(tree);
        if (constructor != null) {
            if (select instanceof MemberSelectTree outer) {
                scan(outer.getExpression(), null);
            }
            scan(tree.getArguments(), null);
            if (constructor.equals("super")) {
                start();
            } else {
                // The other constructor set what it sets.
                given |= givenAbove;
                set = everything();
            }
            return null;
        }
        ExecutableElement called = (ExecutableElement) project.element(type.unit, tree);
        boolean isStatic = called.getModifiers().contains(Modifier.STATIC);
        boolean onSelf = select instanceof IdentifierTree && project.isSubtype(type.element, Project.owner(called))
                || select instanceof MemberSelectTree member && Construction.isSelf(member.getExpression());
        if (!onSelf && select instanceof MemberSelectTree member) {
            scan(member.getExpression(), null);
        }
        scan(tree.getArguments(), null);
        if (onSelf && !isStatic) {
            gives();
        }
        if (called.getSimpleName().contentEquals("exit") && Project.owner(called).getQualifiedName().contentEquals("java.lang.System")) {
            set = everything();
        }
        return null;
    }

    @Override
    public Void visitNewClass(NewClassTree tree, Void unused) {
        scan(tree.getEnclosingExpression(), null);
        scan(tree.getArguments(), null);
        if (isInside(project.element(type.unit, tree))) {
            gives();
        }
        return null;
    }

    @Override
    public Void visitMemberReference(MemberReferenceTree tree, Void unused) {
        scan(tree.getQualifierExpression(), null);
        if (tree.getMode() == MemberReferenceTree.ReferenceMode.NEW && isInside(project.element(type.unit, tree))) {
            gives();
        }
        return null;
    }

    /** Whether what the constructor makes gets this object: its class is inside this one, or inside a class above it. */
    private boolean isInside(Element constructor) {
        Project.TypeInfo made = constructor == null ? null : project.type(Project.owner(constructor));
        if (made != null && !made.element.getModifiers().contains(Modifier.STATIC) && !made.isRecord() && !made.isInterface()) {
            for (Project.TypeInfo around = made.outer; around != null; around = around.outer) {
                if (project.isSubtype(type.element, around.element)) {
                    return true;
                }
            }
        }
        return false;
    }

    /** Its code runs when it is called; that it names the object is what counts. */
    @Override
    public Void visitLambdaExpression(LambdaExpressionTree tree, Void unused) {
        boolean names = Boolean.TRUE.equals(new TreeScanner<Boolean, Void>() {
            @Override
            public Boolean reduce(Boolean a, Boolean b) {
                return Boolean.TRUE.equals(a) || Boolean.TRUE.equals(b);
            }

            @Override
            public Boolean visitIdentifier(IdentifierTree name, Void unused) {
                Element element = project.element(type.unit, name);
                return Construction.isSelf(name) || element != null && !element.getModifiers().contains(Modifier.STATIC)
                        && (element.getKind().isField() || element instanceof ExecutableElement);
            }

            @Override
            public Boolean visitMemberSelect(MemberSelectTree select, Void unused) {
                return isNamedSelf(select) || reduce(super.visitMemberSelect(select, null), false);
            }

            @Override
            public Boolean visitNewClass(NewClassTree made, Void unused) {
                return isInside(project.element(type.unit, made)) || reduce(super.visitNewClass(made, null), false);
            }

            @Override
            public Boolean visitMemberReference(MemberReferenceTree named, Void unused) {
                return named.getMode() == MemberReferenceTree.ReferenceMode.NEW && isInside(project.element(type.unit, named))
                        || reduce(super.visitMemberReference(named, null), false);
            }
        }.scan(tree.getBody(), null));
        if (names) {
            gives();
        }
        return null;
    }

    @Override
    public Void visitClass(ClassTree tree, Void unused) {
        return null;
    }

    @Override
    public Void visitAssert(AssertTree tree, Void unused) {
        return null;
    }

    // Conditions.

    private void condition(ExpressionTree tree) {
        ExpressionTree at = bare(tree);
        Object constant = Formats.constant(project, type.unit, at);
        if (constant instanceof Boolean known) {
            whenTrue = known ? copy(set) : everything();
            whenFalse = known ? everything() : copy(set);
        } else if (at instanceof UnaryTree not && at.getKind() == Tree.Kind.LOGICAL_COMPLEMENT) {
            condition(not.getExpression());
            BitSet turned = whenTrue;
            whenTrue = whenFalse;
            whenFalse = turned;
        } else if (at instanceof BinaryTree two && (at.getKind() == Tree.Kind.CONDITIONAL_AND || at.getKind() == Tree.Kind.CONDITIONAL_OR)) {
            boolean and = at.getKind() == Tree.Kind.CONDITIONAL_AND;
            condition(two.getLeftOperand());
            BitSet done = and ? whenFalse : whenTrue;
            set = and ? whenTrue : whenFalse;
            condition(two.getRightOperand());
            if (and) {
                whenFalse = both(done, whenFalse);
            } else {
                whenTrue = both(done, whenTrue);
            }
        } else if (at instanceof ConditionalExpressionTree choice) {
            condition(choice.getCondition());
            BitSet otherwise = whenFalse;
            set = whenTrue;
            condition(choice.getTrueExpression());
            BitSet yes = whenTrue;
            BitSet no = whenFalse;
            set = otherwise;
            condition(choice.getFalseExpression());
            whenTrue = both(yes, whenTrue);
            whenFalse = both(no, whenFalse);
        } else {
            scan(at, null);
            whenTrue = copy(set);
            whenFalse = copy(set);
        }
    }

    /** A condition as a value: both ways go on. */
    private void value(ExpressionTree tree) {
        condition(tree);
        set = both(whenTrue, whenFalse);
    }

    @Override
    public Void visitUnary(UnaryTree tree, Void unused) {
        if (tree.getKind() == Tree.Kind.LOGICAL_COMPLEMENT) {
            value(tree);
        } else if (tree.getKind().name().contains("CREMENT")) {
            changes(tree.getExpression(), null);
        } else {
            scan(tree.getExpression(), null);
        }
        return null;
    }

    @Override
    public Void visitBinary(BinaryTree tree, Void unused) {
        if (tree.getKind() == Tree.Kind.CONDITIONAL_AND || tree.getKind() == Tree.Kind.CONDITIONAL_OR) {
            value(tree);
            return null;
        }
        return super.visitBinary(tree, null);
    }

    @Override
    public Void visitConditionalExpression(ConditionalExpressionTree tree, Void unused) {
        condition(tree.getCondition());
        BitSet otherwise = whenFalse;
        set = whenTrue;
        scan(tree.getTrueExpression(), null);
        BitSet yes = set;
        set = otherwise;
        scan(tree.getFalseExpression(), null);
        set = both(yes, set);
        return null;
    }

    // Statements.

    @Override
    public Void visitIf(IfTree tree, Void unused) {
        condition(tree.getCondition());
        BitSet otherwise = whenFalse;
        set = whenTrue;
        scan(tree.getThenStatement(), null);
        BitSet then = set;
        set = otherwise;
        scan(tree.getElseStatement(), null);
        set = both(then, set);
        return null;
    }

    private Frame enter(Kind kind) {
        Frame frame = new Frame(kind, label);
        label = null;
        frames.push(frame);
        return frame;
    }

    private void jump(Frame to, boolean again) {
        for (Frame frame : frames) {
            if (frame == to) {
                break;
            }
            if (frame.kind == Kind.TRY) {
                frame.waiting.merge(new Exit(to, again), copy(set), Filling::both);
                set = everything();
                return;
            }
        }
        if (to == null) {
            first.and(set);
        } else if (again) {
            to.again = both(to.again, set);
        } else {
            to.left = both(to.left, set);
        }
        set = everything();
    }

    /** What a loop sets after the object is given out in it comes around: it is set again. */
    private void around(int from, boolean wasGiven) {
        if (given && !wasGiven) {
            all.subList(from, all.size()).forEach(late::set);
        }
    }

    @Override
    public Void visitWhileLoop(WhileLoopTree tree, Void unused) {
        loop(null, tree.getCondition(), null, tree.getStatement(), false);
        return null;
    }

    @Override
    public Void visitDoWhileLoop(DoWhileLoopTree tree, Void unused) {
        loop(null, tree.getCondition(), null, tree.getStatement(), true);
        return null;
    }

    @Override
    public Void visitForLoop(ForLoopTree tree, Void unused) {
        loop(tree.getInitializer(), tree.getCondition(), tree.getUpdate(), tree.getStatement(), false);
        return null;
    }

    private void loop(List<? extends Tree> initial, ExpressionTree condition, List<? extends Tree> update, Tree body, boolean bodyFirst) {
        Frame frame = enter(Kind.LOOP);
        scan(initial, null);
        int from = all.size();
        boolean wasGiven = given;
        BitSet out = null;
        if (!bodyFirst) {
            // Without a condition nothing ends it but a jump.
            whenTrue = set;
            whenFalse = everything();
            if (condition != null) {
                condition(condition);
            }
            out = whenFalse;
            set = whenTrue;
        }
        scan(body, null);
        set = both(set, frame.again);
        scan(update, null);
        if (bodyFirst) {
            condition(condition);
            out = whenFalse;
        }
        frames.pop();
        set = both(out, frame.left);
        around(from, wasGiven);
    }

    @Override
    public Void visitEnhancedForLoop(EnhancedForLoopTree tree, Void unused) {
        Frame frame = enter(Kind.LOOP);
        scan(tree.getExpression(), null);
        int from = all.size();
        boolean wasGiven = given;
        // It may run no time at all; what it sets stays set.
        BitSet none = copy(set);
        scan(tree.getStatement(), null);
        frames.pop();
        set = both(none, frame.left);
        around(from, wasGiven);
        return null;
    }

    @Override
    public Void visitLabeledStatement(LabeledStatementTree tree, Void unused) {
        label = tree.getLabel().toString();
        if (tree.getStatement() instanceof WhileLoopTree || tree.getStatement() instanceof DoWhileLoopTree
                || tree.getStatement() instanceof ForLoopTree || tree.getStatement() instanceof EnhancedForLoopTree) {
            scan(tree.getStatement(), null);
            return null;
        }
        Frame frame = enter(Kind.LABEL);
        scan(tree.getStatement(), null);
        frames.pop();
        set = both(set, frame.left);
        return null;
    }

    @Override
    public Void visitBreak(BreakTree tree, Void unused) {
        jump(target(tree.getLabel(), Kind.LOOP, Kind.SWITCH), false);
        return null;
    }

    @Override
    public Void visitContinue(ContinueTree tree, Void unused) {
        jump(target(tree.getLabel(), Kind.LOOP, Kind.LOOP), true);
        return null;
    }

    private Frame target(CharSequence named, Kind one, Kind other) {
        for (Frame frame : frames) {
            if (named != null ? frame.label != null && frame.label.contentEquals(named) : frame.kind == one || frame.kind == other) {
                return frame;
            }
        }
        throw new IllegalStateException("a jump without a target in " + type.name);
    }

    @Override
    public Void visitReturn(ReturnTree tree, Void unused) {
        scan(tree.getExpression(), null);
        jump(null, false);
        return null;
    }

    @Override
    public Void visitThrow(ThrowTree tree, Void unused) {
        scan(tree.getExpression(), null);
        // Nobody has an object whose constructor failed.
        set = everything();
        return null;
    }

    @Override
    public Void visitTry(TryTree tree, Void unused) {
        Frame frame = tree.getFinallyBlock() == null ? null : enter(Kind.TRY);
        // It may fail anywhere: what follows a failure knows only what was set before.
        BitSet start = copy(set);
        scan(tree.getResources(), null);
        scan(tree.getBlock(), null);
        BitSet end = set;
        for (CatchTree clause : tree.getCatches()) {
            set = copy(start);
            scan(clause.getBlock(), null);
            end = both(end, set);
        }
        set = end;
        if (frame == null) {
            return null;
        }
        frames.pop();
        set = start;
        scan(tree.getFinallyBlock(), null);
        BitSet done = set;
        frame.waiting.forEach((exit, there) -> {
            there.or(done);
            set = there;
            jump(exit.to(), exit.again());
        });
        end = copy(end);
        end.or(done);
        set = end;
        return null;
    }

    @Override
    public Void visitSwitch(SwitchTree tree, Void unused) {
        cases(tree.getExpression(), tree.getCases(), enter(Kind.SWITCH));
        return null;
    }

    @Override
    public Void visitSwitchExpression(SwitchExpressionTree tree, Void unused) {
        cases(tree.getExpression(), tree.getCases(), enter(Kind.VALUE));
        return null;
    }

    private void cases(ExpressionTree selector, List<? extends CaseTree> cases, Frame frame) {
        scan(selector, null);
        BitSet start = set;
        BitSet end = copy(start);
        // A switch that gives a value or matches a pattern has a case for every value.
        boolean whole = frame.kind == Kind.VALUE;
        for (CaseTree each : cases) {
            whole |= Modern.isDefault(each) || !Modern.patterns(each).isEmpty();
            set = copy(start);
            ExpressionTree guard = Modern.guard(each);
            if (guard != null) {
                condition(guard);
                set = whenTrue;
            }
            if (each.getBody() != null) {
                scan(each.getBody(), null);
                jump(frame, false);
            } else {
                scan(each.getStatements(), null);
            }
            end = set;
        }
        frames.pop();
        set = both(end, frame.left);
        if (!whole) {
            set = both(set, start);
        }
    }

    @Override
    public Void visitYield(YieldTree tree, Void unused) {
        scan(tree.getValue(), null);
        jump(target(null, Kind.VALUE, Kind.VALUE), false);
        return null;
    }
}
