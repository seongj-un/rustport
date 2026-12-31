import java.util.ArrayList;
import java.util.Collections;
import java.util.HashMap;
import java.util.HashSet;
import java.util.IdentityHashMap;
import java.util.List;
import java.util.Map;
import java.util.Set;
import java.util.function.Predicate;
import javax.lang.model.element.Element;
import javax.lang.model.element.Modifier;
import javax.lang.model.element.TypeElement;
import javax.lang.model.element.TypeParameterElement;
import javax.lang.model.type.ArrayType;
import javax.lang.model.type.DeclaredType;
import javax.lang.model.type.IntersectionType;
import javax.lang.model.type.TypeKind;
import javax.lang.model.type.TypeMirror;
import javax.lang.model.type.TypeVariable;
import javax.lang.model.type.WildcardType;

/**
 * Types with a node of the {@link Graph} at every place that holds a
 * reference: {@code Map<String, List<Item>>} has four. A generic declaration
 * is used with the nodes of the arguments it is used with.
 */
final class Shapes {
    private static final Shape[] NO_ARGS = {};
    /** Deeper than any written type: ends types that name themselves. */
    private static final int MAX_DEPTH = 12;
    /**
     * What a place declared as {@code T} tells each use: not the text and the
     * order, which it has from every type that stands for {@code T} anywhere;
     * the argument of the use has its own.
     */
    private static final int OF_ALL_USES = Graph.ALL & ~Graph.SHOWN;
    /** They get values of their {@code T} and never give one, so what an object holds is not in them. */
    private static final Set<String> TAKES_ONLY = Set.of("java.lang.Comparable", "java.util.Comparator", "java.util.function.Consumer",
            "java.util.function.Predicate");

    /** A type, the node of its value, and the shapes of its arguments (an array: its element). */
    record Shape(TypeMirror type, int node, Shape[] args, boolean generic) {
        Shape at(int other) {
            return other == node ? this : new Shape(type, other, args, generic);
        }

        Shape as(TypeMirror other) {
            return new Shape(other, node, args, generic);
        }

        /** The element of an array. */
        Shape element() {
            return args[0];
        }

        /** How many nodes it has. */
        int size() {
            int all = 1;
            for (Shape arg : args) {
                all += arg.size();
            }
            return all;
        }
    }

    /**
     * What type parameters stand for in one use of a generic declaration. The
     * first {@code own} are its own, the others those of the classes around
     * it, which the IR does not name where it names the inner class.
     */
    record Env(List<? extends TypeParameterElement> params, Shape[] args, int own, Env next) {
        static Shape get(Env env, Element param) {
            for (Env at = env; at != null; at = at.next) {
                int i = at.params.indexOf(param);
                if (i >= 0 && i < at.args.length) {
                    return at.args[i];
                }
            }
            return null;
        }

        static boolean isAround(Env env, Element param) {
            for (Env at = env; at != null; at = at.next) {
                int i = at.params.indexOf(param);
                if (i >= 0 && i < at.args.length) {
                    return i >= at.own;
                }
            }
            return false;
        }
    }

    final Graph graph;
    final SamePlace places;
    private final Project project;
    /** Everything a type parameter stands for anywhere in the program. */
    private final Map<Element, Integer> instances = new HashMap<>();
    private final Map<Element, List<Shape>> bounds = new HashMap<>();
    /** The nulls of an object that goes on as itself: its class has them wherever it names the parameter. */
    private final Map<Element, Integer> nulls = new HashMap<>();
    private final Map<TypeElement, List<? extends TypeParameterElement>> parameters = new HashMap<>();
    /** The arguments of {@code this} in its class, where a type parameter means itself. */
    private final Set<Shape[]> selves = Collections.newSetFromMap(new IdentityHashMap<>());
    private final Map<TypeElement, List<Shape>> supertypes = new HashMap<>();
    /** Types that are not above a type of the program: they are looked for on every way up only once. */
    private final Map<TypeElement, Set<TypeElement>> notAbove = new HashMap<>();
    /** The types whose supertypes are being read: not all of them are known. */
    private int reading;
    /** What the types above a class hold by its declaration. */
    private final Map<TypeElement, Integer> written = new HashMap<>();
    private final Map<TypeElement, Map<TypeElement, List<? extends TypeMirror>>> libraryArguments = new HashMap<>();
    /** The captured types that are being written, each as its bound. */
    private final List<Element> writing = new ArrayList<>();
    /** Whether a type parameter means itself where the scan is. */
    Predicate<Element> inScope = p -> true;

