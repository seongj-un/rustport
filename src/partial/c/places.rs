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
//! (docs/partial-c.md "bind 크레이트"). A call inside the project may hand
//! one place to both ([`Points::new`] `together`, [`Points::overlap`]).
//!
//! What a function does to what it is handed shows in its type, but for a
//! function of the project that takes a `const` off or makes an address a
//! number: [`Project`] holds the names of those.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;

use super::uses::{
    MAX_EXPR_NODES, READ_ONLY_ARGS, base_of, cast_kind, deref_base, exact_var, follows, is_pointer,
    may_store, number, opcode, stored, subscript_parts, type_of, unqualified,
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

/// Library functions that give a pointer to what is not `const` for one to
/// what is: returned, or put where `endptr` leads.
const TAKES_CONST_OFF: &[&str] = &[
    "strchr",
    "strrchr",
    "strstr",
    "strpbrk",
    "memchr",
    "bsearch",
    "strtol",
    "strtoul",
    "strtoll",
    "strtoull",
    "strtod",
    "strtof",
    "strtold",
    "strtoimax",
    "strtoumax",
];

/// Library functions that copy bytes, and which arguments they copy to and
/// from.
const COPIES: &[(&str, usize, usize)] = &[
    ("memcpy", 0, 1),
    ("memmove", 0, 1),
    ("mempcpy", 0, 1),
    ("bcopy", 1, 0),
    ("__builtin_memcpy", 0, 1),
    ("__builtin_memmove", 0, 1),
    ("__builtin___memcpy_chk", 0, 1),
    ("__builtin___memmove_chk", 0, 1),
];

/// The places one variable is followed to: past that every place may be
/// every other ([`Points`] `lost`).
const MAX_PLACES: usize = 64;

/// The functions the project defines, by name: the files, and whether it is
/// `static` there.
pub type Defined = BTreeMap<String, Vec<(String, bool)>>;

/// The functions of the project, and what those do with a pointer that
/// their types do not say ([`Hands`]).
#[derive(Debug, Default)]
pub struct Project {
    pub defined: Defined,
    /// Those that may store to what they are handed a pointer to `const`
    /// to: one that stores and takes a `const` off, itself or by a function
    /// it hands such a pointer to (`*unlocked(flag) = 1`), and those that
    /// hand one to it.
    unconst: BTreeSet<String>,
    /// Those that may give an address back as a number.
    numbers: BTreeSet<String>,
    /// One of them makes what holds a pointer pass for numbers: an address
    /// a number (`(uintptr_t)&done`), or a pointer to a struct or to a
    /// pointer one to numbers (`(const char *)&view`) or to `void`. A
    /// function of the project handed numbers may then follow a pointer.
    hides: bool,
}

impl Project {
    pub fn new(defined: Defined, hands: &BTreeMap<String, Hands>) -> Self {
        let drops = callers(hands, |_, h| h.drops, |h| &h.lends);
        let unconst = |f: &str, h: &Hands| h.stores && drops.contains(f);
        Self {
            defined,
            unconst: callers(hands, unconst, |h| &h.lends),
            numbers: callers(hands, |_, h| h.numbers, |h| &h.calls),
            hides: hands.values().any(|h| h.numbers || h.recasts),
        }
    }

    /// The call may store to what it is handed a pointer to `const` to. One
    /// that names no function may be of any of the project's.
    pub(super) fn takes_const_off(&self, call: &[Value]) -> bool {
        callee(call).map_or(!self.unconst.is_empty(), |f| self.unconst.contains(f))
    }

    /// The call may give an address it is handed back as a number.
    fn makes_numbers(&self, call: &[Value]) -> bool {
        callee(call).map_or(!self.numbers.is_empty(), |f| self.numbers.contains(f))
    }
}

/// The functions of `hands` that are `first`, and those that call one
/// (`calls`). One walk from callee to caller.
fn callers(
    hands: &BTreeMap<String, Hands>,
    first: impl Fn(&str, &Hands) -> bool,
    calls: impl Fn(&Hands) -> &BTreeSet<String>,
) -> BTreeSet<String> {
    let mut called_by: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for (name, h) in hands {
        for callee in calls(h) {
            called_by.entry(callee).or_default().push(name);
        }
    }
    let mut queue: Vec<&str> = Vec::new();
    queue.extend(hands.iter().filter(|(f, h)| first(f, h)).map(|(f, _)| &**f));
    // A call that names no function may be of any of them.
    let unnamed = if queue.is_empty() {
        Vec::new()
    } else {
        called_by.remove(UNNAMED).unwrap_or_default()
    };
    queue.extend(unnamed);
    let mut out = BTreeSet::new();
    while let Some(f) = queue.pop() {
        if out.insert(f.to_string()) {
            queue.extend(called_by.get(f).into_iter().flatten());
        }
    }
    out
}

/// The callee of a call that names no function.
const UNNAMED: &str = "";

/// What a pointer put in a member of a union may be read back as, by another
/// member.
#[derive(Debug, Clone, Copy, Default)]
pub struct Reread {
    /// One that stores where it may not.
    unconst: bool,
    /// A number.
    number: bool,
}

/// The members of unions where that is possible, by id.
pub type Unions<'a> = BTreeMap<&'a str, Reread>;

/// Adds the unions the declaration `n` makes. A member that is a struct may
/// hold all there is.
pub fn unions<'a>(n: &'a Value, out: &mut Unions<'a>) {
    let mut stack = vec![n];
    while let Some(n) = stack.pop() {
        let parts = clang::children(n);
        stack.extend(parts.iter().filter(|p| clang::kind(p) == "RecordDecl"));
        if n.get("tagUsed").and_then(Value::as_str) != Some("union") {
            continue;
        }
        let fields = || parts.iter().filter(|p| clang::kind(p) == "FieldDecl");
        let (mut constant, mut stores, mut numbers) = (false, false, false);
        for ty in fields().map(type_of) {
            let item = ty.split_once('[').map_or(ty, |(item, _)| item);
            let holds_all = !ty.contains('*') && !number(item);
            constant |= holds_all || (ty.contains('*') && !may_store(ty));
            stores |= holds_all || (ty.contains('*') && may_store(ty));
            numbers |= holds_all || holds_address(ty) || (item != ty && number(item));
        }
        let reread = Reread {
            unconst: constant && stores,
            number: numbers && (constant || stores),
        };
        let ids = fields().filter_map(|f| f.get("id").and_then(Value::as_str));
        out.extend(ids.map(|id| (id, reread)));
    }
}

