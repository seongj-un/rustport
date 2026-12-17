//! How a C function uses its pointer parameters (docs/partial-c.md "경계"),
//! read in the same walk as the rest of the facts ([`Uses::visit`] per
//! node). The bind trusts three things a parameter's type does not say:
//!
//! - **string**: a byte pointer without a length is read up to its NUL.
//!   That holds only when the body treats it as a string: compares what
//!   it points to with zero, tests it as a loop or `if` condition, or hands
//!   it to a library function the C standard says reads a string
//!   (`strlen`, `strcmp`, `strtol`). A fixed-size block (`load_be32(const
//!   uint8_t *p)`) has no NUL, so reading up to one runs past the buffer.
//! - **length**: the parameter after a pointer counts its items. A name
//!   (`nbits`, `nrounds`, `size`) says nothing of the unit, and a slice
//!   longer than the C buffer lets the bind's copies and a wrong core
//!   reach past it. The body must use the parameter as one: the bound a
//!   subscript's index is compared with (`i < n` beside `p[i]`), the end
//!   of the buffer (`p + n`), the byte count of `memcpy`/`memset` and the
//!   like (an item count times the item's `sizeof` for wider items), or
//!   handed on with the pointer to a project function whose pair is a
//!   length ([`Uses::finish`] gives these; [`crate::partial::c::facts`]
//!   follows them across functions).
//! - **reads_through**: the body reads what a pointer it may write points
//!   to (a value read, a compound assignment, `++`/`--`). The core gets
//!   such a buffer as `MaybeUninit` and cannot read what the caller put
//!   there.
//!
//! Locals bound to a parameter (`const char *p = line`, `size_t room =
//! dst_size`) stand for it. Each expression is read with an explicit stack
//! up to [`MAX_EXPR_NODES`] nodes; past that a string or a length has no
//! evidence, and a read counts for every pointer (failing closed).

use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;

use crate::frontend_c::clang;

/// Library functions that read the argument at each index as a
/// NUL-terminated string (where the C standard calls it a string).
pub const STRING_ARGS: &[(&str, &[usize])] = &[
    ("strlen", &[0]),
    ("strcmp", &[0, 1]),
    ("strcoll", &[0, 1]),
    ("strcasecmp", &[0, 1]),
    ("strcpy", &[1]),
    ("stpcpy", &[1]),
    ("strcat", &[0, 1]),
    ("strchr", &[0]),
    ("strrchr", &[0]),
    ("strstr", &[0, 1]),
    ("strspn", &[0, 1]),
    ("strcspn", &[0, 1]),
    ("strpbrk", &[0, 1]),
    ("strdup", &[0]),
    ("atoi", &[0]),
    ("atol", &[0]),
    ("atoll", &[0]),
    ("atof", &[0]),
    ("strtol", &[0]),
    ("strtoul", &[0]),
    ("strtoll", &[0]),
    ("strtoull", &[0]),
    ("strtod", &[0]),
    ("strtof", &[0]),
    ("strtold", &[0]),
    ("strtoimax", &[0]),
    ("strtoumax", &[0]),
];

/// Library functions that touch every byte of a count: the pointer
/// arguments it measures and the count's index. `strncmp`, `strnlen` and
/// `memchr` may stop early, so their count can be larger than the buffer
/// and is no evidence.
pub const SIZED_ARGS: &[(&str, &[usize], usize)] = &[
    ("memcpy", &[0, 1], 2),
    ("memmove", &[0, 1], 2),
    ("memset", &[0], 2),
    ("memcmp", &[0, 1], 2),
    ("bcmp", &[0, 1], 2),
    ("bcopy", &[0, 1], 2),
    ("bzero", &[0], 1),
    ("explicit_bzero", &[0], 1),
    ("__builtin_memcpy", &[0, 1], 2),
    ("__builtin_memmove", &[0, 1], 2),
    ("__builtin_memset", &[0], 2),
    ("__builtin___memcpy_chk", &[0, 1], 2),
    ("__builtin___memmove_chk", &[0, 1], 2),
    ("__builtin___memset_chk", &[0], 2),
];