    Shapes(Project project, Graph graph) {
        this.project = project;
        this.graph = graph;
        this.places = new SamePlace(this, graph);
    }

    /** What a wildcard or a captured one allows: its bound. */
    TypeMirror core(TypeMirror type) {
        return core(type, null);
    }

    /**
     * Also notes the captured ones on the way in {@code passed}, and stops at
     * one that is there: the bound of the {@code ?} in a {@code Range<?>} may
     * be a {@code Comparable} of itself, which has no end.
     */
    TypeMirror core(TypeMirror type, List<Element> passed) {
        for (int i = 0; i < MAX_DEPTH; i++) {
            if (type.getKind() == TypeKind.WILDCARD) {
                WildcardType wildcard = (WildcardType) type;
                type = wildcard.getExtendsBound() != null ? wildcard.getExtendsBound()
                        : wildcard.getSuperBound() != null ? wildcard.getSuperBound() : object();
            } else if (isCaptured(type)) {
                TypeVariable captured = (TypeVariable) type;
                if (passed != null) {
                    if (passed.contains(captured.asElement())) {
                        return type;
                    }
                    passed.add(captured.asElement());
                }
                boolean lower = captured.getLowerBound().getKind() != TypeKind.NULL;
                type = lower ? captured.getLowerBound() : captured.getUpperBound();
            } else {
                return type;
            }
        }
        return object();
    }

    private TypeMirror object() {
        return project.named("java.lang.Object").asType();
    }

    static boolean isCaptured(TypeMirror type) {
        return type.getKind() == TypeKind.TYPEVAR
                && ((TypeVariable) type).asElement().getSimpleName().toString().startsWith("<captured");
    }

    /** The class or interface of a value; null for type variables and arrays. */
    TypeElement element(Shape shape) {
        return Project.element(core(shape.type()));
    }

    Shape fresh(TypeMirror type) {
        return fresh(type, 0, new ArrayList<>());
    }

    /** {@code around} are the captured types whose bounds this one is in. */
    private Shape fresh(TypeMirror type, int depth, List<Element> around) {
        if (type.getKind().isPrimitive() || type.getKind() == TypeKind.VOID || type.getKind() == TypeKind.NONE) {
            return new Shape(type, Graph.NONE, NO_ARGS, false);
        }
        int outside = around.size();
        TypeMirror core = core(type, around);
        int node = graph.node();
        // The N of a Node<N, E> in the bound of N itself: each level more would have as many again for every parameter.
        if (isCaptured(core) || depth > MAX_DEPTH && core.getKind() != TypeKind.ARRAY) {
            graph.mayBeNull(node);
            around.subList(outside, around.size()).clear();
            return new Shape(type, node, NO_ARGS, false);
        }
        Shape made = fresh(type, core, node, depth, around);
        around.subList(outside, around.size()).clear();
        return made;
    }

    private Shape fresh(TypeMirror type, TypeMirror core, int node, int depth, List<Element> around) {
        switch (core.getKind()) {
            case ARRAY -> {
                Shape element = fresh(((ArrayType) core).getComponentType(), depth + 1, around);
                return new Shape(type, node, new Shape[] {element}, element.generic());
            }
            case TYPEVAR -> {
                graph.edge(instance(((TypeVariable) core).asElement()), node, Graph.SHOWN);
                graph.edge(nulls(((TypeVariable) core).asElement()), node, Graph.NULL);
                graph.mark(node, Graph.OPEN);
                return new Shape(type, node, NO_ARGS, true);
            }
            case DECLARED -> {
                List<? extends TypeMirror> written = arguments((DeclaredType) core);
                Shape[] args = new Shape[written.size()];
                boolean generic = false;
                for (int i = 0; i < args.length; i++) {
                    args[i] = fresh(written.get(i), depth + 1, around);
                    generic |= args[i].generic();
                }
                Shape made = new Shape(type, node, args, generic);
                stands(env(Project.element(core), made));
                return made;
            }
            default -> {
                return new Shape(type, node, NO_ARGS, false);
            }
        }
    }