/// The members the place `e` is, or is a part of (`u.c.p`: `p` and `c`), up
/// to a pointer it follows.
fn members(e: &Value) -> impl Iterator<Item = &str> {
    std::iter::successors(Some(e), |e| {
        deref_base(e)
            .or(clang::children(e).first())
            .filter(|_| !follows(e))
    })
    .take(MAX_EXPR_NODES)
    .filter_map(|e| e.get("referencedMemberDecl")?.as_str())
}

/// What one function's body does with pointers, past what its type says.
#[derive(Debug, Default)]
pub struct Hands {
    /// It makes a pointer to `const` one to what is not
    /// ([`takes_const_off`]).
    drops: bool,
    /// It stores through a pointer, or hands one to what is not `const` on.
    stores: bool,
    /// It makes an address a number.
    numbers: bool,
    /// It makes a pointer to what may hold a pointer one to numbers or to
    /// `void` ([`Project`] `hides`), not only to hand it to a library
    /// function.
    recasts: bool,
    /// The functions it calls, and those among them it hands a pointer to
    /// `const` ([`UNNAMED`] for a call that names none).
    calls: BTreeSet<String>,
    lends: BTreeSet<String>,
}

impl Hands {
    /// Reads one definition, and adds what it does (two files may define
    /// functions of one name). Every node of it is read once, in its order.
    /// `outside` are the unions its file declares.
    pub fn read(&mut self, function: &Value, defined: &Defined, outside: &Unions) {
        let mut own = Unions::new();
        // (node, an argument of a library function)
        let mut stack = vec![(function, false)];
        while let Some((n, to_library)) = stack.pop() {
            let children = clang::children(n);
            let place = children.first();
            let mut library = false;
            match clang::kind(n) {
                "ImplicitCastExpr" | "CStyleCastExpr" => {
                    let (from, to) = (place.map_or("", type_of), type_of(n));
                    let number = cast_kind(n) == "PointerToIntegral";
                    self.numbers |= number;
                    self.recasts |= !to_library && to_pointers(from) && passes_for_numbers(to);
                    self.drops |= takes_const_off(from, to) || (number && !may_store(from));
                }
                "UnaryOperator" if matches!(opcode(n), "++" | "--") => {
                    self.stores |= place.is_some_and(|p| follows(base_of(p)));
                }
                "BinaryOperator" if opcode(n) == "=" => {
                    self.stores |= place.is_some_and(|p| follows(base_of(p)));
                    for id in place.into_iter().flat_map(members) {
                        self.put_in(own.get(id).or(outside.get(id)), type_of(n));
                    }
                }
                "InitListExpr" => {
                    let id = n.get("field").and_then(|f| f.get("id")?.as_str());
                    let member = id.and_then(|id| own.get(id).or(outside.get(id)));
                    self.put_in(member, place.map_or("", type_of));
                }
                "RecordDecl" => unions(n, &mut own),
                // Whoever calls it may have handed a pointer to `const`.
                "VAArgExpr" => self.drops |= is_pointer(n) && may_store(type_of(n)),
                "CompoundAssignOperator" => {
                    self.stores |= place.is_some_and(|p| follows(base_of(p)));
                }
                "CallExpr" => {
                    let name = callee(children).unwrap_or(UNNAMED);
                    library = name != UNNAMED && !defined.contains_key(name);
                    self.calls.insert(name.to_string());
                    let args = children.iter().skip(1);
                    let mut lends = false;
                    for arg in args {
                        let stores = may_store(type_of(arg));
                        self.stores |= stores;
                        lends |= !stores && is_pointer(arg);
                    }
                    if library && let Some((_, to, from)) = COPIES.iter().find(|c| c.0 == name) {
                        let ty = |at: usize| children.get(at + 1).map_or("", handed_type);
                        self.copies(at_last(ty(*from)), ty(*to));
                    }
                    if lends {
                        self.lends.insert(name.to_string());
                        self.drops |= TAKES_CONST_OFF.contains(&name);
                    }
                }
                _ => {}
            }
            stack.extend(children.iter().rev().map(|c| (c, library)));
        }
    }