/// Library functions and the pointer arguments they only write: every
/// other pointer handed to a function outside the project counts as read
/// through (`qsort(p, ..)` sorts in place, `strcat(d, ..)` reads `d`).
pub const WRITE_ONLY_ARGS: &[(&str, &[usize])] = &[
    ("memset", &[0]),
    ("memcpy", &[0]),
    ("memmove", &[0]),
    ("bzero", &[0]),
    ("explicit_bzero", &[0]),
    ("bcopy", &[1]),
    ("strcpy", &[0]),
    ("stpcpy", &[0]),
    ("strncpy", &[0]),
    ("sprintf", &[0]),
    ("snprintf", &[0]),
    ("vsprintf", &[0]),
    ("vsnprintf", &[0]),
    ("__builtin_memcpy", &[0]),
    ("__builtin_memmove", &[0]),
    ("__builtin_memset", &[0]),
    ("__builtin___memcpy_chk", &[0]),
    ("__builtin___memmove_chk", &[0]),
    ("__builtin___memset_chk", &[0]),
];

/// The nodes one expression is read through.
pub const MAX_EXPR_NODES: usize = 64;

/// The parameters whose uses are followed: each is followed through the
/// locals bound to it, so the work is this many times the body.
pub const MAX_PARAMS: usize = 64;

/// What a count of a pointer measures.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Unit {
    /// Items: a subscript's index, a pointer offset.
    Items,
    /// Bytes: a library function's count.
    Bytes,
    /// Items times `sizeof` of this type (unqualified, desugared).
    TimesSizeOf(String),
}

/// How an expression's variables are read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum As {
    /// A pointer: through `p + k`, `p++`, `?:` and casts that keep the
    /// item type (`BitCast` too when the callee takes `void *`).
    Pointer { bitcast: bool },
    /// A count: through `n - k`, `++`, `?:` and integer casts, not `n +
    /// k`, `n / 8` or `n * k` (larger or another unit).
    Count,
}

/// One parameter, as [`Uses::finish`] needs it.
pub struct Param<'a> {
    /// clang's node id.
    pub id: &'a str,
    pub pointer: bool,
    /// What it points to, unqualified (`unsigned char`).
    pub pointee: String,
}

/// What [`Uses::finish`] found for one parameter.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ParamUse {
    pub string: bool,
    pub reads_through: bool,
    /// The next parameter is this pointer's length by the body alone.
    pub length: bool,
    /// Or it is when the project function named here has a length at that
    /// pointer argument: (callee name, argument index).
    pub length_if: Vec<(String, usize)>,
}

/// The functions the project defines, by name.
pub type Defined = BTreeMap<String, Vec<(String, bool)>>;

/// What one function's body does with its variables, gathered per node.
#[derive(Default)]
pub struct Uses<'a> {
    /// The project's functions: a call to any other is a library call.
    /// None: every call is.
    pub project: Option<&'a Defined>,
    /// A local bound to an expression: (its id, the expression's variables;
    /// None when the expression was too large to read).
    aliases: Vec<(&'a str, Option<Vec<&'a str>>)>,
    /// A count of a pointer: (pointer variables, count variables, unit).
    counts: Vec<(Vec<&'a str>, Vec<&'a str>, Unit)>,
    /// A comparison of two counts.
    comparisons: Vec<(Vec<&'a str>, Vec<&'a str>)>,
    /// Pointers read as strings.
    strings: Vec<Vec<&'a str>>,
    /// Pointers read through: every variable of the pointer expression;
    /// None when it was too large to read.
    reads: Vec<Option<Vec<&'a str>>>,
    /// A pointer and the count after it handed to a function: (callee,
    /// argument index, pointer variables, count variables).
    pairs: Vec<(&'a str, usize, Vec<&'a str>, Vec<&'a str>)>,
}

/// A pointer handed to a project function with a count after it: the
/// callee, the pointer's argument index and the count's variables.
type Pair<'s> = (&'s str, usize, &'s [&'s str]);

fn opcode(n: &Value) -> &str {
    n.get("opcode").and_then(Value::as_str).unwrap_or("")
}

fn cast_kind(n: &Value) -> &str {
    n.get("castKind").and_then(Value::as_str).unwrap_or("")
}

