import java.util.ArrayDeque;
import java.util.ArrayList;
import java.util.Comparator;
import java.util.Deque;
import java.util.HashSet;
import java.util.LinkedHashMap;
import java.util.LinkedHashSet;
import java.util.List;
import java.util.Map;
import java.util.Set;
import java.util.function.BiPredicate;
import javax.lang.model.element.TypeElement;
import javax.lang.model.element.VariableElement;

/**
 * Which exceptions a call of each piece of code can end in. The compiler's
 * {@code throws} clauses name the checked ones only, so all are followed
 * through the calls. An exception that no one wrote (an index out of bounds)
 * counts only where something would notice it: a catch, a finally or a
 * resource of the code itself or of a caller. Elsewhere it ends the program.
 */
final class CallGraph {
    /** More in one set become the one type above all. */
    private static final int MOST = 64;
    /** Reasons kept for one piece of code. */
    private static final int REASONS = 10;
    /** Calls and reads looked at from all static initialisations: without an end it would be the square of the program. */
    private static final int MOST_VISITS = 10_000_000;

    /** The try statements around a place, the nearest first. */
    record Handler(Handler around, List<TypeElement> catches, boolean always) {}

    /**
     * An exception made at a place; {@code written}: the source or a throws
     * clause names it. One of a null is made only when null can be at
     * {@code node}, and at a {@code collection} only when it refuses null;
     * then {@code because} is only the line.
     */
    private record Event(Handler in, TypeElement type, boolean written, String because, int node, int collection) {}

    /** A call; {@code starts}: it runs the static initialisation of a class. */
    private record Call(Unit from, Handler in, Unit to, boolean starts, String because, long at) {}

    /** A static field whose value is used. */
    private record Read(VariableElement field, long at) {}

    private record Reached(Unit unit, TypeElement type) {}

    /** A method, constructor, lambda or initialiser, or the choice of one at a call. */
    static final class Unit {
        /** The code whose text a lambda is in. */
        private final Unit around;
        private final List<Event> events = new ArrayList<>();
        private final List<Call> calls = new ArrayList<>();
        private final List<Call> callers = new ArrayList<>();
        private final List<Read> reads = new ArrayList<>();
        /** The static initialisation of a class: the calls and reads have their place in the text. */
        boolean isStart;
        long at;
        /** The search that came here last. */
        private Object seenBy;
        /** What code up the chain of callers catches; {@code all}: it notices every exception. */
        private final Set<TypeElement> watched = new HashSet<>();
        private boolean all;
        private boolean full;
        final Set<TypeElement> raises = new LinkedHashSet<>();
        /** Exceptions of its own that end the program. */
        final Set<TypeElement> traps = new LinkedHashSet<>();
        final Set<String> because = new LinkedHashSet<>();

        Unit(Unit around) {
            this.around = around;
        }

        void makes(Handler in, TypeElement type, boolean written, String because) {
            events.add(new Event(in, type, written, because, Graph.NONE, Graph.NONE));
        }

        /** A null at {@code node} would end here, for a {@code collection} that refuses one. */
        void needs(Handler in, TypeElement type, int node, int collection, String line) {
            events.add(new Event(in, type, false, line, node, collection));
        }

        void reads(VariableElement field) {
            reads.add(new Read(field, at));
        }

        void calls(Handler in, Unit to, String because) {
            add(new Call(this, in, to, false, because, at));
        }

        void starts(Handler in, Unit to, String because) {
            add(new Call(this, in, to, true, because, at));
        }

        private void add(Call call) {
            calls.add(call);
            call.to.callers.add(call);
        }
    }

    private final BiPredicate<TypeElement, TypeElement> isSubtype;
    private final TypeElement throwable;
    private final TypeElement failedStart;
    private final Graph values;
    private final Deque<Reached> news = new ArrayDeque<>();
    private int visits;

    CallGraph(BiPredicate<TypeElement, TypeElement> isSubtype, TypeElement throwable, TypeElement failedStart, Graph values) {
        this.isSubtype = isSubtype;
        this.throwable = throwable;
        this.failedStart = failedStart;
        this.values = values;
    }

    /**
     * Of the fields that a static initialisation sets, each with the place
     * where it has its value: those that code reads before. That is code of
     * the steps before, and everything they run.
     */
    Set<VariableElement> readBefore(Unit start, Map<VariableElement, Long> setAt) {
        Set<VariableElement> early = new HashSet<>();
        // By their place: what a later step runs again finds more of them set.
        List<Call> steps = new ArrayList<>(start.calls);
        steps.sort(Comparator.comparingLong(Call::at));
        note(start, setAt, -1, early);
        Object search = new Object();
        start.seenBy = search;
        Deque<Unit> queue = new ArrayDeque<>();
        for (Call step : steps) {
            reach(step.to, search, queue);
            while (!queue.isEmpty()) {
                Unit unit = queue.poll();
                visits += 1 + unit.reads.size() + unit.calls.size();
                if (visits > MOST_VISITS) {
                    return setAt.keySet();
                }
                note(unit, setAt, step.at, early);
                for (Call call : unit.calls) {
                    reach(call.to, search, queue);
                }
            }
        }
        return early;
    }

    private static void reach(Unit unit, Object search, Deque<Unit> queue) {
        if (unit.seenBy != search) {
            unit.seenBy = search;
            queue.add(unit);
        }
    }

    private static void note(Unit unit, Map<VariableElement, Long> setAt, long step, Set<VariableElement> early) {
        for (Read read : unit.reads) {
            Long set = setAt.get(read.field);
            if (set != null && set > (step < 0 ? read.at : step)) {
                early.add(read.field);
            }
        }
    }