    /// A value of type `ty` is put in a `member` of a union.
    fn put_in(&mut self, member: Option<&Reread>, ty: &str) {
        if let Some(member) = member.filter(|_| !number(ty)) {
            let stores = ty.contains('*') && may_store(ty);
            self.numbers |= member.number;
            self.drops |= !stores && (member.unconst || member.number);
        }
    }

    /// Values of type `ty` are copied, byte for byte, to where a pointer of
    /// type `to` leads: pointers become what is read there.
    fn copies(&mut self, ty: &str, to: &str) {
        if ty.contains('*') {
            let number = passes_for_numbers(to);
            self.numbers |= number;
            self.drops |= takes_const_off(ty, at_last(to)) || (number && !may_store(ty));
        }
    }
}

/// A pointer of type `to` made of one of type `from` may store where that
/// one may not: a level that is `const` in `from` is not in `to`. A pointer
/// to a function stores nothing.
fn takes_const_off(from: &str, to: &str) -> bool {
    if [from, to].iter().any(|ty| ty.contains(")(")) {
        return false;
    }
    let levels = |ty: &str| -> Vec<bool> {
        let to = ty.rsplit_once('*').map_or("", |(to, _)| to);
        let constant = |level: &str| level.split_whitespace().any(|w| w == "const");
        to.split('*').map(constant).collect()
    };
    if !from.contains('*') || !to.contains('*') {
        return false;
    }
    let (from, to) = (levels(from), levels(to));
    if from.len() == to.len() {
        from.iter().zip(&to).any(|(from, to)| *from && !to)
    } else {
        from.contains(&true) && to.contains(&false)
    }
}

/// A number of a type that can hold an address.
fn holds_address(ty: &str) -> bool {
    matches!(
        unqualified(ty).as_str(),
        "long"
            | "unsigned long"
            | "long long"
            | "unsigned long long"
            | "__int128"
            | "unsigned __int128"
    )
}

/// What the pointer type `ty` leads to at its last `*`.
fn at_last(ty: &str) -> &str {
    ty.rsplit_once('*').map_or("", |(to, _)| to)
}

/// A pointer to what may hold a pointer, and says so.
fn to_pointers(ty: &str) -> bool {
    ty.contains('*') && !passes_for_numbers(ty)
}

/// A pointer to numbers, or to `void`.
fn passes_for_numbers(ty: &str) -> bool {
    to_number(ty) || (ty.contains('*') && unqualified(at_last(ty)) == "void")
}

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
pub(super) fn library<'a>(call: &'a [Value], project: Option<&Project>) -> Option<&'a str> {
    callee(call).filter(|name| !project.is_some_and(|p| p.defined.contains_key(*name)))
}

/// The arguments of a call a library function only reads
/// ([`READ_ONLY_ARGS`]).
fn only_read(call: &[Value], project: Option<&Project>) -> &'static [usize] {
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
    ty.contains('*') && number(at_last(ty))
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
    /// A number that can hold an address is handed over, or a pointer to
    /// numbers: `within` in a project where such may lead to a pointer
    /// ([`Project`] `hides`).
    pub numbers: bool,
    /// The pointer and the index of an item by two variables (`to[i]`).
    pub item: Option<(&'a str, &'a str)>,
}