/// The type as written, or its desugared form when there is one.
fn type_of(n: &Value) -> &str {
    clang::qual_type(n).map_or("", |(q, d)| d.unwrap_or(q))
}

fn is_pointer(n: &Value) -> bool {
    type_of(n).contains('*')
}

/// A type without `const`, `volatile` and `restrict`, words joined by one
/// space (`const unsigned char` → `unsigned char`).
pub fn unqualified(ty: &str) -> String {
    ty.split_whitespace()
        .filter(|w| !matches!(*w, "const" | "volatile" | "restrict" | "__restrict"))
        .collect::<Vec<_>>()
        .join(" ")
}

/// What a pointer type points to, unqualified (`const int *` → `int`).
pub fn pointee(ty: &str) -> String {
    unqualified(ty.split_once('*').map_or("", |(base, _)| base))
}

/// A pointer type whose items are not `const` (`char *`, `int *const`):
/// the function may write through it.
pub fn writable(ty: &str) -> bool {
    ty.split_once('*')
        .is_some_and(|(base, _)| !base.split_whitespace().any(|w| w == "const"))
}

/// `e` without parentheses and implicit casts.
fn bare(mut e: &Value) -> &Value {
    let mut steps = 0;
    while matches!(clang::kind(e), "ParenExpr" | "ImplicitCastExpr") && steps < MAX_EXPR_NODES {
        match clang::children(e).first() {
            Some(inner) => e = inner,
            None => break,
        }
        steps += 1;
    }
    e
}

/// The variables `e` is made of, read as `how`; None past
/// [`MAX_EXPR_NODES`] nodes.
fn roots(e: &Value, how: As) -> Option<Vec<&str>> {
    let mut out = Vec::new();
    let mut stack = vec![e];
    let mut nodes = 0usize;
    while let Some(n) = stack.pop() {
        nodes += 1;
        if nodes > MAX_EXPR_NODES {
            return None;
        }
        let children = clang::children(n);
        match clang::kind(n) {
            "ParenExpr" => stack.extend(children.first()),
            "ImplicitCastExpr" => {
                let follow = match how {
                    As::Pointer { bitcast } => {
                        matches!(
                            cast_kind(n),
                            "LValueToRValue" | "NoOp" | "ArrayToPointerDecay"
                        ) || (bitcast && cast_kind(n) == "BitCast")
                    }
                    As::Count => true,
                };
                if follow {
                    stack.extend(children.first());
                }
            }
            // An explicit pointer cast may change the item's size.
            "CStyleCastExpr" if how == As::Count => stack.extend(children.first()),
            "DeclRefExpr" => {
                if let Some(target) = n.get("referencedDecl")
                    && matches!(clang::kind(target), "VarDecl" | "ParmVarDecl")
                    && let Some(id) = target.get("id").and_then(Value::as_str)
                {
                    out.push(id);
                }
            }
            "UnaryOperator" if matches!(opcode(n), "++" | "--") => stack.extend(children.first()),
            "BinaryOperator" => match (how, opcode(n)) {
                (As::Pointer { .. }, "+") => {
                    stack.extend(children.iter().filter(|c| is_pointer(c)));
                }
                (As::Pointer { .. }, "-") if is_pointer(n) => stack.extend(children.first()),
                (As::Count, "-") => stack.extend(children.first()),
                _ => {}
            },
            "ConditionalOperator" => stack.extend(children.iter().skip(1)),
            _ => {}
        }
    }
    Some(out)
}

/// Every variable `e` names; None past [`MAX_EXPR_NODES`] nodes.
fn all_refs(e: &Value) -> Option<Vec<&str>> {
    let mut out = Vec::new();
    let mut stack = vec![e];
    let mut nodes = 0usize;
    while let Some(n) = stack.pop() {
        nodes += 1;
        if nodes > MAX_EXPR_NODES {
            return None;
        }
        if clang::kind(n) == "DeclRefExpr"
            && let Some(id) = n
                .get("referencedDecl")
                .filter(|t| matches!(clang::kind(t), "VarDecl" | "ParmVarDecl"))
                .and_then(|t| t.get("id"))
                .and_then(Value::as_str)
        {
            out.push(id);
        }
        stack.extend(clang::children(n));
    }
    Some(out)
}