    /** A null. */
    Shape none(TypeMirror type) {
        Shape none = new Shape(type, graph.node(), NO_ARGS, false);
        graph.mark(none.node(), Graph.NULL);
        return none;
    }

    /** The node of every value a type parameter stands for. */
    int instance(Element param) {
        return instances.computeIfAbsent(param, p -> graph.node());
    }

    private int nulls(Element param) {
        return nulls.computeIfAbsent(param, p -> graph.node());
    }

    /** The arguments of a type, and after them those of the classes around it: {@code Chain<String>.Node} has one. */
    static List<? extends TypeMirror> arguments(DeclaredType type) {
        List<? extends TypeMirror> own = type.getTypeArguments();
        if (type.getEnclosingType().getKind() != TypeKind.DECLARED) {
            return own;
        }
        List<TypeMirror> all = new ArrayList<>(own);
        all.addAll(arguments((DeclaredType) type.getEnclosingType()));
        return all;
    }

    /** The type parameters of a type, in the order of {@link #arguments}. */
    List<? extends TypeParameterElement> parameters(TypeElement type) {
        List<? extends TypeParameterElement> known = parameters.get(type);
        if (known == null) {
            known = type.getTypeParameters();
            if (((DeclaredType) type.asType()).getEnclosingType() instanceof DeclaredType around) {
                List<TypeParameterElement> all = new ArrayList<>(known);
                all.addAll(parameters((TypeElement) around.asElement()));
                known = all;
            }
            parameters.put(type, known);
        }
        return known;
    }

    /** {@code shape} is {@code this} in the code of its class. */
    Shape itself(Shape shape) {
        if (shape.args().length > 0) {
            selves.add(shape.args());
            for (Shape arg : shape.args()) {
                graph.edge(arg.node(), nulls(((TypeVariable) core(arg.type())).asElement()), Graph.NULL);
            }
        }
        return shape;
    }

    /** Notes what the parameters stand for in one use. */
    void stands(Env env) {
        if (env == null) {
            return;
        }
        for (int i = 0; i < Math.min(env.params().size(), env.args().length); i++) {
            Shape arg = env.args()[i];
            int all = instance(env.params().get(i));
            graph.edge(arg.node(), all);
            TypeMirror core = core(arg.type());
            if (core.getKind() == TypeKind.TYPEVAR) {
                graph.edge(instance(((TypeVariable) core).asElement()), all);
            }
            show(arg, all);
            if (project.isProject(env.params().get(i).getGenericElement())) {
                places.standsFor(arg, env.params().get(i));
            }
            List<Shape> above = boundsOf(env.params().get(i));
            for (int j = 0; j < above.size(); j++) {
                fits(arg, above.get(j), env);
            }
        }
    }

    /** What is known of the arguments of a bound and of the type that stands for the parameter goes both ways. */
    private void fits(Shape arg, Shape bound, Env env) {
        if (core(bound.type()) instanceof TypeVariable above) {
            // U extends T: a value of U may go where a T does.
            Shape stood = standsFor(bound, env);
            if (stood != null) {
                flow(arg, stood);
            }
            if (stood == null || Env.isAround(env, above.asElement())) {
                graph.edge(arg.node(), nulls(above.asElement()), Graph.NULL);
            }
            if (isRaw(arg)) {
                boundsOf(above.asElement()).forEach(b -> fits(arg, b, env));
            } else {
                fitsAll(arg, boundsOf(above.asElement()), env);
            }
            return;
        }
        if (bound.args().length > 0 && isRaw(arg)) {
            // B extends Box<String>, given a new Box[] {c}: what the bound says of a Box is of every one that is put in there.
            places.isAlso(arg, inside(bound, env));
        }
        Shape above = bound.args().length == 0 || element(bound) == null ? null : asSuper(arg, element(bound));
        if (above == null) {
            return;
        }
        boolean compares = element(bound).getQualifiedName().contentEquals("java.lang.Comparable");
        for (int i = 0; i < Math.min(above.args().length, bound.args().length); i++) {
            Shape wanted = inside(bound.args()[i], env);
            if (compares || wanted.type() instanceof WildcardType wildcard && wildcard.getSuperBound() != null) {
                // Its values only go in, and no code puts them there: they are not in what the place is by its other names.
                moves(wanted, above.args()[i]);
            } else {
                unify(wanted, above.args()[i]);
            }
        }
    }

