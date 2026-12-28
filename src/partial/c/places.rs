//! Where the pointers of a C function may lead, as far as its own body
//! shows. [`crate::partial::c::uses`] asks when a loop stores through one
//! pointer and a condition in it reads through another: whether the two may
//! be one place ([`Stores::reach`]).
//!
//! Only what is made here is known: the address of a variable, what a
//! parameter came with, what `malloc` returned, and a pointer variable
//! given nothing but these. A pointer read from memory or from a global, or
//! returned by a function, may lead anywhere ([`Place::Elsewhere`]) but to
//! a place this function made and handed to nothing it does not follow
//! ([`kept`]). The order of statements is not looked at. Two parameters are
//! two places: the bind refuses a call whose buffers overlap
//! (docs/partial-c.md "bind 크레이트").

use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;

use super::uses::{
    Defined, MAX_EXPR_NODES, READ_ONLY_ARGS, cast_kind, deref_base, exact_var, follows, is_pointer,
    may_store, number, opcode, stored, subscript_parts, type_of,
};
use crate::frontend_c::clang;

/// Library functions that return memory no other pointer leads to
/// (`realloc` that, or what it was handed).
const MAKES: &[&str] = &[
    "malloc",
    "calloc",
    "realloc",
    "reallocarray",
    "aligned_alloc",
    "strdup",
    "strndup",
    "alloca",
    "__builtin_alloca",
];

/// Library functions that return their first argument, or a pointer into
/// the same memory, and put no pointer they are handed anywhere.
const RETURNS_FIRST: &[&str] = &[
    "realloc",
    "reallocarray",
    "memcpy",
    "memmove",
    "memset",
    "strcpy",
    "stpcpy",
    "strncpy",
    "strcat",
    "strncat",
    "strchr",
    "strrchr",
    "strstr",
    "strpbrk",
    "memchr",
    "__builtin_memcpy",
    "__builtin_memmove",
    "__builtin_memset",
    "__builtin___memcpy_chk",
    "__builtin___memmove_chk",
    "__builtin___memset_chk",
];

/// The places one variable is followed to: past that every place may be
/// every other ([`Points`] `lost`).
const MAX_PLACES: usize = 64;