/// The pointer an lvalue reads through: `*p`, `p[i]` (either side), `p->x`.
fn deref_base(lvalue: &Value) -> Option<&Value> {
    let children = clang::children(lvalue);
    match clang::kind(lvalue) {
        "UnaryOperator" if opcode(lvalue) == "*" => children.first(),
        "ArraySubscriptExpr" => children.iter().find(|c| is_pointer(c)).or(children.first()),
        "MemberExpr" if lvalue.get("isArrow").and_then(Value::as_bool) == Some(true) => {
            children.first()
        }
        _ => None,
    }
}

/// A zero literal (`0`, `'\0'`), through casts.
fn is_zero(e: &Value) -> bool {
    let mut e = e;
    for _ in 0..MAX_EXPR_NODES {
        if matches!(
            clang::kind(e),
            "ParenExpr" | "ImplicitCastExpr" | "CStyleCastExpr"
        ) {
            match clang::children(e).first() {
                Some(inner) => e = inner,
                None => return false,
            }
        } else {
            break;
        }
    }
    match clang::kind(e) {
        "IntegerLiteral" => e.get("value").and_then(Value::as_str) == Some("0"),
        "CharacterLiteral" => e.get("value").and_then(Value::as_u64) == Some(0),
        _ => false,
    }
}

/// The variable a store binds: a local or a parameter (`p = q` makes `p`
/// stand for `q` from there on).
fn stored(lhs: &Value) -> Option<&str> {
    let lhs = bare(lhs);
    if clang::kind(lhs) != "DeclRefExpr" {
        return None;
    }
    let target = lhs.get("referencedDecl")?;
    matches!(clang::kind(target), "VarDecl" | "ParmVarDecl")
        .then(|| target.get("id").and_then(Value::as_str))
        .flatten()
}

/// A library count: `n` in bytes, or `n * sizeof(T)` (either order).
fn count_of(size: &Value) -> Option<(Vec<&str>, Unit)> {
    let size = bare(size);
    if clang::kind(size) == "BinaryOperator" && opcode(size) == "*" {
        let children = clang::children(size);
        let sizeof = children
            .iter()
            .position(|c| clang::kind(bare(c)) == "UnaryExprOrTypeTraitExpr");
        if let Some(at) = sizeof {
            let of = bare(&children[at]);
            let ty = of
                .get("argType")
                .map(|t| {
                    t.get("desugaredQualType")
                        .or_else(|| t.get("qualType"))
                        .and_then(Value::as_str)
                        .unwrap_or("")
                })
                .or_else(|| clang::children(of).first().map(type_of))
                .unwrap_or("");
            let other = children.get(1 - at.min(1))?;
            return Some((roots(other, As::Count)?, Unit::TimesSizeOf(unqualified(ty))));
        }
        return None;
    }
    Some((roots(size, As::Count)?, Unit::Bytes))
}

impl<'a> Uses<'a> {
    /// The uses of one body of a project defining `project`.
    pub fn new(project: &'a Defined) -> Self {
        Self {
            project: Some(project),
            ..Self::default()
        }
    }