    /** A {@code Box} without the arguments it has. */
    private boolean isRaw(Shape shape) {
        return core(shape.type()) instanceof DeclaredType type && arguments(type).isEmpty() && !parameters((TypeElement) type.asElement()).isEmpty();
    }

    /** {@code T extends Object & List<String>}: what stands for T may have the type of one of them, but U is all of them. */
    private void fitsAll(Shape arg, List<Shape> bounds, Env env) {
        while (bounds.size() == 1 && core(bounds.get(0).type()) instanceof TypeVariable above) {
            bounds = boundsOf(above.asElement());
        }
        for (int i = 0; bounds.size() > 1 && i < bounds.size(); i++) {
            fits(arg, bounds.get(i), env);
        }
    }

    /** The shape with the type an expression has; a type it does not fit may be anything. */
    Shape retype(Shape shape, TypeMirror type) {
        TypeMirror core = core(type);
        int args = core.getKind() == TypeKind.ARRAY ? 1 : core.getKind() == TypeKind.DECLARED ? arguments((DeclaredType) core).size() : 0;
        if (args == shape.args().length) {
            return shape.as(type);
        }
        Shape other = fresh(type);
        graph.mayBeNull(other.node());
        graph.edge(shape.node(), other.node());
        show(shape, other.node());
        recover(other.args(), null, other.node());
        return other;
    }

    /** Whether its type has arguments that it does not: {@link #fresh} ended there. What it holds goes along as in an Object. */
    private boolean isCut(Shape shape) {
        return shape.args().length == 0 && core(shape.type()) instanceof DeclaredType type && !arguments(type).isEmpty();
    }

    /** A value that may be anything as far as the frontend can tell. */
    Shape unsure(Shape shape) {
        graph.mayBeNull(shape.node());
        for (Shape arg : shape.args()) {
            unsure(arg);
        }
        return shape;
    }

    /** {@code target} shows what is inside {@code shape}: its text and hash code are made of it. */
    void show(Shape shape, int target) {
        hide(shape.args(), null, target);
        hideWritten(shape, target);
    }

    /** {@code class Colors extends Box<Set<Color>>}: the type of the value does not name what is written above it. */
    private void hideWritten(Shape shape, int value) {
        if (project.type(element(shape)) != null) {
            graph.holds(value, written(element(shape)));
        }
    }

    private int written(TypeElement type) {
        supertypes(type);
        return written.get(type);
    }

    /** All but the type parameters, which the value has arguments for. */
    private void gather(Shape[] args, int held, List<Integer> all) {
        for (Shape arg : args) {
            if (core(arg.type()).getKind() != TypeKind.TYPEVAR) {
                all.add(arg.node());
                places.isHiddenIn(arg, held);
                gather(arg.args(), held, all);
                if (project.type(element(arg)) != null) {
                    all.add(written(element(arg)));
                }
            }
        }
    }

    /** The value goes on as a type that names only what {@code named} has: the rest goes along with the value. */
    private void hide(Shape[] args, Shape named, int value) {
        for (Shape arg : args) {
            if (named == null || !names(named, arg)) {
                graph.edge(arg.node(), value, Graph.SHOWN);
                graph.holds(value, arg.node());
                places.isHiddenIn(arg, value);
                show(arg, value);
            }
        }
    }

    /** The other way round: these can be null, and have the text and the order of anything that went along. */
    private void recover(Shape[] args, Shape named, int value) {
        for (Shape arg : args) {
            if (named == null || !names(named, arg)) {
                graph.mayBeNull(arg.node());
                graph.held(value, arg.node());
                places.isFoundIn(arg, value);
                recover(arg.args(), null, value);
            }
        }
    }

    private static boolean names(Shape shape, Shape wanted) {
        for (Shape arg : shape.args()) {
            if (arg.node() == wanted.node() || names(arg, wanted)) {
                return true;
            }
        }
        return false;
    }

    /** A value of {@code from} goes where {@code to} is expected. */
    void flow(Shape from, Shape to) {
        if (from != null && to != null && from != to) {
            places.puts(from, to);
            moves(from, to);
        }
    }

    private void moves(Shape from, Shape to) {
        graph.edge(from.node(), to.node());
        named(from, to);
        align(from, to, false);
    }