/// What a pointer leads to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Place<'a> {
    /// A variable or a part of it (its id).
    Var(&'a str),
    /// What a parameter came with (the parameter's id).
    Given(&'a str),
    /// What an expression makes: `malloc(n)`, `(int){0}` (its node).
    Made(*const Value),
    /// What a library function handed no pointer returns one to
    /// (`__ctype_b_loc()`): the library's own memory.
    Library(&'a str),
    /// What the pointers in a struct handed to a function lead to: a place
    /// only when this function let its address out.
    Within,
    /// Anything a pointer from outside this function's variables may lead
    /// to.
    Elsewhere,
}

/// What a pointer expression is made of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Aim<'a> {
    At(Place<'a>),
    /// Wherever the pointer variable leads.
    Held(&'a str),
}

/// What a store writes to, or `&` takes the address of.
#[derive(Debug, Clone, Copy)]
pub(super) enum Target<'a> {
    /// A variable or a part of it.
    Of(&'a str),
    /// What this pointer leads to.
    Through(&'a Value),
    /// No variable: a function, a literal, a value that has no name
    /// (`(struct span){0}`, `made().name`).
    Nameless(&'a Value),
    /// An expression that stands for a variable in a way not read here
    /// (`_Generic(0, int: done)`, `__builtin_choose_expr(1, done, k)`,
    /// `__real__ done`).
    Unseen,
}

/// The [`Target`] of the lvalue `e`. Only the ways known to lead from a
/// part to its whole are followed.
pub(super) fn target(mut e: &Value) -> Target<'_> {
    for _ in 0..MAX_EXPR_NODES {
        if follows(e) {
            return deref_base(e).map_or(Target::Unseen, Target::Through);
        }
        let part = match clang::kind(e) {
            "DeclRefExpr" => return stored(e).map_or(Target::Nameless(e), Target::Of),
            "ParenExpr" | "MemberExpr" | "ArraySubscriptExpr" | "ImplicitCastExpr" => true,
            "UnaryOperator" => opcode(e) == "*",
            "CompoundLiteralExpr" | "StringLiteral" | "PredefinedExpr" => {
                return Target::Nameless(e);
            }
            _ => false,
        };
        if !part {
            let named = e.get("valueCategory").and_then(Value::as_str) == Some("lvalue");
            return if named {
                Target::Unseen
            } else {
                Target::Nameless(e)
            };
        }
        match deref_base(e).or(clang::children(e).first()) {
            Some(whole) => e = whole,
            None => break,
        }
    }
    Target::Unseen
}

/// The function a call names, when it names one.
pub(super) fn callee(call: &[Value]) -> Option<&str> {
    let mut e = call.first()?;
    while matches!(clang::kind(e), "ParenExpr" | "ImplicitCastExpr") {
        e = clang::children(e).first()?;
    }
    e.get("referencedDecl")
        .filter(|t| clang::kind(t) == "FunctionDecl")?
        .get("name")?
        .as_str()
}

/// The library function a call names: one the project does not define.
pub(super) fn library<'a>(call: &'a [Value], project: Option<&Defined>) -> Option<&'a str> {
    callee(call).filter(|name| !project.is_some_and(|p| p.contains_key(*name)))
}

/// The arguments of a call a library function only reads
/// ([`READ_ONLY_ARGS`]).
fn only_read(call: &[Value], project: Option<&Defined>) -> &'static [usize] {
    library(call, project)
        .and_then(|name| READ_ONLY_ARGS.iter().find(|(f, _)| *f == name))
        .map_or(&[], |(_, at)| *at)
}

/// The type of an argument before the call made it a `void *` or added a
/// `const`.
fn handed_type(mut arg: &Value) -> &str {
    for _ in 0..MAX_EXPR_NODES {
        let same = clang::kind(arg) == "ParenExpr" || matches!(cast_kind(arg), "BitCast" | "NoOp");
        match clang::children(arg).first() {
            Some(inner) if same => arg = inner,
            _ => break,
        }
    }
    type_of(arg)
}

/// A pointer to a number at the last `*` (`const int *`, not `char **`,
/// `struct s *` or `void *`): no pointer is found where it leads.
fn to_number(ty: &str) -> bool {
    ty.rsplit_once('*').is_some_and(|(to, _)| number(to))
}

/// A way to what lies behind a pointer: read by a condition or stored to by
/// a loop.
#[derive(Debug, Clone, Copy)]
pub(super) struct Way<'a> {
    /// The pointer; None when it is in a struct handed over whole, or when
    /// what it leads to itself is not touched.
    pub pointer: Option<&'a Value>,
    /// And what the pointers found there lead to.
    pub within: bool,
    /// The pointer and the index of an item by two variables (`to[i]`).
    pub item: Option<(&'a str, &'a str)>,
}

impl<'a> Way<'a> {
    /// The place `e` that follows a pointer ([`follows`]). `own_bool`: the
    /// file has a `bool` of its own ([`super::uses::makes_bool`]).
    pub fn to(e: &'a Value, own_bool: bool) -> Self {
        let item =
            subscript_parts(e).and_then(|(p, index)| stored(p).zip(exact_var(index, own_bool)));
        Self {
            pointer: deref_base(e),
            within: false,
            item,
        }
    }

    /// What a function reaches by an argument: with `stores`, what it may
    /// store to. None for a number.
    fn by(arg: &'a Value, stores: bool) -> Option<Self> {
        let within = if is_pointer(arg) {
            !to_number(handed_type(arg))
        } else {
            !number(type_of(arg))
        };
        let pointer = Some(arg).filter(|a| is_pointer(a) && (!stores || may_store(type_of(a))));
        (within || pointer.is_some()).then_some(Self {
            pointer,
            within,
            item: None,
        })
    }

    /// What a call reaches by all of them ([`Self::by`]).
    pub fn by_call(
        n: &'a Value,
        stores: bool,
        project: Option<&'a Defined>,
    ) -> impl Iterator<Item = Self> + 'a {
        let children = clang::children(n);
        let call = clang::kind(n) == "CallExpr";
        let skip = if stores && call {
            only_read(children, project)
        } else {
            &[]
        };
        let args = children.iter().skip(usize::from(call)).enumerate();
        args.filter(move |(k, _)| !skip.contains(k))
            .filter_map(move |(_, arg)| Self::by(arg, stores))
    }
}

/// The ways `e` reads by; None past [`MAX_EXPR_NODES`] nodes.
pub(super) fn reads<'a>(
    e: &'a Value,
    project: Option<&'a Defined>,
    own_bool: bool,
) -> Option<Vec<Way<'a>>> {
    let mut out = Vec::new();
    let mut stack = vec![e];
    let mut nodes = 0usize;
    while let Some(n) = stack.pop() {
        nodes += 1;
        if nodes > MAX_EXPR_NODES {
            return None;
        }
        if follows(n) {
            out.push(Way::to(n, own_bool));
        } else if matches!(clang::kind(n), "CallExpr" | "AtomicExpr") {
            out.extend(Way::by_call(n, false, project));
        }
        stack.extend(clang::children(n));
    }
    Some(out)
}