    /// Reads one node of the body (every node, in any order).
    pub fn visit(&mut self, n: &'a Value) {
        let children = clang::children(n);
        match clang::kind(n) {
            "VarDecl" => {
                let local = !matches!(
                    n.get("storageClass").and_then(Value::as_str),
                    Some("static" | "extern")
                );
                if local
                    && n.get("init").is_some()
                    && let (Some(id), Some(init)) =
                        (n.get("id").and_then(Value::as_str), children.first())
                {
                    let how = if is_pointer(n) {
                        As::Pointer { bitcast: false }
                    } else {
                        As::Count
                    };
                    self.aliases.push((id, roots(init, how)));
                }
            }
            "BinaryOperator" => self.binary(n, children),
            "UnaryOperator" => {
                let operand = children.first();
                if opcode(n) == "!"
                    && let Some(operand) = operand
                {
                    self.condition(operand);
                }
                if matches!(opcode(n), "++" | "--")
                    && let Some(base) = operand.and_then(|o| deref_base(bare(o)))
                {
                    self.reads.push(all_refs(base));
                }
            }
            "CompoundAssignOperator" => {
                if let Some(base) = children.first().and_then(|o| deref_base(bare(o))) {
                    self.reads.push(all_refs(base));
                }
            }
            "ImplicitCastExpr" if cast_kind(n) == "LValueToRValue" => {
                let mut inner = children.first();
                while let Some(e) = inner.filter(|e| clang::kind(e) == "ParenExpr") {
                    inner = clang::children(e).first();
                }
                if let Some(base) = inner.and_then(deref_base) {
                    self.reads.push(all_refs(base));
                }
            }
            "WhileStmt" | "IfStmt" | "ConditionalOperator" => {
                if let Some(c) = children.first() {
                    self.condition(c);
                }
            }
            "DoStmt" => {
                if let Some(c) = children.get(1) {
                    self.condition(c);
                }
            }
            "ForStmt" => {
                if let Some(c) = children.get(2) {
                    self.condition(c);
                }
            }
            "ArraySubscriptExpr" => {
                let base = children.iter().position(is_pointer);
                if let Some(at) = base
                    && let Some(index) = children.get(1 - at.min(1))
                    && let (Some(p), Some(i)) = (
                        roots(&children[at], As::Pointer { bitcast: false }),
                        roots(index, As::Count),
                    )
                {
                    self.counts.push((p, i, Unit::Items));
                }
            }
            "CallExpr" => self.call(children),
            _ => {}
        }
    }

    fn binary(&mut self, n: &'a Value, children: &'a [Value]) {
        let (Some(lhs), Some(rhs)) = (children.first(), children.get(1)) else {
            return;
        };
        match opcode(n) {
            "=" => {
                if let Some(id) = stored(lhs) {
                    let how = if is_pointer(lhs) {
                        As::Pointer { bitcast: false }
                    } else {
                        As::Count
                    };
                    self.aliases.push((id, roots(rhs, how)));
                }
            }
            "+" if is_pointer(n) => {
                let (p, k) = if is_pointer(lhs) {
                    (lhs, rhs)
                } else {
                    (rhs, lhs)
                };
                if let (Some(p), Some(k)) = (
                    roots(p, As::Pointer { bitcast: false }),
                    roots(k, As::Count),
                ) {
                    self.counts.push((p, k, Unit::Items));
                }
            }
            "<" | "<=" | ">" | ">=" | "==" | "!=" => {
                if !is_pointer(lhs)
                    && !is_pointer(rhs)
                    && let (Some(a), Some(b)) = (roots(lhs, As::Count), roots(rhs, As::Count))
                {
                    self.comparisons.push((a, b));
                }
                if matches!(opcode(n), "==" | "!=") {
                    for (tested, other) in [(lhs, rhs), (rhs, lhs)] {
                        if is_zero(other)
                            && let Some(base) = deref_base(bare(tested))
                            && let Some(p) = roots(base, As::Pointer { bitcast: false })
                        {
                            self.strings.push(p);
                        }
                    }
                }
            }
            "&&" | "||" => {
                self.condition(lhs);
                self.condition(rhs);
            }
            _ => {}
        }
    }

    /// `e` is tested as a condition: what a pointer points to, tested so,
    /// is a string's NUL (`while (*p)`, `for (; s[i]; i++)`).
    fn condition(&mut self, e: &'a Value) {
        if let Some(base) = deref_base(bare(e))
            && let Some(p) = roots(base, As::Pointer { bitcast: false })
        {
            self.strings.push(p);
        }
    }