    private void named(Shape from, Shape to) {
        if (graph.has(from.node(), Graph.OPEN) && core(from.type()) instanceof TypeVariable param && core(to.type()).getKind() != TypeKind.TYPEVAR) {
            // No argument says it where the value goes.
            graph.edge(instance(param.asElement()), to.node(), Graph.NULL | Graph.FIXED | Graph.REFUSES);
        }
    }

    /** The node of a value where it is known by the type of {@code place}, which may not name what it holds. */
    int seenAs(Shape value, Shape place) {
        if (place == null || element(value) == element(place)) {
            return value.node();
        }
        int node = graph.node();
        flow(value, place.at(node));
        return node;
    }

    /** One place seen from two sides: what either gets, both have. */
    void unify(Shape a, Shape b) {
        if (a == b) {
            return;
        }
        graph.same(a.node(), b.node());
        named(a, b);
        named(b, a);
        align(a, b, true);
    }

    private void align(Shape from, Shape to, boolean both) {
        if (from.args().length == 0 && to.args().length == 0) {
            if (element(from) != element(to)) {
                hideWritten(from, to.node());
                if (both) {
                    hideWritten(to, from.node());
                }
            }
            return;
        }
        TypeMirror source = core(from.type());
        TypeMirror wanted = core(to.type());
        if (source.getKind() == TypeKind.ARRAY && wanted.getKind() == TypeKind.ARRAY) {
            unify(from.element(), to.element());
            places.isAlso(from.element(), to.element());
            return;
        }
        boolean named = !isCut(from) && !isCut(to);
        if (named && to.args().length > 0 && element(to) != null) {
            Shape above = asSuper(from, element(to));
            if (above != null) {
                pair(above, to);
                if (above != from) {
                    hide(from.args(), above, to.node());
                    hideWritten(from, to.node());
                }
                return;
            }
            Shape below = element(from) == null ? null : asSuper(to, element(from));
            if (below != null && from.args().length > 0) {
                pair(from, below);
                recover(to.args(), below, from.node());
                if (both) {
                    hide(to.args(), below, from.node());
                }
                return;
            }
        }
        if (named && both && to.args().length == 0 && element(from) != null) {
            // A List<Box<Item>> given as a List<? super Low>: a Low goes in where a Box<Item> comes out.
            Shape below = asSuper(to, element(from));
            if (below != null) {
                pair(from, below);
            }
        }
        show(from, to.node());
        if (both) {
            show(to, from.node());
        }
        if (source.getKind() != TypeKind.NULL) {
            recover(to.args(), null, to.node());
        }
        if (both && !named) {
            recover(from.args(), null, from.node());
        }
    }

    /** Whether a value of the one type can be one of the other too. */
    boolean mayBe(Shape value, Shape place) {
        TypeMirror type = core(value.type());
        return type.getKind() == TypeKind.NULL || overlap(project.types.erasure(type), project.types.erasure(core(place.type())));
    }

    private boolean overlap(TypeMirror a, TypeMirror b) {
        if (a.getKind().isPrimitive() || b.getKind().isPrimitive()) {
            return a.getKind() == b.getKind();
        }
        if (a instanceof ArrayType one && b instanceof ArrayType two) {
            return overlap(one.getComponentType(), two.getComponentType());
        }
        if (project.types.isSubtype(a, b) || project.types.isSubtype(b, a)) {
            return true;
        }
        TypeElement one = Project.element(a);
        TypeElement two = Project.element(b);
        // An object can be of both types when a class below the one may name the other.
        return one != null && two != null && (one.getKind().isInterface() && !two.getModifiers().contains(Modifier.FINAL)
                || two.getKind().isInterface() && !one.getModifiers().contains(Modifier.FINAL));
    }

    private void pair(Shape a, Shape b) {
        for (int i = 0; i < Math.min(a.args().length, b.args().length); i++) {
            unify(a.args()[i], b.args()[i]);
        }
    }