/// What a pointer returned by the call `n` leads to, when it is no pointer
/// the call was handed: the library's own memory when a library function
/// was handed numbers only (`__ctype_b_loc()`).
fn returned<'a>(n: &'a Value, project: Option<&Defined>) -> Place<'a> {
    let children = clang::children(n);
    let numbers = children.iter().skip(1).all(|a| number(type_of(a)));
    library(children, project)
        .filter(|_| numbers)
        .map_or(Place::Elsewhere, Place::Library)
}

/// What a pointer read where the pointer `from` leads to leads to itself:
/// more of the library's memory when a library function returned `from`
/// (`isalpha(c)` is a macro reading `(*__ctype_b_loc())[c]`).
fn found_in<'a>(mut from: &'a Value, project: Option<&Defined>) -> Place<'a> {
    while let ("ParenExpr", Some(inner)) = (clang::kind(from), clang::children(from).first()) {
        from = inner;
    }
    if clang::kind(from) == "CallExpr" {
        returned(from, project)
    } else {
        Place::Elsewhere
    }
}

/// What the pointer `e` is made of; None when a part of it is not read here
/// (`_Generic`) or past [`MAX_EXPR_NODES`] nodes: it may then lead to any
/// place.
pub(super) fn aims<'a>(e: &'a Value, project: Option<&Defined>) -> Option<Vec<Aim<'a>>> {
    let mut out = Vec::new();
    let mut stack = vec![e];
    let mut nodes = 0usize;
    while let Some(n) = stack.pop() {
        nodes += 1;
        if nodes > MAX_EXPR_NODES {
            return None;
        }
        let children = clang::children(n);
        // The value a variable holds, or one found in memory.
        let value = || {
            let of = children.first()?;
            match (stored(of), target(of)) {
                (Some(v), _) => Some(Aim::Held(v)),
                (None, Target::Through(from)) => Some(Aim::At(found_in(from, project))),
                (None, Target::Unseen) => None,
                (None, _) => Some(Aim::At(Place::Elsewhere)),
            }
        };
        let mut address = None;
        match clang::kind(n) {
            "ParenExpr" | "OpaqueValueExpr" | "ConstantExpr" => stack.extend(children.first()),
            "ImplicitCastExpr" | "CStyleCastExpr" => match cast_kind(n) {
                "LValueToRValue" => out.push(value()?),
                "NoOp" | "BitCast" => stack.extend(children.first()),
                "NullToPointer" => {}
                "ArrayToPointerDecay" | "FunctionToPointerDecay" | "BuiltinFnToFnPtr" => {
                    address = children.first();
                }
                "IntegralToPointer" => out.push(Aim::At(Place::Elsewhere)),
                _ => return None,
            },
            "UnaryOperator" => match opcode(n) {
                "&" => address = children.first(),
                "++" | "--" => out.push(value()?),
                "__extension__" => stack.extend(children.first()),
                _ => return None,
            },
            "CompoundAssignOperator" => out.push(value()?),
            "BinaryOperator" => match opcode(n) {
                "+" | "-" => stack.extend(children.iter().filter(|c| is_pointer(c))),
                "," | "=" => stack.extend(children.get(1)),
                _ => return None,
            },
            "ConditionalOperator" | "BinaryConditionalOperator" => {
                stack.extend(children.iter().skip(1));
            }
            "CallExpr" => {
                let name = library(children, project);
                let makes = name.is_some_and(|f| MAKES.contains(&f));
                let returns = name.is_some_and(|f| RETURNS_FIRST.contains(&f));
                if makes {
                    out.push(Aim::At(Place::Made(std::ptr::from_ref(n))));
                }
                if returns {
                    stack.extend(children.get(1));
                }
                if !makes && !returns {
                    out.push(Aim::At(returned(n, project)));
                }
            }
            // The value of its last statement.
            "StmtExpr" => {
                let last = children
                    .first()
                    .and_then(|block| clang::children(block).last());
                stack.push(last.filter(|e| is_pointer(e))?);
            }
            // The pointers they are made of are [`kept`].
            "InitListExpr" | "AtomicExpr" | "VAArgExpr" => out.push(Aim::At(Place::Elsewhere)),
            // What an initializer leaves out is null.
            "ImplicitValueInitExpr" => {}
            _ => return None,
        }
        if let Some(of) = address {
            match target(of) {
                Target::Of(v) => out.push(Aim::At(Place::Var(v))),
                Target::Through(p) => stack.push(p),
                // Nothing stores to a function or to the text of a string.
                Target::Nameless(of)
                    if matches!(
                        clang::kind(of),
                        "StringLiteral" | "PredefinedExpr" | "DeclRefExpr"
                    ) => {}
                Target::Nameless(of) => out.push(Aim::At(Place::Made(std::ptr::from_ref(of)))),
                Target::Unseen => return None,
            }
        }
    }
    Some(out)
}