impl<'a> Way<'a> {
    /// The place `e` that follows a pointer ([`follows`]). `own_bool`: the
    /// file has a `bool` of its own ([`super::uses::own_bool`]).
    pub fn to(e: &'a Value, own_bool: bool) -> Self {
        let item =
            subscript_parts(e).and_then(|(p, index)| stored(p).zip(exact_var(index, own_bool)));
        Self {
            pointer: deref_base(e),
            within: false,
            numbers: false,
            item,
        }
    }

    /// What a function reaches by an argument: with `stores`, what it may
    /// store to, `unconst` when a `const` does not keep it from that
    /// ([`Project::takes_const_off`]). None for a number that holds no
    /// address.
    fn by(arg: &'a Value, stores: bool, unconst: bool) -> Option<Self> {
        let (within, numbers) = if is_pointer(arg) {
            let numbers = to_number(handed_type(arg));
            (!numbers, numbers)
        } else {
            let ty = type_of(arg);
            (!number(ty), holds_address(ty))
        };
        let reached = |a: &&Value| !stores || unconst || may_store(type_of(a));
        let pointer = Some(arg).filter(|a| is_pointer(a) && reached(a));
        (within || numbers || pointer.is_some()).then_some(Self {
            pointer,
            within,
            numbers,
            item: None,
        })
    }

    /// What a call reaches by all of them ([`Self::by`]).
    pub fn by_call(
        n: &'a Value,
        stores: bool,
        project: Option<&'a Project>,
    ) -> impl Iterator<Item = Self> + 'a {
        let children = clang::children(n);
        let call = clang::kind(n) == "CallExpr";
        let skip = if stores && call {
            only_read(children, project)
        } else {
            &[]
        };
        let unconst = call && project.is_some_and(|p| p.takes_const_off(children));
        let args = children.iter().skip(usize::from(call)).enumerate();
        args.filter(move |(k, _)| !skip.contains(k))
            .filter_map(move |(_, arg)| Self::by(arg, stores, unconst))
    }
}

/// The ways `e` reads by; None past [`MAX_EXPR_NODES`] nodes.
pub(super) fn reads<'a>(
    e: &'a Value,
    project: Option<&'a Project>,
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
fn returned<'a>(n: &'a Value, project: Option<&Project>) -> Place<'a> {
    let children = clang::children(n);
    let numbers = children.iter().skip(1).all(|a| number(type_of(a)));
    library(children, project)
        .filter(|_| numbers)
        .map_or(Place::Elsewhere, Place::Library)
}