    /** The shape seen as one of its supertypes; null when it is not one. */
    Shape asSuper(Shape shape, TypeElement target) {
        TypeMirror core = core(shape.type());
        if (core.getKind() == TypeKind.TYPEVAR) {
            return firstOf(boundsOf(((TypeVariable) core).asElement()), target, shape.node());
        }
        if (core.getKind() == TypeKind.INTERSECTION) {
            return firstOf(((IntersectionType) core).getBounds().stream().map(this::fresh).toList(), target, shape.node());
        }
        TypeElement element = Project.element(core);
        if (element == null || element == target) {
            return element == null ? null : shape;
        }
        Env env = env(element, shape);
        if (project.type(element) == null) {
            List<? extends TypeMirror> written = argumentsAbove(element).get(target);
            if (written == null) {
                return null;
            }
            Shape[] args = written.stream().map(w -> substitute(w, env)).toArray(Shape[]::new);
            return new Shape(target.asType(), shape.node(), args, false);
        }
        if (notAbove.getOrDefault(element, Set.of()).contains(target)) {
            return null;
        }
        for (Shape above : supertypes(element)) {
            Shape found = asSuper(above, target);
            if (found != null) {
                Shape[] args = found.args().clone();
                for (int i = 0; i < args.length; i++) {
                    args[i] = inside(args[i], env);
                }
                return new Shape(found.type(), shape.node(), args, found.generic());
            }
        }
        if (reading == 0) {
            notAbove.computeIfAbsent(element, e -> new HashSet<>()).add(target);
        }
        return null;
    }

    private Shape firstOf(List<Shape> shapes, TypeElement target, int node) {
        for (Shape shape : shapes) {
            Shape found = asSuper(shape, target);
            if (found != null) {
                return found.at(node);
            }
        }
        return null;
    }

    /** The bounds of a type parameter, one shape for the whole program. */
    List<Shape> boundsOf(Element param) {
        List<Shape> known = bounds.get(param);
        if (known == null) {
            known = new ArrayList<>();
            bounds.put(param, known);
            for (TypeMirror bound : ((TypeParameterElement) param).getBounds()) {
                known.add(fresh(bound));
            }
        }
        return known;
    }

    /** What a project type names after extends and implements, one shape for the whole program. */
    List<Shape> supertypes(TypeElement type) {
        List<Shape> known = supertypes.get(type);
        if (known == null) {
            known = new ArrayList<>();
            supertypes.put(type, known);
            reading++;
            // Reading Comparable<Row> above Row already asks for it: the edges come when all are read.
            int held = graph.node();
            written.put(type, held);
            places.isOfClass(held);
            for (TypeMirror above : project.types.directSupertypes(type.asType())) {
                known.add(fresh(above));
            }
            List<Integer> all = new ArrayList<>();
            for (Shape above : known) {
                boolean takesOnly = TAKES_ONLY.contains(element(above).getQualifiedName().toString());
                gather(above.args(), held, takesOnly ? new ArrayList<>() : all);
                if (project.type(element(above)) != null) {
                    all.add(written(element(above)));
                }
            }
            all.removeIf(node -> node == Graph.NONE);
            all.forEach(node -> graph.edge(node, held, Graph.SHOWN));
            if (all.isEmpty() && known.stream().allMatch(above -> above.args().length == 0)) {
                written.put(type, Graph.NONE);
            }
            reading--;
        }
        return known;
    }

    /** The one of them that {@code named} is, as it is written. */
    Shape supertype(TypeElement type, TypeMirror named) {
        TypeElement wanted = Project.element(named);
        for (Shape above : supertypes(type)) {
            if (element(above) == wanted) {
                return above.at(Graph.NONE);
            }
        }
        throw new IllegalStateException("no supertype " + named + " of " + type);
    }

    /** The arguments of every supertype of a JDK type, in its own type parameters. */
    private Map<TypeElement, List<? extends TypeMirror>> argumentsAbove(TypeElement type) {
        Map<TypeElement, List<? extends TypeMirror>> known = libraryArguments.get(type);
        if (known == null) {
            known = new HashMap<>();
            libraryArguments.put(type, known);
            List<TypeMirror> queue = new ArrayList<>(List.of(type.asType()));
            for (int i = 0; i < queue.size(); i++) {
                for (TypeMirror above : project.types.directSupertypes(queue.get(i))) {
                    TypeElement element = Project.element(above);
                    if (element != null && known.putIfAbsent(element, arguments((DeclaredType) above)) == null) {
                        queue.add(above);
                    }
                }
            }
        }
        return known;
    }

    /** What the type parameters of {@code type} stand for in {@code shape}, which is one of it; null in {@code this}: themselves. */
    Env env(TypeElement type, Shape shape) {
        List<? extends TypeParameterElement> params = parameters(type);
        return params.isEmpty() || shape.args().length == 0 || selves.contains(shape.args()) ? null
                : new Env(params, shape.args(), type.getTypeParameters().size(), null);
    }