    fn call(&mut self, children: &'a [Value]) {
        let Some(callee) = children.first().map(bare) else {
            return;
        };
        let Some(name) = callee
            .get("referencedDecl")
            .filter(|t| clang::kind(t) == "FunctionDecl")
            .and_then(|t| t.get("name"))
            .and_then(Value::as_str)
        else {
            return;
        };
        let args = &children[1..];
        // A function of the project reads what its own body shows; one
        // outside reads every pointer it is not known only to write.
        if !self.project.is_some_and(|p| p.contains_key(name)) {
            let write_only = WRITE_ONLY_ARGS
                .iter()
                .find(|(f, _)| *f == name)
                .map_or(&[][..], |(_, at)| *at);
            for (i, a) in args.iter().enumerate() {
                if is_pointer(a) && !write_only.contains(&i) {
                    self.reads.push(roots(a, As::Pointer { bitcast: true }));
                }
            }
        }
        if let Some((_, at)) = STRING_ARGS.iter().find(|(f, _)| *f == name) {
            for &i in *at {
                if let Some(p) = args
                    .get(i)
                    .and_then(|a| roots(a, As::Pointer { bitcast: true }))
                {
                    self.strings.push(p);
                }
            }
            return;
        }
        if let Some((_, pointers, size)) = SIZED_ARGS.iter().find(|(f, _, _)| *f == name) {
            if let Some((count, unit)) = args.get(*size).and_then(count_of) {
                for &i in *pointers {
                    if let Some(p) = args
                        .get(i)
                        .and_then(|a| roots(a, As::Pointer { bitcast: true }))
                    {
                        self.counts.push((p, count.clone(), unit.clone()));
                    }
                }
            }
            return;
        }
        for (k, pair) in args.windows(2).enumerate() {
            if is_pointer(&pair[0])
                && !is_pointer(&pair[1])
                && let (Some(p), Some(c)) = (
                    roots(&pair[0], As::Pointer { bitcast: false }),
                    roots(&pair[1], As::Count),
                )
            {
                self.pairs.push((name, k, p, c));
            }
        }
    }

