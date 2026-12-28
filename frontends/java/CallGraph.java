import java.util.ArrayDeque;
import java.util.ArrayList;
import java.util.Deque;
import java.util.HashSet;
import java.util.LinkedHashSet;
import java.util.List;
import java.util.Set;
import java.util.function.BiPredicate;
import javax.lang.model.element.TypeElement;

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

    /** The try statements around a place, the nearest first. */
    record Handler(Handler around, List<TypeElement> catches, boolean always) {}

    /** An exception made at a place; {@code written}: the source or a throws clause names it. */
    private record Event(Handler in, TypeElement type, boolean written, String because) {}

    /** A call; {@code starts}: it runs the static initialisation of a class. */
    private record Call(Unit from, Handler in, Unit to, boolean starts, String because) {}

    private record Reached(Unit unit, TypeElement type) {}

    /** A method, constructor, lambda or initialiser, or the choice of one at a call. */
    static final class Unit {
        private final List<Event> events = new ArrayList<>();
        private final List<Call> calls = new ArrayList<>();
        private final List<Call> callers = new ArrayList<>();
        /** What code up the chain of callers catches; {@code all}: it notices every exception. */
        private final Set<TypeElement> watched = new HashSet<>();
        private boolean all;
        private boolean full;
        final Set<TypeElement> raises = new LinkedHashSet<>();
        /** Exceptions of its own that end the program. */
        final Set<TypeElement> traps = new LinkedHashSet<>();
        final Set<String> because = new LinkedHashSet<>();

        void makes(Handler in, TypeElement type, boolean written, String because) {
            events.add(new Event(in, type, written, because));
        }

        void calls(Handler in, Unit to, String because) {
            add(new Call(this, in, to, false, because));
        }

        void starts(Handler in, Unit to, String because) {
            add(new Call(this, in, to, true, because));
        }

        private void add(Call call) {
            if (call.to != this || call.starts) {
                calls.add(call);
                call.to.callers.add(call);
            }
        }
    }

    private final BiPredicate<TypeElement, TypeElement> isSubtype;
    private final TypeElement throwable;
    private final TypeElement failedStart;
    private final Deque<Reached> news = new ArrayDeque<>();

    CallGraph(BiPredicate<TypeElement, TypeElement> isSubtype, TypeElement throwable, TypeElement failedStart) {
        this.isSubtype = isSubtype;
        this.throwable = throwable;
        this.failedStart = failedStart;
    }

    void solve(List<Unit> units) {
        watch(units);
        for (Unit unit : units) {
            for (Event event : unit.events) {
                if (event.written || isNoticed(unit, event.in, event.type)) {
                    raise(unit, event.in, event.type, event.because);
                } else {
                    unit.traps.add(event.type);
                }
            }
        }
        spread();
        // A static initialiser that fails: the class that needed it gets another exception.
        for (Unit unit : units) {
            for (Call call : unit.calls) {
                if (call.starts && !(call.to.raises.isEmpty() && call.to.traps.isEmpty())) {
                    if (isNoticed(unit, call.in, failedStart)) {
                        raise(unit, call.in, failedStart, call.because);
                    } else {
                        unit.traps.add(failedStart);
                    }
                }
            }
        }
        spread();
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
                if (!call.starts) {
                    raise(call.from, call.in, next.type, call.because);
                }
            }
        }
    }
}