    /** The type of a JDK declaration in one use of it. */
    Shape substitute(TypeMirror type, Env env) {
        if (type.getKind().isPrimitive() || type.getKind() == TypeKind.VOID) {
            return new Shape(type, Graph.NONE, NO_ARGS, false);
        }
        TypeMirror core = core(type);
        switch (core.getKind()) {
            case TYPEVAR -> {
                Shape found = Env.get(env, ((TypeVariable) core).asElement());
                return found != null ? found : unsure(fresh(object()));
            }
            case ARRAY -> {
                return new Shape(type, graph.node(), new Shape[] {substitute(((ArrayType) core).getComponentType(), env)}, false);
            }
            case DECLARED -> {
                Shape[] args = arguments((DeclaredType) core).stream().map(a -> substitute(a, env)).toArray(Shape[]::new);
                return new Shape(type, graph.node(), args, false);
            }
            default -> {
                return fresh(type);
            }
        }
    }

    /** What reading a project declaration of this shape gives in one use of it. */
    Shape read(Shape declared, Env env) {
        Shape stood = standsFor(declared, env);
        if (stood == null) {
            return declared.generic() ? inside(declared, env) : declared;
        }
        int node = graph.node();
        graph.edge(declared.node(), node, OF_ALL_USES);
        graph.edge(stood.node(), node);
        return stood.at(node);
    }

    /** Where a value given to a project declaration of this shape goes in one use of it. */
    Shape write(Shape declared, Env env) {
        Shape stood = standsFor(declared, env);
        if (stood == null) {
            return declared.generic() ? inside(declared, env) : declared;
        }
        Element param = ((TypeVariable) core(declared.type())).asElement();
        if (Env.get(env, param) == null) {
            return stood.at(declared.node());
        }
        if (!Env.isAround(env, param)) {
            return stood;
        }
        // Where no argument in the IR can say that there is a null, the declaration does. The text and the order are of this use.
        int node = graph.node();
        graph.edge(node, declared.node());
        graph.alsoNamed(node, stood.node());
        return stood.at(node);
    }

    /** The shape as an argument of another one: reading and writing go both ways. */
    Shape inside(Shape declared, Env env) {
        if (!declared.generic()) {
            return declared;
        }
        Shape stood = standsFor(declared, env);
        if (stood != null) {
            graph.edge(declared.node(), stood.node(), OF_ALL_USES);
            Element param = ((TypeVariable) core(declared.type())).asElement();
            if (Env.isAround(env, param) && core(stood.type()) instanceof TypeVariable same && same.asElement() == param) {
                graph.edge(stood.node(), declared.node());
            }
            return stood;
        }
        Shape[] args = declared.args().clone();
        boolean generic = args.length == 0;
        for (int i = 0; i < args.length; i++) {
            args[i] = inside(args[i], env);
            generic |= args[i].generic();
        }
        return new Shape(declared.type(), declared.node(), args, generic);
    }

    private Shape standsFor(Shape declared, Env env) {
        if (!declared.generic() || declared.args().length > 0) {
            return null;
        }
        Element param = ((TypeVariable) core(declared.type())).asElement();
        Shape found = Env.get(env, param);
        // A parameter of a type around the used one, from outside of it.
        return found != null || inScope.test(param) ? found : unsure(fresh(object()));
    }

    /** A node with everything the value can be, also as what a type parameter stands for. */
    int wholeNode(Shape shape) {
        TypeMirror core = core(shape.type());
        if (core.getKind() != TypeKind.TYPEVAR || shape.node() == Graph.NONE) {
            return shape.node();
        }
        int node = graph.node();
        graph.edge(shape.node(), node);
        graph.edge(instance(((TypeVariable) core).asElement()), node);
        return node;
    }

    /** Writes the type as the IR has it, {@code jvm_nullable} where null can be. */
    void write(Json json, Shape shape) {
        if (isInItself(shape.type())) {
            any(json);
        } else if (shape.type().getKind() == TypeKind.WILDCARD) {
            wildcard(json, (WildcardType) shape.type(), shape);
        } else if (graph.has(shape.node(), Graph.NULL)) {
            json.open('{').field("kind", "jvm_nullable").key("target");
            plain(json, shape.type(), shape.args());
            json.close('}');
        } else {
            plain(json, shape.type(), shape.args());
        }
    }