    /// What the body does with each parameter. Past [`MAX_PARAMS`]
    /// parameters nothing is followed: no string or length, and every
    /// pointer read through (failing closed).
    pub fn finish(&self, params: &[Param<'a>]) -> Vec<ParamUse> {
        if params.len() > MAX_PARAMS {
            return params
                .iter()
                .map(|p| ParamUse {
                    reads_through: p.pointer,
                    ..ParamUse::default()
                })
                .collect();
        }
        // Which parameters each variable stands for: a parameter for itself,
        // a local for what it was bound to (followed backwards from each
        // parameter). `UNKNOWN` marks a local bound to what could not be
        // read.
        const UNKNOWN: usize = usize::MAX;
        let mut bound_by: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        let mut unknown_locals: Vec<&str> = Vec::new();
        for (local, from) in &self.aliases {
            match from {
                Some(from) => {
                    for f in from {
                        bound_by.entry(f).or_default().push(local);
                    }
                }
                None => unknown_locals.push(local),
            }
        }
        let mut stands_for: BTreeMap<&str, BTreeSet<usize>> = BTreeMap::new();
        let starts = params
            .iter()
            .enumerate()
            .map(|(i, p)| (i, vec![p.id]))
            .chain(std::iter::once((UNKNOWN, unknown_locals)));
        for (i, start) in starts {
            let mut seen: BTreeSet<&str> = BTreeSet::new();
            let mut queue = start;
            while let Some(v) = queue.pop() {
                if !seen.insert(v) {
                    continue;
                }
                stands_for.entry(v).or_default().insert(i);
                if let Some(next) = bound_by.get(v) {
                    queue.extend(next.iter().copied());
                }
            }
        }
        // A read counts for every parameter a variable may hold; evidence
        // (a string, a length) only through variables that hold nothing
        // but parameters.
        let may = |vars: &[&str]| -> BTreeSet<usize> {
            vars.iter()
                .filter_map(|v| stands_for.get(v))
                .flatten()
                .copied()
                .collect()
        };
        let tainted = self.tainted(params, &bound_by);
        let resolve = |vars: &[&str]| -> BTreeSet<usize> {
            vars.iter()
                .filter(|v| !tainted.contains(*v))
                .filter_map(|v| stands_for.get(v))
                .flatten()
                .copied()
                .filter(|&i| i != UNKNOWN)
                .collect()
        };
        let mut out = vec![ParamUse::default(); params.len()];
        for p in &self.strings {
            for i in resolve(p) {
                if let Some(u) = out.get_mut(i) {
                    u.string = true;
                }
            }
        }
        for r in &self.reads {
            let hit = match r {
                Some(vars) => may(vars),
                None => [UNKNOWN].into(),
            };
            let everyone = hit.contains(&UNKNOWN);
            for (i, u) in out.iter_mut().enumerate() {
                if params[i].pointer && (everyone || hit.contains(&i)) {
                    u.reads_through = true;
                }
            }
        }
        // Lengths: per pointer, its counts; per count parameter, what it
        // is compared with.
        let mut counts_of: BTreeMap<usize, Vec<(&[&str], &Unit)>> = BTreeMap::new();
        for (p, c, unit) in &self.counts {
            for i in resolve(p) {
                counts_of.entry(i).or_default().push((c.as_slice(), unit));
            }
        }
        let mut pairs_of: BTreeMap<usize, Vec<Pair>> = BTreeMap::new();
        for (callee, k, p, c) in &self.pairs {
            for i in resolve(p) {
                pairs_of
                    .entry(i)
                    .or_default()
                    .push((callee, *k, c.as_slice()));
            }
        }
        let mut partners: BTreeMap<usize, BTreeSet<&str>> = BTreeMap::new();
        for (a, b) in &self.comparisons {
            for (side, other) in [(a, b), (b, a)] {
                for n in resolve(side) {
                    partners.entry(n).or_default().extend(other.iter().copied());
                }
            }
        }
        for i in 0..params.len().saturating_sub(1) {
            let n = i + 1;
            if !params[i].pointer || params[n].pointer {
                continue;
            }
            let empty = BTreeSet::new();
            let with_n = partners.get(&n).unwrap_or(&empty);
            let hit = |c: &[&str]| resolve(c).contains(&n) || c.iter().any(|v| with_n.contains(v));
            let byte = matches!(
                params[i].pointee.as_str(),
                "char" | "signed char" | "unsigned char"
            );
            let unit_fits = |unit: &Unit| match unit {
                Unit::Items => true,
                Unit::Bytes => byte,
                Unit::TimesSizeOf(ty) => !byte && *ty == params[i].pointee,
            };
            out[i].length = counts_of
                .get(&i)
                .is_some_and(|cs| cs.iter().any(|(c, unit)| unit_fits(unit) && hit(c)));
            if !out[i].length {
                let mut deps: Vec<(String, usize)> = pairs_of
                    .get(&i)
                    .into_iter()
                    .flatten()
                    .filter(|(_, _, c)| hit(c))
                    .map(|(callee, k, _)| (callee.to_string(), *k))
                    .collect();
                deps.sort();
                deps.dedup();
                out[i].length_if = deps;
            }
        }
        out
    }

    /// The variables that may hold something other than a parameter: one
    /// bound to an expression with no variable in it (`s = "fixed"`,
    /// `count = 2`), to one too large to read, or to a variable nothing
    /// binds (a global), and every variable bound to those. One walk along
    /// `bound_by` (variable to the variables bound to it).
    fn tainted(
        &self,
        params: &[Param<'a>],
        bound_by: &BTreeMap<&'a str, Vec<&'a str>>,
    ) -> BTreeSet<&'a str> {
        let bound: BTreeSet<&str> = self
            .aliases
            .iter()
            .map(|(v, _)| *v)
            .chain(params.iter().map(|p| p.id))
            .collect();
        let mut queue: Vec<&'a str> = self
            .aliases
            .iter()
            .filter(|(_, from)| match from {
                Some(from) => from.is_empty() || from.iter().any(|f| !bound.contains(f)),
                None => true,
            })
            .map(|(v, _)| *v)
            .collect();
        let mut tainted: BTreeSet<&'a str> = BTreeSet::new();
        while let Some(v) = queue.pop() {
            if tainted.insert(v) {
                queue.extend(bound_by.get(v).into_iter().flatten().copied());
            }
        }
        tainted
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn types_lose_their_qualifiers() {
        assert_eq!(pointee("const unsigned char *"), "unsigned char");
        assert_eq!(pointee("int *const"), "int");
        assert_eq!(pointee("char *"), "char");
        assert_eq!(unqualified("const  volatile int"), "int");
    }
}