    void solve(List<Unit> units) {
        watch(units);
        for (Unit unit : units) {
            for (Event event : unit.events) {
                boolean isNullness = event.node != Graph.NONE;
                if (isNullness && !(values.has(event.node, Graph.NULL)
                        && (event.collection == Graph.NONE || values.has(event.collection, Graph.REFUSES)))) {
                    continue;
                }
                if (event.written || isNoticed(unit, event.in, event.type)) {
                    String because = isNullness ? "a null raises " + event.type.getQualifiedName() + event.because : event.because;
                    raise(unit, event.in, event.type, because);
                } else {
                    unit.traps.add(event.type);
                }
            }
        }
        spread();
        inText(units);
        // A static initialiser that fails: the class that needed it gets another exception.
        Deque<Unit> late = new ArrayDeque<>();
        for (Unit unit : units) {
            for (Call call : unit.calls) {
                if (call.starts && fails(call.to)) {
                    needed(call, late);
                }
            }
        }
        while (!late.isEmpty()) {
            for (Call call : late.poll().callers) {
                if (call.starts) {
                    needed(call, late);
                }
            }
        }
        spread();
        inText(units);
    }

    private static boolean fails(Unit unit) {
        return !(unit.raises.isEmpty() && unit.traps.isEmpty());
    }

    /** A static initialisation that fails was needed here; {@code late} gets one that fails because of it, as of a class below. */
    private void needed(Call call, Deque<Unit> late) {
        boolean failed = fails(call.from);
        if (isNoticed(call.from, call.in, failedStart)) {
            raise(call.from, call.in, failedStart, call.because);
        } else {
            call.from.traps.add(failedStart);
        }
        if (call.from.isStart && !failed && fails(call.from)) {
            late.add(call.from);
        }
    }

    /**
     * What ends the program in a lambda is in the text of the code around it,
     * which is made first. A static initialisation has it only when it runs
     * the lambda: one it keeps for later does not make the class fail.
     */
    private void inText(List<Unit> units) {
        Map<Unit, List<Unit>> kept = new LinkedHashMap<>();
        for (int i = units.size() - 1; i >= 0; i--) {
            Unit unit = units.get(i);
            if (unit.around != null && unit.around.isStart && !unit.traps.isEmpty()) {
                kept.computeIfAbsent(unit.around, u -> new ArrayList<>()).add(unit);
            } else if (unit.around != null) {
                unit.around.traps.addAll(unit.traps);
            }
        }
        long visited = 0;
        for (Map.Entry<Unit, List<Unit>> each : kept.entrySet()) {
            Object search = new Object();
            Deque<Unit> queue = new ArrayDeque<>();
            reach(each.getKey(), search, queue);
            while (!queue.isEmpty() && visited <= MOST_VISITS) {
                Unit unit = queue.poll();
                visited += 1 + unit.calls.size();
                for (Call call : unit.calls) {
                    reach(call.to, search, queue);
                }
            }
            for (Unit lambda : each.getValue()) {
                if (lambda.seenBy == search || visited > MOST_VISITS) {
                    each.getKey().traps.addAll(lambda.traps);
                }
            }
        }
    }

    private void watch(List<Unit> units) {
        Deque<Unit> queue = new ArrayDeque<>(units);
        Set<Unit> waiting = new HashSet<>(units);
        while (!queue.isEmpty()) {
            Unit unit = queue.poll();
            waiting.remove(unit);
            for (Call call : unit.calls) {
                Unit to = call.to;
                int before = to.watched.size();
                boolean all = to.all;
                to.all |= unit.all || call.starts && isNoticed(unit, call.in, failedStart);
                if (!call.starts) {
                    to.watched.addAll(unit.watched);
                    for (Handler at = call.in; at != null; at = at.around) {
                        to.all |= at.always;
                        to.watched.addAll(at.catches);
                    }
                }
                to.all |= to.watched.size() > MOST;
                if (to.all) {
                    to.watched.clear();
                }
                if ((to.all != all || !to.all && to.watched.size() != before) && waiting.add(to)) {
                    queue.add(to);
                }
            }
        }
    }

    private boolean isNoticed(Unit unit, Handler in, TypeElement type) {
        for (Handler at = in; at != null; at = at.around) {
            if (at.always || at.catches.stream().anyMatch(c -> isRelated(c, type))) {
                return true;
            }
        }
        return unit.all || unit.watched.stream().anyMatch(c -> isRelated(c, type));
    }

    private boolean isRelated(TypeElement a, TypeElement b) {
        return isSubtype.test(a, b) || isSubtype.test(b, a);
    }

    private void raise(Unit unit, Handler in, TypeElement type, String because) {
        for (Handler at = in; at != null; at = at.around) {
            if (at.catches.stream().anyMatch(c -> isSubtype.test(type, c))) {
                return;
            }
        }
        if (unit.because.size() < REASONS) {
            unit.because.add(because);
        }
        if (unit.full || !unit.raises.add(type)) {
            return;
        }
        TypeElement added = type;
        if (unit.raises.size() > MOST) {
            unit.full = true;
            unit.raises.clear();
            unit.raises.add(throwable);
            added = throwable;
        }
        news.add(new Reached(unit, added));
    }

    private void spread() {
        while (!news.isEmpty()) {
            Reached next = news.poll();
            for (Call call : next.unit.callers) {
                // What a call of itself ends in, it ends in anyway.
                if (!call.starts && call.from != call.to) {
                    raise(call.from, call.in, next.type, call.because);
                }
            }
        }
    }
}