    void write(Json json, TypeMirror type) {
        plain(json, type, null);
    }

    private void plain(Json json, TypeMirror type, Shape[] args) {
        if (isInItself(type)) {
            any(json);
            return;
        }
        if (type.getKind() == TypeKind.WILDCARD) {
            wildcard(json, (WildcardType) type, null);
            return;
        }
        int outside = writing.size();
        TypeMirror core = core(type, writing);
        json.open('{');
        switch (core.getKind()) {
            case BOOLEAN -> json.field("kind", "boolean");
            case BYTE -> number(json, "jvm_int", 8);
            case SHORT -> number(json, "jvm_int", 16);
            case INT -> number(json, "jvm_int", 32);
            case LONG -> number(json, "jvm_int", 64);
            case FLOAT -> number(json, "jvm_float", 32);
            case DOUBLE -> number(json, "jvm_float", 64);
            case CHAR -> json.field("kind", "jvm_char");
            case VOID, NONE -> json.field("kind", "void");
            case NULL -> json.field("kind", "null");
            case TYPEVAR -> json.field("kind", "type_param").field("name", ((TypeVariable) core).asElement().getSimpleName().toString());
            case ARRAY -> {
                json.field("kind", "jvm_array").key("element");
                argument(json, ((ArrayType) core).getComponentType(), args, 0);
            }
            case INTERSECTION -> {
                json.field("kind", "intersection").key("types").open('[');
                ((IntersectionType) core).getBounds().forEach(b -> write(json, b));
                json.close(']');
            }
            case DECLARED -> declared(json, (DeclaredType) core, args);
            default -> json.field("kind", "other").field("text", core.toString());
        }
        json.close('}');
        writing.subList(outside, writing.size()).clear();
    }

    /** The {@code Comparable} that is the bound of a captured type is one of that type again, without an end. */
    private boolean isInItself(TypeMirror type) {
        return !writing.isEmpty() && isCaptured(core(type, new ArrayList<>(writing)));
    }

    /** {@code ?} */
    private static void any(Json json) {
        json.open('{').field("kind", "jvm_wildcard").field("bound", "none").key("target");
        json.nothing();
        json.close('}');
    }

    private static void number(Json json, String kind, int bits) {
        json.field("kind", kind).field("bits", bits);
    }

    /** The shape of a wildcard is the one of its bound. */
    private void wildcard(Json json, WildcardType type, Shape shape) {
        boolean above = type.getSuperBound() != null;
        TypeMirror bound = above ? type.getSuperBound() : type.getExtendsBound();
        json.open('{').field("kind", "jvm_wildcard").field("bound", bound == null ? "none" : above ? "super" : "extends").key("target");
        if (bound == null) {
            json.nothing();
        } else if (shape == null) {
            write(json, bound);
        } else {
            write(json, shape.as(bound));
        }
        json.close('}');
    }

    private void declared(Json json, DeclaredType type, Shape[] args) {
        TypeElement element = (TypeElement) type.asElement();
        String name = element.getQualifiedName().toString();
        TypeMirror primitive = unboxed(type);
        if (name.equals("java.lang.String")) {
            json.field("kind", "string");
            return;
        }
        if (primitive != null) {
            json.field("kind", "jvm_boxed").key("of");
            write(json, primitive);
            return;
        }
        Project.TypeInfo info = project.type(element);
        if (info == null) {
            json.field("kind", "runtime").field("name", name);
        } else {
            json.field("kind", "named").field("name", info.name).field("file", info.unit.file());
        }
        json.key("args").open('[');
        for (int i = 0; i < type.getTypeArguments().size(); i++) {
            argument(json, type.getTypeArguments().get(i), args, i);
        }
        json.close(']');
    }

    private void argument(Json json, TypeMirror type, Shape[] args, int i) {
        if (args != null && i < args.length) {
            write(json, args[i].as(type));
        } else {
            write(json, type);
        }
    }

    /** The primitive type of a boxed one; null for any other type. */
    TypeMirror unboxed(TypeMirror type) {
        TypeElement element = Project.element(type);
        if (element == null || !element.getQualifiedName().toString().startsWith("java.lang.")) {
            return null;
        }
        try {
            return project.types.unboxedType(type);
        } catch (IllegalArgumentException e) {
            return null;
        }
    }
}