/// What a pointer read where the pointer `from` leads to leads to itself:
/// more of the library's memory when a library function returned `from`
/// (`isalpha(c)` is a macro reading `(*__ctype_b_loc())[c]`).
fn found_in<'a>(mut from: &'a Value, project: Option<&Project>) -> Place<'a> {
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
pub(super) fn aims<'a>(e: &'a Value, project: Option<&Project>) -> Option<Vec<Aim<'a>>> {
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
/// the candidates for another reason (`state`); one that makes an address a
/// number ([`Project`]) may return that, or put it where a number is.
pub(super) fn kept<'a>(n: &'a Value, project: Option<&Project>) -> Vec<&'a Value> {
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
            let unconst = project.is_some_and(|p| p.takes_const_off(children));
            let makes_numbers = project.is_some_and(|p| p.makes_numbers(children));
            let address = |ty: &str| makes_numbers && holds_address(ty);
            let holds = |a: &Value| {
                let ty = handed_type(a);
                (unconst || may_store(ty)) && (!to_number(ty) || address(at_last(ty)))
            };
            let ty = type_of(n);
            let back = ty != "void" && (!number(ty) || address(ty));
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
    /// [`kept`] found. `together`: all that the parameters came with may be
    /// one place, as in a call that hands one address to two of them. One
    /// walk along what the variables were bound to, each passing on every
    /// place once.
    pub fn new(
        given: impl Iterator<Item = &'a str>,
        own: &BTreeSet<&'a str>,
        open: &BTreeSet<&'a str>,
        binds: &[Bind<'a>],
        kept: &[Option<Vec<Aim<'a>>>],
        together: bool,
    ) -> Self {
        let mut points = Self::default();
        let came = |p| Place::Given(if together { "" } else { p });
        let mut queue: Vec<(&'a str, Place<'a>)> = given.map(|p| (p, came(p))).collect();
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
    pub fn ends(&self, way: &Way<'a>, project: Option<&Project>) -> Option<BTreeSet<Place<'a>>> {
        let mut out = match way.pointer {
            Some(pointer) => self.places(&aims(pointer, project)?),
            None => BTreeSet::new(),
        };
        if way.within || (way.numbers && project.is_some_and(|p| p.hides)) {
            out.insert(Place::Within);
        }
        Some(out)
    }

    /// Whether two of the pointers a call hands over may lead to one place,
    /// and the function store there by one of them: what is only read is the
    /// same through both. What pointers found behind them lead to is for the
    /// function's own body, which takes them to lead anywhere. One walk over
    /// the places of each.
    pub fn overlap(&self, call: &'a [Value], project: Option<&'a Project>) -> bool {
        let unconst = project.is_some_and(|p| p.takes_const_off(call));
        // How many of them lead to a place, and whether one stores by it.
        let mut seen: BTreeMap<Place<'a>, (usize, bool)> = BTreeMap::new();
        // The same for all places a pointer from anywhere may lead to, and
        // for such a pointer.
        let (mut reached, mut anywhere) = ((0, false), (0, false));
        let meet = |at: &mut (usize, bool), stores: bool| {
            at.0 += 1;
            at.1 |= stores;
        };
        let pointers = call.iter().skip(1).filter(|a| is_pointer(a));
        for arg in pointers.clone() {
            let stores = unconst || may_store(type_of(arg));
            let Some(aims) = aims(arg, project) else {
                return true;
            };
            let ends = self.places(&aims);
            if ends.contains(&Place::Elsewhere) {
                meet(&mut anywhere, stores);
            }
            let given = |p: &Place| matches!(p, Place::Given(_)) || self.is_kept(*p);
            if ends.iter().any(given) {
                meet(&mut reached, stores);
            }
            for end in ends {
                meet(seen.entry(end).or_default(), stores);
            }
        }
        let both = anywhere.0 > 0 && reached.0 > 0 && (anywhere.1 || reached.1);
        let twice = seen.values().any(|(count, stores)| *count > 1 && *stores);
        pointers.count() > 1 && (self.lost || both || twice)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pointer_that_may_store_where_the_other_may_not_lost_a_const() {
        for (from, to) in [
            ("const int *", "int *"),
            ("const int *", "void *"),
            ("const char *const", "char *"),
            ("const char *const *", "const char **"),
            ("char *const *", "char **"),
            ("const char **", "char *"),
        ] {
            assert!(takes_const_off(from, to), "{from} to {to}");
        }
        for (from, to) in [
            ("int *", "const int *"),
            ("const int *", "const void *"),
            // Its own `const` is the variable's, not of what it leads to.
            ("int *const", "int *"),
            ("char **", "const char *const *"),
            ("const int *", "unsigned long"),
            ("int (*)(const char *)", "int (*)(char *)"),
        ] {
            assert!(!takes_const_off(from, to), "{from} to {to}");
        }
    }

    #[test]
    fn what_a_function_calls_makes_it_what_they_are() {
        let hands = |drops: bool, calls: &[&str]| {
            let calls: BTreeSet<String> = calls.iter().map(|c| c.to_string()).collect();
            Hands {
                drops,
                stores: true,
                lends: calls.clone(),
                calls,
                ..Hands::default()
            }
        };
        let project = |all: &[(&str, Hands)]| {
            let mut by_name = BTreeMap::new();
            for (name, h) in all {
                let h = hands(h.drops, &h.calls.iter().map(|c| &**c).collect::<Vec<_>>());
                by_name.insert(name.to_string(), h);
            }
            Project::new(Defined::new(), &by_name).unconst
        };
        let set = |names: &[&str]| names.iter().map(|n| n.to_string()).collect::<BTreeSet<_>>();
        // From callee to caller, through a cycle, and to no callee.
        assert_eq!(
            project(&[
                ("last", hands(true, &["below"])),
                ("mid", hands(false, &["last", "first"])),
                ("first", hands(false, &["mid"])),
                ("below", hands(false, &[])),
            ]),
            set(&["first", "last", "mid"])
        );
        // A call that names no function may be of one that does it, where
        // there is one.
        let by_pointer = || ("any", hands(false, &[UNNAMED]));
        assert_eq!(project(&[by_pointer()]), set(&[]));
        assert_eq!(
            project(&[by_pointer(), ("last", hands(true, &[]))]),
            set(&["any", "last"])
        );
    }
}