/// The pointers `n` puts where this function does not follow them: in
/// memory, in an integer, or in the hands of a function that may give them
/// back or put them where one of them leads (`list_init(&head)` in `head`
/// itself). A pointer read from anywhere may then lead to the same places.
/// A function that returns a number and is handed no way to a place that
/// can hold a pointer can only put one in a global, which takes it out of
/// the candidates for another reason (`state`).
pub(super) fn kept<'a>(n: &'a Value, project: Option<&Defined>) -> Vec<&'a Value> {
    let children = clang::children(n);
    let pointers =
        |of: &'a [Value]| -> Vec<&'a Value> { of.iter().filter(|c| is_pointer(c)).collect() };
    match clang::kind(n) {
        "InitListExpr" | "AtomicExpr" => pointers(children),
        "BinaryOperator"
            if opcode(n) == "=" && children.first().is_some_and(|to| stored(to).is_none()) =>
        {
            pointers(&children[1..])
        }
        "ImplicitCastExpr" | "CStyleCastExpr" if cast_kind(n) == "PointerToIntegral" => {
            pointers(children)
        }
        "CallExpr" => {
            let known = |f: &str| MAKES.contains(&f) || RETURNS_FIRST.contains(&f);
            if library(children, project).is_some_and(known) {
                return Vec::new();
            }
            let args = children.get(1..).unwrap_or_default();
            let holds = |a: &Value| {
                let ty = handed_type(a);
                may_store(ty) && !to_number(ty)
            };
            let ty = type_of(n);
            let back = ty != "void" && !number(ty);
            if !back && !args.iter().any(holds) {
                return Vec::new();
            }
            let skip = only_read(children, project);
            let args = args.iter().enumerate();
            args.filter(|(k, a)| is_pointer(a) && !skip.contains(k))
                .map(|(_, a)| a)
                .collect()
        }
        _ => Vec::new(),
    }
}

/// Where the pointer variables of a function lead, the order of its
/// statements not looked at.
#[derive(Default)]
pub(super) struct Points<'a> {
    leads: BTreeMap<&'a str, BTreeSet<Place<'a>>>,
    /// The places whose address went where it is not followed ([`kept`]).
    kept: BTreeSet<Place<'a>>,
    /// A pointer was not read, or leads to too many places: any two may be
    /// one.
    lost: bool,
}

/// What was bound to a pointer variable ([`aims`]).
pub(super) type Bind<'a> = (&'a str, Option<Vec<Aim<'a>>>);

impl<'a> Points<'a> {
    /// `given` are the pointer parameters, `own` the parameters and the
    /// automatic locals, `open` the variables whose address is taken (a
    /// pointer among them may be given anything unseen), `kept` what
    /// [`kept`] found. One walk along what the variables were bound to, each
    /// passing on every place once.
    pub fn new(
        given: impl Iterator<Item = &'a str>,
        own: &BTreeSet<&'a str>,
        open: &BTreeSet<&'a str>,
        binds: &[Bind<'a>],
        kept: &[Option<Vec<Aim<'a>>>],
    ) -> Self {
        let mut points = Self::default();
        let mut queue: Vec<(&'a str, Place<'a>)> = given.map(|p| (p, Place::Given(p))).collect();
        queue.extend(open.iter().map(|v| (*v, Place::Elsewhere)));
        // A variable and those bound to it.
        let mut hands: BTreeMap<&str, Vec<&'a str>> = BTreeMap::new();
        for (v, aims) in binds {
            if !own.contains(v) {
                queue.push((v, Place::Elsewhere));
                continue;
            }
            for aim in aims.iter().flatten() {
                match aim {
                    Aim::At(place) => queue.push((v, *place)),
                    Aim::Held(from) if own.contains(from) => {
                        hands.entry(from).or_default().push(v);
                    }
                    Aim::Held(_) => queue.push((v, Place::Elsewhere)),
                }
            }
        }
        while let Some((v, place)) = queue.pop() {
            let places = points.leads.entry(v).or_default();
            if places.contains(&place) {
                continue;
            }
            if places.len() == MAX_PLACES {
                points.lost = true;
                return points;
            }
            places.insert(place);
            queue.extend(hands.get(v).into_iter().flatten().map(|to| (*to, place)));
        }
        points.lost = binds
            .iter()
            .map(|(_, a)| a)
            .chain(kept)
            .any(Option::is_none);
        // A global may hand on what it is given, and so may what the address
        // of a pointer was given to.
        let globals = binds.iter().filter(|(v, _)| !own.contains(v));
        let out: Vec<Place<'a>> = globals
            .map(|(_, a)| a)
            .chain(kept)
            .flatten()
            .flat_map(|aims| points.places(aims))
            .chain(
                open.iter()
                    .filter_map(|v| points.leads.get(v))
                    .flatten()
                    .copied(),
            )
            .filter(|place| !matches!(place, Place::Elsewhere | Place::Within))
            .collect();
        points.kept.extend(out);
        points
    }

    /// The places a pointer made of `aims` leads to. A variable nothing
    /// here is bound to is a global, or holds nothing yet.
    fn places(&self, aims: &[Aim<'a>]) -> BTreeSet<Place<'a>> {
        let mut out = BTreeSet::new();
        for aim in aims {
            match aim {
                Aim::At(place) => {
                    out.insert(*place);
                }
                Aim::Held(v) => match self.leads.get(v) {
                    Some(places) => out.extend(places),
                    None => {
                        out.insert(Place::Elsewhere);
                    }
                },
            }
        }
        out
    }

    /// The places at the end of `way`; None when a part of it is not read.
    pub fn ends(&self, way: &Way<'a>, project: Option<&Defined>) -> Option<BTreeSet<Place<'a>>> {
        let mut out = match way.pointer {
            Some(pointer) => self.places(&aims(pointer, project)?),
            None => BTreeSet::new(),
        };
        if way.within {
            out.insert(Place::Within);
        }
        Some(out)
    }

    /// Whether a pointer to `place` went where it is not followed.
    fn is_kept(&self, place: Place<'a>) -> bool {
        self.kept.contains(&place)
    }
}

/// The pointer variables a loop stores through to their item at its index
/// (`out[i] = c`); None among them for a store in any other way.
type By<'a> = BTreeSet<Option<&'a str>>;

/// The places a loop may store to. Each answer is a few lookups, however
/// many the loop has.
#[derive(Default)]
pub(super) struct Stores<'a> {
    at: BTreeMap<Place<'a>, By<'a>>,
    /// Those to a [`Place::Given`], to one that is [`kept`], and to any.
    given: By<'a>,
    kept: By<'a>,
    all: By<'a>,
}

impl<'a> Stores<'a> {
    /// The loop stores to `place` through `by`.
    pub fn add(&mut self, points: &Points<'a>, place: Place<'a>, by: Option<&'a str>) {
        self.at.entry(place).or_default().insert(by);
        self.all.insert(by);
        if matches!(place, Place::Given(_)) {
            self.given.insert(by);
        }
        if points.is_kept(place) {
            self.kept.insert(by);
        }
    }

    pub fn is_empty(&self) -> bool {
        self.all.is_empty()
    }

    /// The loop may store to `place`, in another way than to the item at
    /// its index of the pointer variable `but`: this one place, or one that
    /// may be the same. A pointer from anywhere may lead to what came with
    /// a parameter and to what is [`kept`]; so may one in a struct handed
    /// over, but to a parameter's only when that is kept.
    pub fn reach(&self, points: &Points<'a>, place: Place<'a>, but: Option<&'a str>) -> bool {
        use Place::{Elsewhere, Given, Within};
        let other = |by: &By<'a>| by.iter().any(|by| by.is_none() || *by != but);
        let to = |place| self.at.get(&place).is_some_and(other);
        if points.lost {
            return other(&self.all);
        }
        match place {
            Elsewhere => to(Elsewhere) || to(Within) || other(&self.given) || other(&self.kept),
            // Two structs lead to one place by a pointer put in both.
            Within => to(Elsewhere) || other(&self.kept) || (!points.kept.is_empty() && to(Within)),
            _ => {
                let kept = points.is_kept(place);
                to(place)
                    || ((kept || matches!(place, Given(_))) && to(Elsewhere))
                    || (kept && to(Within))
            }
        }
    }
}
