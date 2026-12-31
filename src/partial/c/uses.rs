//! How a C function uses its pointer parameters (docs/partial-c.md "경계"),
//! read in the same walk as the rest of the facts ([`Uses::visit`] per
//! node). The bind trusts three things a parameter's type does not say,
//! and takes each only from the shapes listed here (the table in the
//! docs): anything else is no evidence, and the parameter stays in C
//! (`boundary`).
//!
//! - **string**: a `char` pointer without a length is read up to its NUL.
//!   Evidence: a loop whose condition is one test of an item of that
//!   pointer that ends at the NUL and nowhere else (`while (*p)`,
//!   `for (; s[i]; i++)`, `while ((c = *s++) != '\0')`), what walks to
//!   the item (the pointer or the index) changed by `++` only, once at
//!   most on every way through a turn ([`most_steps`]), the body never
//!   leaving the loop early and no jump entering it (a label, a `case` of
//!   a `switch` around the loop: true of every loop that gives evidence
//!   here). `i += 1` and `i = i + 1` are `++` too ([`change_of`]). The
//!   item is the one the pointer is at (`*p`, `p[0]`) or the one at an index that
//!   cannot be negative when the loop starts (its `for` start says so, a
//!   literal stored by the statement before it, declarations between the
//!   two passed over ([`Uses::started_before`]), or the whole body,
//!   [`Uses::starts_at_or_above`]):
//!   `q[-1]`, `q[1]` and `s[i]` for an `int i = from` are no evidence. Or
//!   the pointer handed to a library function
//!   the C standard says reads a string ([`STRING_ARGS`]). A test beside
//!   another (`i < 16 && f[i]`: a fixed-width field; `*p && *p != '\n'`),
//!   or outside a loop condition (`if (rec[0] == 0)`), does not say the
//!   buffer has a NUL.
//! - **length**: the parameter after a pointer counts its items. Evidence
//!   that the body reaches the n-th item, n unchanged: a loop whose
//!   condition is one comparison bounding an index by n (`i < n`), the
//!   index stepped by one `++` every turn and an item `p[i]` in its body
//!   (paths are not told apart: a subscript under an `if` counts, as a
//!   loop after an early `return` does, but not when the condition reads
//!   what the loop itself changes, a flag that ends the reading early:
//!   [`Bound::items`]); the same with an index that goes from n or n - 1
//!   down to zero, one `--` every turn (`for (i = n; i-- > 0;)`, `while
//!   (n) { .. p[n - 1] .. n--; }`), from n - 1 with the item read before
//!   the `--`; the end pointer `p + n`; a loop counting n down
//!   (`while (n--)`) that steps the pointer by one `++` every turn. Or a
//!   capacity: the byte count of `memcpy`/`memset` and the like (an item
//!   count times `sizeof` for wider items) being n or compared with it
//!   (`used > dst_size - 12` before the copy); or the pair handed on to a
//!   project function whose pair is a length ([`Uses::finish`] gives these;
//!   [`crate::partial::c::facts`] follows them across functions). A bound
//!   beside a test of an item (`i < maxlen && s[i]`) or another bound, and
//!   a comparison after the loop (`j >= need`), are no evidence.
//! - **reads_through**: the body reads what a pointer it may write points
//!   to (a value read, a compound assignment, `++`/`--`). The core gets
//!   such a buffer as `MaybeUninit` and cannot read what the caller put
//!   there.
//!
//! Locals bound to a parameter (`const char *p = line`, `size_t room =
//! dst_size`) stand for it; for the evidence that n is reached only locals
//! bound to it as it is (`size_t m = n`, not `n - 1`), and the pointer a
//! count-down loop steps likewise. Pointers count forward only: the bind
//! reads from where the parameter points, so no evidence comes through a
//! pointer that may point before it (`p - k`, `p + off` for an `int off`,
//! `p + (size_t)off` ([`upward`]), a variable bound to one or moved back by
//! `--` or `-=`), and none through
//! a pointer or a count whose address is taken (`pp = &p`, `grow(&n)`): a
//! store through the address binds the pointer to another buffer and
//! changes the count, unseen. Each expression is
//! read with an explicit stack up to [`MAX_EXPR_NODES`] nodes and each loop
//! body up to [`MAX_LOOP_NODES`]; past that there is no evidence, and a
//! read counts for every pointer (failing closed). So does a body that
//! stores where it cannot be seen to what ([`Uses::unseen`]), and what C
//! never runs shows nothing ([`runs`]).

use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;

use super::places::{self, Aim, Bind, Place, Points, Project, Stores, Target, Way, callee, target};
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

/// Library functions that only read what these pointer arguments point
/// to and give no pointer into it back: the address of a count handed there
/// as it is (`memcpy(dst, &n, sizeof n)`) changes no count
/// ([`Uses::addressed`]).
pub const READ_ONLY_ARGS: &[(&str, &[usize])] = &[
    ("strlen", &[0]),
    ("strcmp", &[0, 1]),
    ("strncmp", &[0, 1]),
    ("strcpy", &[1]),
    ("strcat", &[1]),
    ("memcpy", &[1]),
    ("memmove", &[1]),
    ("memcmp", &[0, 1]),
    ("bcopy", &[0]),
    ("bcmp", &[0, 1]),
    ("__builtin_memcpy", &[1]),
    ("__builtin_memmove", &[1]),
];

/// Functions built into the compiler that only look at their arguments:
/// C runs none of them.
const NEVER_RUN: &[&str] = &[
    "__builtin_constant_p",
    "__builtin_object_size",
    "__builtin_dynamic_object_size",
    "__builtin_classify_type",
];

/// The nodes one expression is read through.
pub const MAX_EXPR_NODES: usize = 64;

/// The nodes one loop body (with a `for` loop's step) is read through:
/// past that the loop is no evidence. Each loop reads its own body, so a
/// node inside loops nested k deep is read k times at most.
pub const MAX_LOOP_NODES: usize = 4096;

/// The parameters whose uses are followed: each is followed through the
/// locals bound to it, so the work is this many times the body.
pub const MAX_PARAMS: usize = 64;

/// What a library function's count of a pointer measures.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Unit {
    /// Bytes.
    Bytes,
    /// Items times `sizeof` of this type (unqualified, desugared).
    TimesSizeOf(String),
}

/// How an expression's variables are read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum As {
    /// A pointer: through `p + k`, `p++`, `?:` and casts that keep the
    /// item type (`BitCast` too when the callee takes `void *`). Read as
    /// it is, also through `p - k` and `p--`; `forward` (for evidence),
    /// nothing at all once it may move back: `p - k`, `--p`, `p--`, or `p
    /// + k` for a `k` that may be negative ([`nonnegative`]).
    Pointer { bitcast: bool, forward: bool },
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
    /// The next parameter is this pointer's length, every pointer the
    /// function came with leading to a place of its own: so it is when the
    /// bind calls it, which refuses buffers that overlap.
    pub length: Length,
    /// It is also when two of them lead to one place, as a call inside the
    /// project may have it (`count_two(s, n, &done, &done)`).
    pub together: Length,
}

/// What shows that a parameter is the length of the pointer before it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Length {
    /// The body alone (its evidence also fixes the unit: items, or bytes of
    /// a byte pointer).
    pub shown: bool,
    /// Or a project function it hands both to, when that has a length at
    /// the pointer's argument.
    pub from: Vec<Via>,
}

/// A project function a pointer and its count are handed to.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Via {
    pub callee: String,
    /// The pointer's argument index.
    pub at: usize,
    /// The call may hand it one place twice ([`Points::overlap`]): its
    /// evidence has to be [`ParamUse::together`].
    pub together: bool,
}

/// How a place changes a variable.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum By {
    /// One up: `i++`, `i += 1`, `i = i + 1`.
    Up,
    /// One down.
    Down,
    /// Any other store to it, and `&`.
    Other,
}

/// A variable changed in a loop: (variable, at a place every turn
/// reaches, how).
type Change<'a> = (&'a str, bool, By);

/// The variable `n` changes as a whole, and how; None for a node that
/// changes none (a part of one, or what lies behind a pointer, is none).
fn change_of(n: &Value) -> Option<(&str, By)> {
    let children = clang::children(n);
    let by = match (clang::kind(n), opcode(n)) {
        ("UnaryOperator", "++") => By::Up,
        ("UnaryOperator", "--") => By::Down,
        ("UnaryOperator", "&") => By::Other,
        ("CompoundAssignOperator", "+=") if children.get(1).is_some_and(is_one) => By::Up,
        ("CompoundAssignOperator", "-=") if children.get(1).is_some_and(is_one) => By::Down,
        ("CompoundAssignOperator", _) => By::Other,
        ("BinaryOperator", "=") => {
            let sum = bare(children.get(1)?);
            let to = stored(&children[0])?;
            let [a, b] = clang::children(sum) else {
                return Some((to, By::Other));
            };
            let itself = |e: &Value| stored(e) == Some(to);
            match (clang::kind(sum), opcode(sum)) {
                ("BinaryOperator", "+") if (itself(a) && is_one(b)) || (is_one(a) && itself(b)) => {
                    By::Up
                }
                ("BinaryOperator", "-") if itself(a) && is_one(b) => By::Down,
                _ => By::Other,
            }
        }
        _ => return None,
    };
    Some((stored(children.first()?)?, by))
}

/// The index of the item a NUL loop tests (`s[i]`): the variable, whether
/// its own type is unsigned, and whether it is `int` or wider ([`wide`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Index<'a> {
    var: &'a str,
    unsigned: bool,
    wide: bool,
}

/// What a statement does to an index a loop after it reads
/// ([`start_in`]).
#[derive(Debug, Clone, PartialEq, Eq)]
enum Start<'a> {
    /// Gives it integer literals only ([`Sign::Literal`]), one of them at
    /// a place the statement always runs, and does nothing else to it.
    Literal,
    /// The same, with a truth value or unsigned variables among them
    /// ([`Sign::Truth`], [`Sign::Variable`]): the variables.
    Variables(Vec<&'a str>),
    /// Does nothing to it.
    Untouched,
    /// Anything else: what it holds after the statement is not known.
    Unknown,
}

/// What has to hold for the index of a NUL loop to start at zero or above,
/// when the loop's own start does not say so.
enum Walk<'a> {
    /// The loop starts it at one of these variables: none of them may be a
    /// negative made large ([`Uses::starts_at_or_above`]).
    From(Vec<&'a str>),
    /// The loop does not start it (always so for a `while` or a `do`): the
    /// statement before the loop does ([`Uses::started_before`]), or the
    /// whole body says so of the index.
    Before(Index<'a>, &'a Value),
    /// The loop gives it anything else: the whole body has to.
    Anywhere(Index<'a>),
}

/// What a loop body does (a `for` loop's step included).
#[derive(Default)]
struct Body<'a> {
    /// `break` of this loop, `return` or `goto`: the loop may end before
    /// its condition says.
    leaves: bool,
    /// `continue` of this loop: a turn may skip the rest of the body, but
    /// not a `for` loop's step.
    skips: bool,
    /// A label, or a `case` of a `switch` around this loop: a jump may
    /// enter the body past the loop's start and its first test.
    enters: bool,
    /// Variables a store, `++`, `--` or `&` changes.
    changes: Vec<Change<'a>>,
    /// Variables it declares: each turn makes them anew.
    declared: Vec<&'a str>,
    /// Variables the body stores to by name, the whole or a part of them
    /// (`done = 1`, `st.done = 1`, `seen[k]++`).
    named: Vec<&'a str>,
    /// What the body may store to through a pointer.
    beyond: Vec<Lead<'a>>,
    /// The same stores by the pointers they go through, and what a call
    /// reaches behind those it is handed.
    ways: Vec<Way<'a>>,
    /// The body stores through a pointer or calls a function.
    through: bool,
    /// It calls a function of the project, or one it does not name: that
    /// may store through a pointer in a constant table.
    calls: bool,
    /// One of those stores was too large to read, or is not in the tree
    /// (assembly, a `cleanup` attribute, a call in a type).
    unread: bool,
    /// The file has a `bool` of its own ([`own_bool`]).
    own_bool: bool,
}

/// The variables that lead to what a store through a pointer changes
/// (`*flag = 1`, `at->part.done = 1`), or to what a call may that is handed
/// them ([`may_store`]).
struct Lead<'a> {
    vars: Vec<&'a str>,
    /// For a store to an item of one pointer variable by another
    /// (`out[i] = c`): the pointer and the index. One through any other
    /// pointer (`c.to[i]`, `(to + 1)[i]`) is a store like the rest.
    item: Option<(&'a str, &'a str)>,
}

impl<'a> Body<'a> {
    /// The body stores to a variable, whole or a part, or through a pointer.
    fn store(&mut self, place: &'a Value) {
        let base = base_of(place);
        match stored(base) {
            Some(v) => self.named.push(v),
            None => {
                let way = Way::to(base, self.own_bool);
                self.lead(place, way.item);
                self.ways.push(way);
            }
        }
    }

    /// The body may store to what `e` leads to.
    fn lead(&mut self, e: &'a Value, item: Option<(&'a str, &'a str)>) {
        self.through = true;
        match names(e, Depth::Beyond(None), false, self.own_bool) {
            Some((vars, _)) => {
                let leads = vars.into_iter().filter(|(_, d)| *d != Depth::Value);
                let vars = leads.map(|(v, _)| v).collect();
                self.beyond.push(Lead { vars, item });
            }
            None => self.unread = true,
        }
    }
}

/// What the index of a loop has to be for the loop to reach the n-th item.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Limit<'a> {
    /// The index goes up to this variable, or down from it: n as it is.
    By(&'a str),
    /// The index goes down from this variable less one (`i = n - 1`): the
    /// first turn is at the n-th item until it takes the index down, so
    /// only what it reads before that is evidence.
    LessOne(&'a str),
    /// The index is n, or a variable bound to it as it is, and the loop
    /// counts it down: its only change ([`count_down`]).
    Itself,
}

/// A loop whose condition bounds an index by a variable and nothing else,
/// the index stepped by one every turn, up to the variable or down from it:
/// what its items are read from once the whole body is known
/// ([`Bound::items`]).
struct Bound<'a> {
    index: &'a str,
    limit: Limit<'a>,
    /// The item at the index less one counts as well (`p[i - 1]`): the loop
    /// goes down and ends before the index is zero.
    below: bool,
    /// The turn's last step is the index's: a store to the item at the
    /// index is to one no later turn reads by it. After `i++`, `to[i] = 1`
    /// is to the next one's.
    last: bool,
    /// The loop's body, then a `for` loop's step.
    turn: Vec<&'a Value>,
    /// What the turns store to by name, whole or a part of it, the index too.
    changed: Vec<&'a str>,
    /// The variables whose pointers the turns store through ([`Lead`]), but
    /// for a store to the item at the index; None when there is no such
    /// store.
    beyond: Option<Vec<&'a str>>,
    /// Those whose item at the index the turns store to (`out[i] = p[i]`).
    items: Vec<&'a str>,
    /// See [`Body`].
    ways: Vec<Way<'a>>,
    through: bool,
    calls: bool,
    unread: bool,
    /// A `continue` of this loop skips the rest of a turn.
    skips: bool,
}

/// The variables a function's body may change without naming them, and
/// those nothing outside of it can.
struct Reach<'a> {
    /// Those whose address is taken where a store may follow
    /// ([`Uses::open_to_stores`]).
    open: BTreeSet<&'a str>,
    /// The parameters and the automatic locals.
    own: BTreeSet<&'a str>,
    /// The body has code in a type, which no node shows ([`code_in_type`]).
    hidden: bool,
    /// Where its pointers lead.
    points: Points<'a>,
    project: Option<&'a Project>,
    /// The file has a `bool` of its own ([`own_bool`]).
    own_bool: bool,
}

/// What one turn of a loop may leave for the next to read, but for its
/// index. Pointers are not followed to what they point to. A loop with a
/// `continue` ([`Self::strict`]) is taken only when it is easy to see that
/// nothing its conditions read changes; one without, whose items count
/// under any other condition, when a condition reads what the loop changes
/// by name, or behind a pointer that may lead to a place it stores to
/// ([`Self::reads_stored`]).
struct Carried<'a, 's> {
    /// Changed by name, or declared from something carried.
    changed: BTreeSet<&'a str>,
    /// The variables whose pointers the loop stores through.
    beyond: BTreeSet<&'a str>,
    /// The index, and the variables whose item at it a turn stores to: the
    /// next reads another one there (`if (out[i] == 0) out[i] = p[i]`), but
    /// may read that one by any other index (`out[i - 1]`).
    index: &'a str,
    items: BTreeSet<&'a str>,
    /// The loop stores through a pointer, but to such an item: a variable
    /// whose address is taken may change. In a `strict` loop any store
    /// through a pointer and any call counts, and may change all that lies
    /// behind a pointer.
    through: bool,
    /// The places the loop may store to.
    stored: Stores<'a>,
    /// See [`Body`].
    calls: bool,
    /// The loop changes by name a variable whose address is taken: what is
    /// read through a pointer may be it.
    renamed: bool,
    strict: bool,
    /// Anything may be carried: a store of the loop was not read.
    all: bool,
    reach: &'s Reach<'a>,
    /// The variables of the inner `for` loops around the node at hand that
    /// hold there what those loops gave them in this turn ([`Self::enter`]).
    anew: BTreeSet<&'a str>,
}

impl<'a> Carried<'a, '_> {
    /// Reading `e` reads something carried, or `e` is too large to tell.
    fn read_by(&self, e: &'a Value, depth: Depth<'a>) -> bool {
        let Some((vars, far)) = names(e, depth, true, self.reach.own_bool) else {
            return true;
        };
        self.all
            || (self.strict && far && (self.through || self.renamed))
            || (!self.strict && self.reads_stored(e))
            || vars.iter().any(|(v, depth)| {
                let loose =
                    self.reach.open.contains(v) || (self.strict && !self.reach.own.contains(v));
                let behind = match depth {
                    Depth::Beyond(by) => {
                        self.renamed
                            || self.beyond.contains(v)
                            || (*by != Some(self.index) && self.items.contains(v))
                    }
                    _ => false,
                };
                behind
                    || (self.through && loose)
                    || (loose && self.stored.reach(&self.reach.points, Place::Var(v), None))
                    || (self.changed.contains(v) && !self.anew.contains(v))
            })
    }

    /// `e` reads through a pointer what the loop may store to through
    /// another (`*seen` beside `*flag = 1` after `seen = flag`), or a place
    /// not known at all that a function the loop calls may.
    fn reads_stored(&self, e: &'a Value) -> bool {
        if self.stored.is_empty() && !self.calls {
            return false;
        }
        let Reach {
            points,
            project,
            own_bool,
            ..
        } = self.reach;
        let Some(ways) = places::reads(e, *project, *own_bool) else {
            return true;
        };
        ways.iter().any(|way| {
            let item = way.item.filter(|(_, at)| *at == self.index);
            let but = item.map(|(pointer, _)| pointer);
            points.ends(way, *project).is_none_or(|ends| {
                ends.iter().any(|end| {
                    (self.calls && *end == Place::Elsewhere) || self.stored.reach(points, *end, but)
                })
            })
        })
    }

    /// An inner `for` loop: whether its first test reads something carried
    /// (in its condition, but for the variables its start always gives a
    /// value, `for (b = 0; b < 8; b++)`; or in its start, `for (b = done;
    /// ..`), and which of those variables hold nothing carried all through
    /// the loop. They do when every pass of the loop finds them as this
    /// turn made them: only its step changes them (`stepped`), and from
    /// nothing carried. The caller takes them out of [`Self::anew`] after
    /// the loop: another turn may leave the loop out and read what this one
    /// left.
    fn enter(&mut self, parts: &'a [Value], stepped: bool) -> (bool, Vec<&'a str>) {
        let [start, _, cond, step, _] = parts else {
            return (true, Vec::new());
        };
        let given = match given_by(start) {
            Some((given, from)) if !from.iter().any(|e| self.read_by(e, Depth::Value)) => {
                if from.iter().any(|e| self.read_by(e, Depth::Beyond(None))) {
                    self.beyond.extend(&given);
                }
                given
            }
            _ => return (true, Vec::new()),
        };
        let anew: Vec<&str> = given.into_iter().filter(|v| self.anew.insert(v)).collect();
        let held = self.read_by(cond, Depth::Value);
        if stepped && !held && !self.read_by(step, Depth::Value) {
            return (false, anew);
        }
        self.leave(&anew);
        (held, Vec::new())
    }

    /// The end of an inner `for` loop that started `anew`.
    fn leave(&mut self, anew: &[&'a str]) {
        for v in anew {
            self.anew.remove(v);
        }
    }
}

/// The variables the start of a `for` loop always gives a value, and every
/// other expression in it (what it gives them, and what may not run); None
/// past [`MAX_EXPR_NODES`] nodes.
fn given_by(start: &Value) -> Option<(BTreeSet<&str>, Vec<&Value>)> {
    let mut given: BTreeSet<&str> = BTreeSet::new();
    let mut from = Vec::new();
    let mut stack = vec![start];
    let mut nodes = 0usize;
    while let Some(n) = stack.pop() {
        nodes += 1;
        if nodes > MAX_EXPR_NODES {
            return None;
        }
        let e = uncast(n);
        let children = clang::children(e);
        let value = match clang::kind(e) {
            "DeclStmt" => {
                stack.extend(children);
                continue;
            }
            "BinaryOperator" if opcode(e) == "," => {
                stack.extend(children);
                continue;
            }
            "BinaryOperator" if opcode(e) == "=" => {
                let to = children.first().and_then(stored);
                to.zip(children.get(1))
            }
            // One without a value is given none.
            "VarDecl" if e.get("init").is_none() => continue,
            "VarDecl" => {
                let id = e.get("id").and_then(Value::as_str);
                id.zip(children.first())
            }
            _ => None,
        };
        match value {
            Some((v, value)) => {
                given.insert(v);
                stack.push(value);
            }
            None => from.push(n),
        }
    }
    Some((given, from))
}

/// What [`Bound::items`] meets next.
enum Next<'a> {
    /// A node; whether a carried variable decides that a turn reaches it.
    Node(&'a Value, bool),
    /// The start of what a `break` leaves: a loop (true), which a
    /// `continue` leaves too, or a `switch`.
    Into(bool),
    /// Its end, with the variables an inner `for` loop started anew.
    Out(Vec<&'a str>),
}

impl<'a> Bound<'a> {
    /// The pointers of the items the loop reaches by its index in every
    /// turn that the values the function came with allow: under a
    /// condition only when it reads nothing an earlier turn may have
    /// changed ([`Carried`]; `i == 0 || p[i] < a` reads `p[i]` under
    /// `i == 0` alone). A flag set at a sentinel (`if (!done) { if (s[i] ==
    /// 0) done = 1; ..`) ends the reading before the n-th item as a `break`
    /// does. The body is read in the order it runs: a `break` or a
    /// `continue` under such a condition takes the rest of what it leaves
    /// from the turn with it, and a local declared from such a value
    /// carries it on. An index whose address is taken is one the loop may
    /// change unnamed (`*ip = n - 1` skips the rest), and shows nothing.
    /// `stepped` are the loops of [`Uses::stepped`].
    fn items(&self, reach: &Reach<'a>, stepped: &BTreeSet<*const Value>) -> Vec<Vec<&'a str>> {
        if (self.through && reach.open.contains(self.index))
            || (self.skips && (self.unread || reach.hidden))
        {
            return Vec::new();
        }
        let mut stored = Stores::default();
        let mut all = self.unread;
        // With a `continue` any store counts for all of them.
        let ways = if self.skips { &[] } else { &self.ways[..] };
        for way in ways {
            let item = way.item.filter(|(_, at)| self.last && *at == self.index);
            match reach.points.ends(way, reach.project) {
                Some(ends) => {
                    for end in ends {
                        stored.add(&reach.points, end, item.map(|(pointer, _)| pointer));
                    }
                }
                None => all = true,
            }
        }
        // A variable the turns change by its name may be read by another
        // way to it: a pointer, or an address kept as a number.
        let renamed = self.changed.iter().filter(|v| reach.open.contains(*v));
        for v in renamed.filter(|_| !self.skips) {
            stored.add(&reach.points, Place::Var(v), None);
        }
        let changed = self.changed.iter().copied();
        let mut carried = Carried {
            changed: changed.filter(|v| *v != self.index).collect(),
            beyond: self.beyond.iter().flatten().copied().collect(),
            index: self.index,
            items: self.items.iter().copied().collect(),
            through: self.beyond.is_some() || (self.skips && self.through),
            stored,
            calls: self.calls,
            renamed: self.changed.iter().any(|v| reach.open.contains(v)),
            strict: self.skips,
            all,
            reach,
            anew: BTreeSet::new(),
        };
        let mut out = Vec::new();
        // What a jump may leave around the node at hand: (a loop, left by
        // a jump a carried variable decides). The first is this loop.
        let mut around = vec![(true, false)];
        let mut left = 0usize;
        // The turn is past the n-th item ([`Limit::LessOne`]).
        let mut past = false;
        let mut stack: Vec<Next<'a>> = self
            .turn
            .iter()
            .rev()
            .map(|p| Next::Node(p, false))
            .collect();
        while let Some(next) = stack.pop() {
            let (n, held) = match next {
                Next::Into(is_loop) => {
                    around.push((is_loop, false));
                    continue;
                }
                Next::Out(anew) => {
                    if around.pop().is_some_and(|(_, was_left)| was_left) {
                        left -= 1;
                    }
                    carried.leave(&anew);
                    continue;
                }
                Next::Node(n, held) => (n, held || left > 0),
            };
            let kind = clang::kind(n);
            let children = clang::children(n);
            match kind {
                "BreakStmt" | "ContinueStmt" if held => {
                    let of = around
                        .iter_mut()
                        .rev()
                        .find(|(is_loop, _)| *is_loop || kind == "BreakStmt");
                    if let Some((_, was_left)) = of.filter(|(_, was_left)| !was_left) {
                        *was_left = true;
                        left += 1;
                    }
                }
                "VarDecl" => {
                    let id = n.get("id").and_then(Value::as_str);
                    let reads = |depth| children.iter().any(|c| carried.read_by(c, depth));
                    // What the size of an array reads is not in the tree
                    // (`char room[done + 1]`, then `sizeof room`).
                    if reads(Depth::Value) || types(n).any(code_in_type) {
                        carried.changed.extend(id);
                    } else if !number(type_of(n)) && reads(Depth::Beyond(None)) {
                        carried.beyond.extend(id);
                    }
                }
                _ => {}
            }
            past |= matches!(self.limit, Limit::LessOne(_))
                && change_of(n).is_some_and(|(v, _)| v == self.index);
            if !held
                && !past
                && let Some(p) = self.item(n, reach.own_bool)
                && !subscript_parts(n).is_some_and(|(p, _)| carried.read_by(p, Depth::Value))
            {
                out.push(p);
            }
            let (first, rest) = children.split_at(children.len().min(1));
            let under = |held: bool, first: &'a [Value]| {
                held || first.iter().any(|c| carried.read_by(c, Depth::Value))
            };
            let nodes =
                |part: &'a [Value], held: bool| part.iter().rev().map(move |c| Next::Node(c, held));
            match kind {
                "IfStmt" | "ConditionalOperator" | "BinaryConditionalOperator" => {
                    stack.extend(nodes(rest, under(held, first)));
                    stack.extend(nodes(first, held));
                }
                "BinaryOperator" if matches!(opcode(n), "&&" | "||") => {
                    stack.extend(nodes(rest, under(held, first)));
                    stack.extend(nodes(first, held));
                }
                "WhileStmt" | "SwitchStmt" => {
                    stack.push(Next::Out(Vec::new()));
                    stack.extend(nodes(rest, under(held, first)));
                    stack.push(Next::Into(kind == "WhileStmt"));
                    stack.extend(nodes(first, held));
                }
                "DoStmt" => {
                    stack.push(Next::Out(Vec::new()));
                    stack.extend(nodes(children, held));
                    stack.push(Next::Into(true));
                }
                "ForStmt" if children.len() > 4 => {
                    let stepped = stepped.contains(&std::ptr::from_ref(n));
                    let (reads, anew) = carried.enter(children, stepped);
                    let inner = held || reads;
                    stack.push(Next::Out(anew));
                    stack.push(Next::Node(&children[3], inner));
                    stack.push(Next::Node(&children[4], inner));
                    stack.push(Next::Into(true));
                    stack.extend(nodes(&children[..3], held));
                }
                // `sizeof s[i]` reads nothing.
                _ => {
                    let parts = children.iter().enumerate().rev();
                    stack.extend(parts.map(|(k, c)| Next::Node(c, held || !runs(n, k))));
                }
            }
        }
        out
    }
}

impl<'a> Bound<'a> {
    /// The pointer's variables when `n` is an item the loop reaches by its
    /// index: at it, or `below` it.
    fn item(&self, n: &'a Value, own_bool: bool) -> Option<Vec<&'a str>> {
        let (pointer, index) = subscript_parts(n)?;
        let at = exact_var(index, own_bool)
            .or_else(|| less_one(index, own_bool).filter(|_| self.below))?;
        (at == self.index).then(|| roots(pointer, FORWARD, own_bool))?
    }
}

/// The variable `i` of `i - 1`. One cut to a type narrower than `int` is
/// the variable's less one only when that is the variable's own type
/// (`uint8_t i = n - 1` for a `uint8_t n`, not for an `int n`).
fn less_one(e: &Value, own_bool: bool) -> Option<&str> {
    let less = uncast(e);
    let [i, one] = clang::children(less) else {
        return None;
    };
    let own = unqualified(type_of(uncast(i)));
    let mut cuts = casts(e).filter(|cast| narrows(cast, own_bool));
    (clang::kind(less) == "BinaryOperator"
        && opcode(less) == "-"
        && is_one(one)
        && cuts.all(|cut| unqualified(type_of(cut)) == own))
    .then(|| exact_var(i, own_bool))?
}

/// The casts around what [`uncast`] finds in `e`.
fn casts(e: &Value) -> impl Iterator<Item = &Value> {
    let cast = |e: &Value| matches!(clang::kind(e), "ImplicitCastExpr" | "CStyleCastExpr");
    std::iter::successors(Some(e), move |e| {
        let through = cast(e) || clang::kind(e) == "ParenExpr";
        clang::children(e).first().filter(|_| through)
    })
    .take(MAX_EXPR_NODES)
    .filter(move |e| cast(e))
}

/// The literal 1.
fn is_one(e: &Value) -> bool {
    let e = bare(e);
    clang::kind(e) == "IntegerLiteral" && e.get("value").and_then(Value::as_str) == Some("1")
}

/// A loop counting a variable down (`while (n--)`): the variable and what
/// its body changes.
struct Step<'a> {
    count: &'a str,
    changes: Vec<Change<'a>>,
    /// What the body declares: a pointer it steps starts over every turn
    /// (`const int *q = p; s += *q++;`).
    declared: Vec<&'a str>,
}

/// What one function's body does with its variables, gathered per node.
#[derive(Default)]
pub struct Uses<'a> {
    /// The project's functions: a call to any other is a library call.
    /// None: every call is.
    pub project: Option<&'a Project>,
    /// The file, or the body itself, has a `bool` of its own
    /// ([`own_bool`]).
    own_bool: bool,
    /// A local bound to an expression: (its id, the expression's variables
    /// (None when the expression was too large to read), the expression
    /// is one variable as it is).
    aliases: Vec<(&'a str, Option<Vec<&'a str>>, bool)>,
    /// A library function's count of a pointer: (pointer variables, count
    /// variables, unit).
    counts: Vec<(Vec<&'a str>, Vec<&'a str>, Unit)>,
    /// An end pointer `p + k`: (pointer variables, k).
    ends: Vec<(Vec<&'a str>, &'a str)>,
    /// A comparison of two counts anywhere (a capacity check).
    comparisons: Vec<(Vec<&'a str>, Vec<&'a str>)>,
    /// Loops bounding an index by a variable.
    bounds: Vec<Bound<'a>>,
    /// The `for` loops that change what their start gives a value in their
    /// step only, and that no `break` ends.
    stepped: Vec<&'a Value>,
    /// Loops counting a variable down.
    steps: Vec<Step<'a>>,
    /// Variables changed in place (`++`, `--`, `op=`, `&`), once per place.
    mutated: Vec<&'a str>,
    /// The automatic locals the body declares.
    declared: Vec<&'a str>,
    /// A value bound to a variable that is no pointer (a declaration or a
    /// store): (variable, what the value says of its sign: [`sign_of`]).
    starts: Vec<(&'a str, Sign<'a>)>,
    /// An unsigned variable added to another by `+=`: (raised, added).
    raised: Vec<(&'a str, &'a str)>,
    /// Variables that may go below what they were bound to: changed by
    /// `--` or by a compound assignment other than `+=` of a value that
    /// cannot be negative there ([`sign_of`]), or with their address
    /// taken (a store through it is unseen).
    lowered: Vec<&'a str>,
    /// The body has code in a type ([`code_in_type`]).
    hidden: bool,
    /// The body stores to a variable, or takes the address of one, in a way
    /// that does not say which ([`Target::Unseen`]), or does so in a type
    /// ([`Code::Stores`]): any variable may be changed there, so nothing
    /// in the body is evidence.
    unseen: bool,
    /// The parts of the nodes read so far that C never runs ([`runs`]).
    idle: BTreeSet<*const Value>,
    /// What each pointer variable is bound to, for [`Points`].
    binds: Vec<Bind<'a>>,
    /// The pointers put where they are not followed ([`places::kept`]).
    kept: Vec<Option<Vec<Aim<'a>>>>,
    /// Variables whose address is taken, whole or a part of them (`&p`,
    /// `&st.done`, an array used as a pointer), with the node that takes
    /// it: a store through the address (`*pp = TABLE`, `grow(&n)`)
    /// binds a pointer to anything and changes a count, unseen. No
    /// evidence comes through them, as through a variable bound to
    /// something else, unless every such node of a count is one of
    /// [`Uses::only_read`] ([`Uses::open_to_stores`]).
    addressed: Vec<(&'a str, &'a Value)>,
    /// The arguments library functions only read ([`READ_ONLY_ARGS`]),
    /// without parentheses and casts.
    only_read: Vec<&'a Value>,
    /// Pointer variables that may move back: changed by `--`, `-=` or `+=`
    /// a value that may be negative, or bound to a pointer read forward to
    /// nothing ([`As::Pointer`]: `q = p - 1`). No evidence comes through
    /// them, as through a variable bound to something else.
    backs: Vec<&'a str>,
    /// Pointers read as strings, and what has to hold of the index of the
    /// item the loop tested: where it starts, when the loop's own start
    /// does not say so ([`Uses::started_before`] and
    /// [`Uses::starts_at_or_above`] decide), and, when the loop stores
    /// through a pointer or calls a function, that its address is taken
    /// nowhere.
    strings: Vec<(Vec<&'a str>, Option<Walk<'a>>, Option<&'a str>)>,
    /// A loop that is a statement of a block, and the statements before it
    /// in that block: (loop, statements).
    before: Vec<(&'a Value, &'a [Value])>,
    /// Pointers read through: every variable of the pointer expression;
    /// None when it was too large to read.
    reads: Vec<Option<Vec<&'a str>>>,
    pairs: Vec<Pair<'a>>,
}

/// A pointer handed to a function with a count after it.
struct Pair<'a> {
    callee: &'a str,
    /// The pointer's argument index.
    at: usize,
    /// The variables of the two.
    pointer: Vec<&'a str>,
    count: Vec<&'a str>,
    /// The function and all the arguments.
    call: &'a [Value],
}

pub(super) fn opcode(n: &Value) -> &str {
    n.get("opcode").and_then(Value::as_str).unwrap_or("")
}

pub(super) fn cast_kind(n: &Value) -> &str {
    n.get("castKind").and_then(Value::as_str).unwrap_or("")
}

/// The type as written, or its desugared form when there is one.
pub(super) fn type_of(n: &Value) -> &str {
    clang::qual_type(n).map_or("", |(q, d)| d.unwrap_or(q))
}

/// [`type_of`] with C's own truth type as `_Bool`, however clang writes
/// it: `bool` in C23, and where `<stdbool.h>` is read and clang has had a
/// remark to make on the file, one turned off too. A type the program
/// names `bool` itself (`typedef enum { false, true } bool;`) is written
/// with the same word and holds any number, so where the file has one
/// (`own_bool`: [`own_bool()`]) no `bool` is taken for `_Bool`. The node
/// does not say which of the two it is: clang gives the program's own the
/// id of its declaration (`typeAliasDeclId`) only where its name was
/// written, not behind a pointer (`*q` for a `boolp q` of `typedef enum {
/// .. } bool, *boolp;`) nor through `typeof`. Another name for either
/// (`typedef bool flag_t`) has an id too, and is not taken for `_Bool`.
fn value_type(n: &Value, own_bool: bool) -> &str {
    let ty = type_of(n);
    let named = n
        .get("type")
        .is_some_and(|t| t.get("typeAliasDeclId").is_some());
    match unqualified(ty).as_str() {
        "_Bool" => "_Bool",
        "bool" if !named && !own_bool => "_Bool",
        _ => ty,
    }
}

/// What a program's own type named `bool` may hold ([`own_bool`]).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum OwnBool {
    /// There is none.
    #[default]
    None,
    /// Any number of its kind (`typedef enum { no, yes, maybe } bool;`).
    Number,
    /// Something else (`typedef struct { int *at; } bool;`).
    Other,
}

/// A declaration in `n`, or `n` itself, makes `bool` a type of the
/// program's own, not another name for C's (`typedef _Bool bool;`).
pub fn own_bool(n: &Value) -> OwnBool {
    let mut own = OwnBool::None;
    let mut stack = vec![n];
    while let Some(n) = stack.pop() {
        let children = clang::children(n);
        if clang::kind(n) == "TypedefDecl" && clang::name(n) == Some("bool") {
            let of_c = children.first().is_some_and(|ty| {
                clang::kind(ty) == "BuiltinType" && matches!(type_of(ty), "_Bool" | "bool")
            });
            // The type behind its other names.
            let mut ty = n;
            while let ("TypedefDecl" | "ElaboratedType" | "TypedefType" | "QualType", Some(of)) =
                (clang::kind(ty), clang::children(ty).last())
            {
                ty = of;
            }
            own = own.max(match clang::kind(ty) {
                _ if of_c => OwnBool::None,
                "BuiltinType" | "EnumType" => OwnBool::Number,
                _ => OwnBool::Other,
            });
        }
        stack.extend(children);
    }
    own
}

pub(super) fn is_pointer(n: &Value) -> bool {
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

/// A number: no pointer, struct, array or type not known here.
pub(super) fn number(ty: &str) -> bool {
    let ty = unqualified(ty);
    ty.starts_with("enum ")
        || ty.split(' ').all(|w| {
            matches!(
                w,
                "char"
                    | "signed"
                    | "unsigned"
                    | "short"
                    | "int"
                    | "long"
                    | "float"
                    | "double"
                    | "_Bool"
                    | "bool"
                    | "__int128"
            )
        })
}

/// Who holds a value of type `ty` may store through it: a pointer to what
/// is not `const` at one level at least (`char *`, `const char **`), and a
/// struct handed over whole, which may hold one.
pub(super) fn may_store(ty: &str) -> bool {
    match ty.rsplit_once('*') {
        _ if ty.contains('(') => true,
        // What stands after the last `*` qualifies the value itself.
        Some((to, _)) => to
            .split('*')
            .any(|level| !level.split_whitespace().any(|w| w == "const")),
        None => !number(ty),
    }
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

/// `e` without parentheses and any cast, written or not.
fn uncast(mut e: &Value) -> &Value {
    for _ in 0..MAX_EXPR_NODES {
        e = bare(e);
        match clang::children(e).first() {
            Some(inner) if clang::kind(e) == "CStyleCastExpr" => e = inner,
            _ => break,
        }
    }
    e
}

/// The variables `e` is made of, read as `how`; None past
/// [`MAX_EXPR_NODES`] nodes.
fn roots(e: &Value, how: As, own_bool: bool) -> Option<Vec<&str>> {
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
                    As::Pointer { bitcast, .. } => {
                        matches!(
                            cast_kind(n),
                            "LValueToRValue" | "NoOp" | "ArrayToPointerDecay"
                        ) || (bitcast && cast_kind(n) == "BitCast")
                    }
                    As::Count => !narrows(n, own_bool),
                };
                if follow {
                    stack.extend(children.first());
                }
            }
            // An explicit pointer cast may change the item's size.
            "CStyleCastExpr" if how == As::Count && !narrows(n, own_bool) => {
                stack.extend(children.first());
            }
            "DeclRefExpr" => {
                if let Some(target) = n.get("referencedDecl")
                    && matches!(clang::kind(target), "VarDecl" | "ParmVarDecl")
                    && let Some(id) = target.get("id").and_then(Value::as_str)
                {
                    out.push(id);
                }
            }
            "UnaryOperator" if matches!(opcode(n), "++" | "--") => {
                if opcode(n) == "--" && matches!(how, As::Pointer { forward: true, .. }) {
                    return None;
                }
                stack.extend(children.first());
            }
            "BinaryOperator" => match (how, opcode(n)) {
                (As::Pointer { forward, .. }, "+") => {
                    if forward
                        && children
                            .iter()
                            .any(|c| !is_pointer(c) && !nonnegative(c, own_bool))
                    {
                        return None;
                    }
                    stack.extend(children.iter().filter(|c| is_pointer(c)));
                }
                (As::Pointer { forward: true, .. }, "-") if is_pointer(n) => return None,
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

/// An integer added to a pointer that cannot be negative: a literal
/// ([`forward_literal`]), or a value of an unsigned type (`size_t`) or a
/// truth value, and no negative number made large on the way ([`upward`]).
/// `p + off` for an `int off` may point before `p`.
fn nonnegative(e: &Value, own_bool: bool) -> bool {
    let e = bare(e);
    forward_literal(e)
        || ((type_of(e).starts_with("unsigned ") || value_type(e, own_bool) == "_Bool")
            && upward(e, own_bool))
}

/// An integer literal no larger than a `long`: `p + 0xfffffffffffffff0ul` is
/// 16 before `p`.
fn forward_literal(e: &Value) -> bool {
    clang::kind(e) == "IntegerLiteral"
        && e.get("value")
            .and_then(Value::as_str)
            .is_some_and(|v| v.parse::<i64>().is_ok())
}

/// Nothing in the arithmetic of `e` makes a negative number, taking each
/// value it reads for what its type says: a signed one may be negative
/// (`(size_t)from` for an `int from`), and so may a difference of two
/// numbers (`off - 1`), `-n` and `~n`. The distance between two pointers is
/// taken for a step forward (`(size_t)(end - s)`), and so is the size of
/// something less one (`sizeof("ab") - 1`). A variable is not followed to
/// what it was given. None past [`MAX_EXPR_NODES`] nodes, and for a kind
/// not listed.
fn upward(e: &Value, own_bool: bool) -> bool {
    let mut stack = vec![e];
    let mut nodes = 0usize;
    while let Some(n) = stack.pop() {
        nodes += 1;
        let children = clang::children(n);
        let by_type = || unsigned(value_type(n, own_bool));
        let good = nodes <= MAX_EXPR_NODES
            && match clang::kind(n) {
                "ParenExpr" | "ConstantExpr" => {
                    stack.extend(children);
                    true
                }
                "ImplicitCastExpr" | "CStyleCastExpr" => match cast_kind(n) {
                    "LValueToRValue" | "FunctionToPointerDecay" => by_type(),
                    _ if !by_type() && !wide(value_type(n, own_bool)) => false,
                    // One made a truth value is no negative.
                    "IntegralToBoolean" | "PointerToBoolean" | "FloatingToBoolean" => true,
                    // `(int)n` for a `size_t n`: a large one is negative.
                    _ => {
                        let from = children
                            .first()
                            .map_or("", |from| value_type(from, own_bool));
                        stack.extend(children);
                        by_type() || !(wide(from) && unsigned(from))
                    }
                },
                "IntegerLiteral" => forward_literal(n),
                "UnaryExprOrTypeTraitExpr" | "OffsetOfExpr" => true,
                "CharacterLiteral" => n
                    .get("value")
                    .and_then(Value::as_u64)
                    .is_some_and(|c| c < 128),
                "BinaryOperator" => match opcode(n) {
                    "-" => {
                        children.iter().all(is_pointer)
                            || matches!(children, [size, one] if takes_a_byte(size) && is_one(one))
                    }
                    // `c & 7` holds no more than the 7.
                    "&" if children.iter().any(|c| forward_literal(bare(c))) => true,
                    // `at & 0xfffffffffffffff0ul` is no more than `at`.
                    "&" if matches!(children, [_, mask] if clang::kind(bare(mask)) == "IntegerLiteral") =>
                    {
                        stack.extend(children.first());
                        true
                    }
                    "+" | "*" | "/" | "%" | "&" | "|" | "^" | "<<" | ">>" => {
                        stack.extend(children);
                        true
                    }
                    "=" | "," => {
                        stack.extend(children.get(1));
                        true
                    }
                    // A comparison is 0 or 1.
                    _ => true,
                },
                "ConditionalOperator" => {
                    stack.extend(children.iter().skip(1));
                    true
                }
                "UnaryOperator" => match opcode(n) {
                    "!" => true,
                    // The value before `n--`; `--n` is `n - 1`.
                    "--" => n.get("isPostfix").and_then(Value::as_bool) == Some(true) && by_type(),
                    "-" | "~" => false,
                    "+" | "__extension__" => {
                        stack.extend(children);
                        true
                    }
                    _ => by_type(),
                },
                "DeclRefExpr" | "MemberExpr" | "ArraySubscriptExpr" | "CallExpr" => by_type(),
                // What the variable holds after `at += from`.
                "CompoundAssignOperator" => {
                    stack.extend(children.get(1));
                    opcode(n) != "-=" && by_type()
                }
                _ => false,
            };
        if !good {
            return false;
        }
    }
    true
}

/// The `sizeof` of a number, a pointer or an array of those with a written
/// number of items: at least 1. A struct may have no members, which GNU C
/// gives the size 0.
fn takes_a_byte(e: &Value) -> bool {
    let e = bare(e);
    if e.get("name").and_then(Value::as_str) != Some("sizeof") {
        return false;
    }
    let of = e.get("argType");
    let of = of.or_else(|| clang::children(e).first()?.get("type"));
    let Some(ty) = of.and_then(|ty| forms(ty).last()) else {
        return false;
    };
    let (item, sizes) = ty.split_once('[').unwrap_or((ty, "1]"));
    let mut sizes = sizes.trim_end_matches(']').split("][");
    (number(item) || item.contains('*'))
        && sizes.all(|size| size.parse::<u64>().is_ok_and(|size| size > 0))
}

/// An unsigned integer type (`size_t` desugars to `unsigned long`).
fn unsigned(ty: &str) -> bool {
    let ty = unqualified(ty);
    ty == "unsigned" || ty.starts_with("unsigned ") || ty == "_Bool"
}

/// An integer type of `int` or wider. A narrower signed one (`signed
/// char`, `short`) holds a negative number after 127 or 32767 steps up
/// from zero; a type not listed here is taken for one.
fn wide(ty: &str) -> bool {
    matches!(
        unqualified(ty).as_str(),
        "int" | "unsigned int" | "long" | "unsigned long" | "long long" | "unsigned long long"
    )
}

/// What a value says of its sign where it is stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Sign<'a> {
    /// An integer literal still zero or above after every store and cast
    /// on the way.
    Literal,
    /// A `_Bool`, 0 or 1, that no cast on the way turns signed.
    Truth,
    /// One variable of an unsigned type as it is, that no cast on the way
    /// turns signed: what it holds is for
    /// [`Uses::starts_at_or_above`].
    Variable(&'a str),
    /// Anything else: it may be negative, or a negative made large. That
    /// is every other unsigned expression too, whose type says nothing of
    /// what went into it (`base + from` for an `int from`, `off - 1`,
    /// `-1UL`, `(size_t)from + 0u`, a function's result, a field).
    Unknown,
}

/// An integer type narrower than `int` that turns no value up to 127
/// negative (`_Bool` makes it 1).
fn narrow(ty: &str) -> bool {
    matches!(
        ty,
        "char" | "signed char" | "unsigned char" | "short" | "unsigned short" | "_Bool"
    )
}

/// The sign of a value stored to an index of type `to` ([`Sign`]), read
/// through parentheses and every cast on the way, written or not:
/// `(size_t)from` for an `int from` is a negative number made large, and
/// `int i = n` for a `size_t n` a large one made negative. An assignment
/// is on the way as a cast to the type of its left side is, its value the
/// one it stores (`i = j = 0`). A literal 0 counts whatever it goes
/// through. Another counts when every type on the way is one known here,
/// up to 127, or up to `INT_MAX` when all are [`wide`], and every
/// assignment stores to a variable: a bit field holds less than its type
/// says and clang does not show it where it is used (`i = f.on = 1` for
/// an `int on : 1` is -1), and an enum or a `_BitInt(4)` may hold less
/// than an `int`. One stored through an assignment counts only for an
/// unsigned index or a [`wide`] one, so that the chain brings back no
/// `signed char` index, which may come round below zero (one started by a
/// literal alone counts all the same: a limit the docs name).
fn sign_of<'a>(e: &'a Value, to: &str, own_bool: bool) -> Sign<'a> {
    let mut e = e;
    let mut chained = false;
    let (mut unsigned_way, mut wide_way, mut kept) = (true, true, true);
    let mut steps = 0;
    loop {
        let assignment = clang::kind(e) == "BinaryOperator" && opcode(e) == "=";
        if !assignment
            && !matches!(
                clang::kind(e),
                "ParenExpr" | "ImplicitCastExpr" | "CStyleCastExpr"
            )
        {
            break;
        }
        chained |= assignment;
        let children = clang::children(e);
        let ty = unqualified(value_type(e, own_bool));
        unsigned_way &= unsigned(&ty);
        wide_way &= wide(&ty);
        kept &= (wide(&ty) || narrow(&ty))
            && (!assignment || children.first().and_then(stored).is_some());
        steps += 1;
        let inner = if assignment {
            children.get(1)
        } else {
            children.first()
        };
        match inner {
            Some(inner) if steps < MAX_EXPR_NODES => e = inner,
            _ => return Sign::Unknown,
        }
    }
    if clang::kind(e) == "IntegerLiteral" {
        let value = e
            .get("value")
            .and_then(Value::as_str)
            .and_then(|v| v.parse::<u64>().ok());
        let counts = !chained || unsigned(to) || wide(to);
        let held = |v: u64| v == 0 || (kept && (v <= 127 || (wide_way && v <= i32::MAX as u64)));
        return match value {
            Some(v) if counts && held(v) => Sign::Literal,
            _ => Sign::Unknown,
        };
    }
    match value_type(e, own_bool) {
        _ if !unsigned_way => Sign::Unknown,
        "_Bool" => Sign::Truth,
        ty if unsigned(ty) => stored(e).map_or(Sign::Unknown, Sign::Variable),
        _ => Sign::Unknown,
    }
}

/// A pointer read for evidence: forward only ([`As::Pointer`]).
const FORWARD: As = As::Pointer {
    bitcast: false,
    forward: true,
};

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
pub(super) fn deref_base(lvalue: &Value) -> Option<&Value> {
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

/// `e` follows a pointer: not an array used in place (`done[0]`), whose
/// items are a part of it.
pub(super) fn follows(e: &Value) -> bool {
    deref_base(e).is_some_and(|base| is_pointer(base) && cast_kind(base) != "ArrayToPointerDecay")
}

/// What the place `e` is a part of: the variable (`st` for `st.part.done`,
/// `seen` for `seen[k]`) or what the last pointer on the way leads to
/// (`p[i]` for `p[i].x`).
pub(super) fn base_of(mut e: &Value) -> &Value {
    for _ in 0..MAX_EXPR_NODES {
        if follows(e) || clang::kind(e) == "DeclRefExpr" {
            break;
        }
        match deref_base(e).or(clang::children(e).first()) {
            Some(inner) => e = inner,
            None => break,
        }
    }
    e
}

/// How far an expression reads what it names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Depth<'a> {
    /// Its address only, which nothing changes (`tmp + 4` for an array,
    /// `&st.done`).
    Address,
    /// Its value.
    Value,
    /// What a pointer in it leads to as well: the item by this variable, or
    /// anything.
    Beyond(Option<&'a str>),
}

/// The variables `e` reads, read itself to the `depth` asked for, each with
/// the depth it is read to (a number leads nowhere), and whether `e`
/// follows any pointer or calls a function, which may follow what it is
/// handed. With `indexes`, those of the subscripts too, which only choose an
/// item. None past [`MAX_EXPR_NODES`] nodes.
fn names<'a>(
    e: &'a Value,
    depth: Depth<'a>,
    indexes: bool,
    own_bool: bool,
) -> Option<(Vec<(&'a str, Depth<'a>)>, bool)> {
    let mut out = Vec::new();
    let mut follow = false;
    let mut stack = vec![(e, depth)];
    let mut nodes = 0usize;
    while let Some((n, depth)) = stack.pop() {
        nodes += 1;
        if nodes > MAX_EXPR_NODES {
            return None;
        }
        let kind = clang::kind(n);
        if kind == "DeclRefExpr" {
            let depth = match depth {
                Depth::Beyond(_) if number(type_of(n)) => Depth::Value,
                depth => depth,
            };
            out.extend(
                stored(n)
                    .filter(|_| depth != Depth::Address)
                    .map(|v| (v, depth)),
            );
            continue;
        }
        let there = follows(n) || matches!(kind, "CallExpr" | "AtomicExpr");
        follow |= there;
        let base = deref_base(n);
        let address =
            cast_kind(n) == "ArrayToPointerDecay" || (kind == "UnaryOperator" && opcode(n) == "&");
        let inner = match depth {
            // The address of an item is the pointer to it and the index.
            Depth::Address if there => Depth::Value,
            Depth::Address if base.is_some() => Depth::Address,
            Depth::Address if matches!(kind, "ParenExpr" | "MemberExpr") => Depth::Address,
            Depth::Address | Depth::Value if address => Depth::Address,
            Depth::Address => Depth::Value,
            Depth::Value if there => {
                Depth::Beyond(subscript_parts(n).and_then(|(_, index)| exact_var(index, own_bool)))
            }
            _ => depth,
        };
        for child in clang::children(n) {
            let on_the_way = base.is_some_and(|base| std::ptr::eq(base, child));
            if on_the_way && cast_kind(child) == "ArrayToPointerDecay" {
                // An array used in place: no pointer to it is made.
                stack.extend(clang::children(child).first().map(|array| (array, inner)));
            } else if on_the_way || kind != "ArraySubscriptExpr" {
                stack.push((child, inner));
            } else if indexes {
                stack.push((child, Depth::Value));
            }
        }
    }
    Some((out, follow))
}

/// `e` reads an item through a pointer somewhere (or is too large to
/// tell).
fn reads_item(e: &Value) -> bool {
    let mut stack = vec![e];
    let mut nodes = 0usize;
    while let Some(n) = stack.pop() {
        nodes += 1;
        if nodes > MAX_EXPR_NODES || deref_base(n).is_some() {
            return true;
        }
        stack.extend(clang::children(n));
    }
    false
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
pub(super) fn stored(lhs: &Value) -> Option<&str> {
    let lhs = bare(lhs);
    if clang::kind(lhs) != "DeclRefExpr" {
        return None;
    }
    let target = lhs.get("referencedDecl")?;
    matches!(clang::kind(target), "VarDecl" | "ParmVarDecl")
        .then(|| target.get("id").and_then(Value::as_str))
        .flatten()
}

/// A cast that keeps no number past what a type narrower than `int` holds:
/// `(unsigned char)n` for a `size_t n` counts to 255 at most, whatever n
/// is. One to `int` is taken for the number itself (`(int)n`); a `float`
/// holds every number up to 2^24 only (`i < (float)n`). A type not known
/// here (an enum, which may be packed, one the program names `bool`, a
/// `_BitInt(4)`) may hold less than an `int`, so another number cast to it
/// is cut short.
fn narrows(cast: &Value, own_bool: bool) -> bool {
    let of = |e: &Value| unqualified(value_type(e, own_bool));
    let width = |ty: &str| match ty {
        "_Bool" => Some(0),
        "char" | "signed char" | "unsigned char" => Some(1),
        "short" | "unsigned short" => Some(2),
        "float" => Some(3),
        "double" | "long double" | "__int128" | "unsigned __int128" => Some(4),
        _ if wide(ty) || ty.contains('*') => Some(4),
        _ => None,
    };
    clang::children(cast).first().is_some_and(|from| {
        let (from, to) = (of(from), of(cast));
        width(&to).map_or(from != to, |to| to < width(&from).unwrap_or(4))
    })
}

/// One variable as it is, through parentheses and casts (`n`,
/// `(size_t)n`), not `n - 1` nor a cast that cuts it short ([`narrows`]).
pub(super) fn exact_var(e: &Value, own_bool: bool) -> Option<&str> {
    let mut e = e;
    for _ in 0..MAX_EXPR_NODES {
        match clang::kind(e) {
            "ParenExpr" => {}
            "ImplicitCastExpr" | "CStyleCastExpr" if narrows(e, own_bool) => return None,
            "ImplicitCastExpr" | "CStyleCastExpr" => {}
            _ => break,
        }
        e = clang::children(e).first()?;
    }
    stored(e)
}

/// The index a subscript is by, when it is one variable as it is: the
/// variable and whether its type is unsigned. A written cast is not the
/// variable as it is (`s[(size_t)at]` for an `int at`, `s[(int)n]` for a
/// `size_t n`: either may lie before `s`).
fn index_of(e: &Value) -> Option<Index<'_>> {
    let e = bare(e);
    Some(Index {
        var: stored(e)?,
        unsigned: unsigned(type_of(e)),
        wide: wide(type_of(e)),
    })
}

/// A library count: `n` in bytes, or `n * sizeof(T)` (either order).
fn count_of(size: &Value, own_bool: bool) -> Option<(Vec<&str>, Unit)> {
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
            let count = roots(other, As::Count, own_bool)?;
            return Some((count, Unit::TimesSizeOf(unqualified(ty))));
        }
        return None;
    }
    Some((roots(size, As::Count, own_bool)?, Unit::Bytes))
}

/// The item an item read names, read forward ([`FORWARD`]): the pointer's
/// variables and the index of a subscript by one variable (`*p`, `p[0]`,
/// `p->x`; `s[i]`, `*(s + i)`), through the item stored on the way
/// (`(c = *s++)`). A subscript by anything else names no item: `q[-1]`
/// lies before the pointer and `q[1]` past the item it is at.
fn item_of(e: &Value, own_bool: bool) -> Option<(Vec<&str>, Option<Index<'_>>)> {
    let e = if clang::kind(e) == "BinaryOperator" && opcode(e) == "=" {
        bare(clang::children(e).get(1)?)
    } else {
        e
    };
    if !is_subscript(e) {
        return Some((roots(deref_base(e)?, FORWARD, own_bool)?, None));
    }
    let (pointer, index) = subscript_parts(e)?;
    let p = roots(pointer, FORWARD, own_bool)?;
    if is_zero(index) {
        return Some((p, None));
    }
    Some((p, Some(index_of(index)?)))
}

/// A loop condition that ends at a string's NUL and nowhere else: an item
/// of one pointer tested alone (`*p`, `s[i]`, `(c = *s++)`) or compared
/// unequal to zero (`*p != '\0'`). The item ([`item_of`]).
fn nul_test(cond: &Value, own_bool: bool) -> Option<(Vec<&str>, Option<Index<'_>>)> {
    let e = bare(cond);
    if let Some(item) = item_of(e, own_bool) {
        return Some(item);
    }
    let children = clang::children(e);
    if clang::kind(e) != "BinaryOperator" || opcode(e) != "!=" {
        return None;
    }
    let (lhs, rhs) = (children.first()?, children.get(1)?);
    if is_zero(rhs) {
        item_of(bare(lhs), own_bool)
    } else if is_zero(lhs) {
        item_of(bare(rhs), own_bool)
    } else {
        None
    }
}

/// The two sides of a subscript, written `p[i]`, `i[p]` or `*(p + i)`.
fn subscript_sides(n: &Value) -> Option<&[Value]> {
    let children = clang::children(n);
    match clang::kind(n) {
        "ArraySubscriptExpr" => Some(children),
        "UnaryOperator" if opcode(n) == "*" => {
            let sum = bare(children.first()?);
            (clang::kind(sum) == "BinaryOperator" && opcode(sum) == "+")
                .then(|| clang::children(sum))
        }
        _ => None,
    }
}

/// `n` is written as a subscript (`p[i]`, `i[p]`, `*(p + i)`), whatever
/// its index.
fn is_subscript(n: &Value) -> bool {
    subscript_sides(n).is_some()
}

/// The pointer and the index of a subscript.
pub(super) fn subscript_parts(n: &Value) -> Option<(&Value, &Value)> {
    let parts = subscript_sides(n)?;
    let at = parts.iter().position(is_pointer)?;
    Some((&parts[at], parts.get(1 - at.min(1))?))
}

/// What a statement (a `for` loop's start, the statement before a loop)
/// does to `var` ([`Start`]), read up to [`MAX_EXPR_NODES`] nodes. It
/// gives a start when every store to `var` is of a value that cannot be
/// negative, or of a variable that is yet to be looked at ([`sign_of`]),
/// nothing else changes it there (`++`, `--`, a
/// compound assignment, `&`), and one store at least is at a place the
/// statement always runs: reached from it through declarations,
/// parentheses, casts, `,` and `=` only (`int i = 0`, `i = 0, k = 1`,
/// `i = j = 0`). A store under `&&`, `||` or `?:` may not run and one
/// inside `sizeof` never does (`flag && (i = 0)`): the index keeps what
/// it had.
fn start_in<'a>(stmt: &'a Value, var: &str, own_bool: bool) -> Start<'a> {
    let (mut given, mut touched, mut literal) = (false, false, true);
    let mut from = Vec::new();
    // (node, every node from the statement down to it always runs its
    // parts)
    let mut stack = vec![(stmt, true)];
    let mut nodes = 0usize;
    while let Some((n, always)) = stack.pop() {
        nodes += 1;
        if nodes > MAX_EXPR_NODES {
            return Start::Unknown;
        }
        let children = clang::children(n);
        let to_var = |e: Option<&Value>| e.and_then(stored) == Some(var);
        // The value stored to `var` here; its type is the assignment's or
        // the declaration's own.
        let value = match clang::kind(n) {
            "VarDecl" if n.get("id").and_then(Value::as_str) == Some(var) => {
                Some(children.first().filter(|_| n.get("init").is_some()))
            }
            "BinaryOperator" if opcode(n) == "=" && to_var(children.first()) => {
                Some(children.get(1))
            }
            "CompoundAssignOperator" if to_var(children.first()) => return Start::Unknown,
            "UnaryOperator"
                if matches!(opcode(n), "++" | "--" | "&") && to_var(children.first()) =>
            {
                return Start::Unknown;
            }
            _ => None,
        };
        if let Some(value) = value {
            match value.map_or(Sign::Unknown, |v| sign_of(v, type_of(n), own_bool)) {
                Sign::Literal => {}
                Sign::Truth => literal = false,
                Sign::Variable(v) => {
                    literal = false;
                    from.push(v);
                }
                Sign::Unknown => return Start::Unknown,
            }
            touched = true;
            given |= always;
        }
        let always = always && runs_its_parts(n);
        stack.extend(children.iter().map(|c| (c, always)));
    }
    match (given, touched) {
        (true, _) if literal => Start::Literal,
        (true, _) => Start::Variables(from),
        (false, false) => Start::Untouched,
        (false, true) => Start::Unknown,
    }
}

/// Running `n` runs every part of it: a declaration, parentheses, a cast,
/// `,` and `=`, not a choice (`&&`, `||`, `?:`) nor a `sizeof`.
fn runs_its_parts(n: &Value) -> bool {
    match clang::kind(n) {
        "DeclStmt" | "VarDecl" | "ParenExpr" | "ImplicitCastExpr" | "CStyleCastExpr" => true,
        "BinaryOperator" => matches!(opcode(n), "=" | ","),
        _ => false,
    }
}

/// A declaration that leaves `var` alone, whatever it declares: variables
/// only (a label or a `case` on it lets a jump in), `var` neither one of
/// them nor named in it, and nothing in it clang's tree may keep from
/// view: a statement expression, which holds any statement, and code in a
/// type ([`code_in_type`]). Read up to [`MAX_EXPR_NODES`] nodes.
fn only_declares(stmt: &Value, var: &str) -> bool {
    if clang::kind(stmt) != "DeclStmt" {
        return false;
    }
    let mut stack: Vec<&Value> = clang::children(stmt).iter().collect();
    if stack.iter().any(|d| clang::kind(d) != "VarDecl") {
        return false;
    }
    let mut nodes = 0usize;
    while let Some(n) = stack.pop() {
        nodes += 1;
        let id = match clang::kind(n) {
            "StmtExpr" => return false,
            "VarDecl" => n.get("id"),
            "DeclRefExpr" => n.get("referencedDecl").and_then(|t| t.get("id")),
            _ => None,
        };
        if nodes > MAX_EXPR_NODES
            || id.and_then(Value::as_str) == Some(var)
            || types(n).any(code_in_type)
        {
            return false;
        }
        stack.extend(clang::children(n));
    }
    true
}

/// The types a node carries: its own and, for `sizeof (int[n])`, the one it
/// is asked about.
fn types(n: &Value) -> impl Iterator<Item = &Value> {
    ["type", "argType"].into_iter().filter_map(|key| n.get(key))
}

/// A node of this kind carries the type of what it names or is made of,
/// which another node wrote and ran the code of, or declares a function,
/// whose parameters run none. Any other kind may write a type itself: a
/// declaration, a cast, `sizeof`, a compound literal, `va_arg`.
fn repeats_type(kind: &str) -> bool {
    matches!(
        kind,
        "DeclRefExpr"
            | "ImplicitCastExpr"
            | "ParenExpr"
            | "UnaryOperator"
            | "BinaryOperator"
            | "CompoundAssignOperator"
            | "ConditionalOperator"
            | "BinaryConditionalOperator"
            | "OpaqueValueExpr"
            | "ArraySubscriptExpr"
            | "MemberExpr"
            | "CallExpr"
            | "InitListExpr"
            | "ImplicitValueInitExpr"
            | "StmtExpr"
            | "GenericSelectionExpr"
            | "ChooseExpr"
            | "FunctionDecl"
            | "ParmVarDecl"
    )
}

/// The ways clang writes a type (`qualType`, `desugaredQualType`).
fn forms(ty: &Value) -> impl Iterator<Item = &str> {
    ["qualType", "desugaredQualType"]
        .into_iter()
        .filter_map(|form| ty.get(form).and_then(Value::as_str))
}

/// A type (clang's `type` or `argType`) with an expression in it, which
/// may store to anything and is no node of the tree: the size of an array
/// that is no number (`int[((i = from) & 7) + 1]`), or a `typeof`.
fn code_in_type(ty: &Value) -> bool {
    forms(ty).any(has_code)
}

/// The text of a type has an expression in it ([`code_in_type`]).
fn has_code(text: &str) -> bool {
    text.contains("typeof")
        || text.split('[').skip(1).any(|size| {
            size.split(']')
                .next()
                .is_none_or(|size| !size.bytes().all(|b| b.is_ascii_digit()))
        })
}

/// What the expression in a type may do, from the least to the most.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Code {
    /// Nothing but read (`int[n + 1]`), or there is none.
    Reads,
    /// Call a function (`char[strlen(s) + 1]`), which may store through a
    /// pointer.
    Calls,
    /// Store to a variable or take the address of one (`int[(done = 1)]`,
    /// `int[next(&i)]`).
    Stores,
}

/// The most the expression in a type may do ([`Code`]). C runs only the
/// size of an array: a type that comes to no array of such a size runs
/// nothing, whatever stands in its `typeof` (`typeof(next(x)) y`).
fn code_in(ty: &Value) -> Code {
    let plain = ty
        .get("desugaredQualType")
        .and_then(Value::as_str)
        .is_some_and(|text| !has_code(text));
    if plain || !code_in_type(ty) {
        return Code::Reads;
    }
    forms(ty).map(code_of).max().unwrap_or(Code::Reads)
}

/// [`code_in`] by the text of a type, from its first array size or `typeof`
/// on: an operator that stores, an address or a statement expression, and a
/// `(` after what may be a function: a word that is no `sizeof` or the
/// like, a `]`, or a `)` that ends no cast to a number (`(size_t)(n + 1)`).
fn code_of(text: &str) -> Code {
    let word = |c: char| c.is_alphanumeric() || c == '_';
    let operator = |c: char| "=!<>+-*/%&|^~".contains(c);
    let from = [text.find('['), text.find("typeof")];
    let from = from.into_iter().flatten().min().unwrap_or(text.len());
    let mut rest = &text[from..];
    let mut code = Code::Reads;
    let mut before = "";
    // What follows the last `(`, while nothing but words does: what a `)`
    // closes is a cast to a number only then, and each word is read once.
    let mut words: Option<&str> = None;
    while let Some(c) = rest.chars().next() {
        let run = |of: &dyn Fn(char) -> bool| rest.find(|c| !of(c)).unwrap_or(rest.len());
        let len = match c {
            '"' | '\'' => literal_len(rest, c),
            _ if word(c) => run(&word),
            _ if operator(c) => run(&operator),
            _ => c.len_utf8(),
        };
        let (token, after) = rest.split_at(len);
        let does = match token {
            "==" | "!=" | "<=" | ">=" => Code::Reads,
            "{" | ";" => Code::Stores,
            "(" if !matches!(
                before,
                "" | "sizeof"
                    | "alignof"
                    | "_Alignof"
                    | "__alignof"
                    | "__alignof__"
                    | "typeof"
                    | "__typeof"
                    | "__typeof__"
                    | "typeof_unqual"
            ) =>
            {
                Code::Calls
            }
            _ if !operator(c) => Code::Reads,
            // `n & 7` has a space after it, `&n` has none.
            _ if token.ends_with('&') && !after.starts_with(' ') => Code::Stores,
            _ if ["=", "++", "--"].iter().any(|s| token.contains(s)) => Code::Stores,
            _ => Code::Reads,
        };
        code = code.max(does);
        let cast = match token {
            "(" => {
                words = Some(after);
                false
            }
            ")" => words.take().is_some_and(|group| {
                let group = &group[..group.len() - rest.len()];
                number(group) || (group.ends_with("_t") && group.chars().all(word))
            }),
            _ => {
                words = words.filter(|_| word(c) || c == ' ');
                false
            }
        };
        if !token.trim().is_empty() {
            let callee = word(c) || matches!(token, ")" | "]");
            before = if callee && !cast { token } else { "" };
        }
        rest = after;
    }
    code
}

/// The length of the string or character literal `text` starts with, its
/// quotes with it.
fn literal_len(text: &str, quote: char) -> usize {
    let mut escaped = false;
    for (at, c) in text.char_indices().skip(1) {
        match c {
            _ if escaped => escaped = false,
            '\\' => escaped = true,
            _ if c == quote => return at + c.len_utf8(),
            _ => {}
        }
    }
    text.len()
}

/// `n` stores to a variable or takes its address by an expression that does
/// not say which ([`Target::Unseen`]).
fn touches_unseen(n: &Value, children: &[Value]) -> bool {
    let touches = match clang::kind(n) {
        "UnaryOperator" => matches!(opcode(n), "++" | "--" | "&"),
        "BinaryOperator" => opcode(n) == "=",
        "CompoundAssignOperator" => true,
        "ImplicitCastExpr" => cast_kind(n) == "ArrayToPointerDecay",
        "CallExpr" => return callee(children) == Some("__builtin_addressof"),
        _ => false,
    };
    touches
        && children
            .first()
            .is_some_and(|place| matches!(target(place), Target::Unseen))
}

/// C runs part `k` of `n` at some time when it runs `n`: not the operand of
/// `sizeof` or `offsetof`, nor what `_Generic` only takes the type of and
/// the expressions it does not choose, nor those of
/// `__builtin_choose_expr` and the arguments of [`NEVER_RUN`].
fn runs(n: &Value, k: usize) -> bool {
    let children = clang::children(n);
    match clang::kind(n) {
        "UnaryExprOrTypeTraitExpr" | "OffsetOfExpr" | "TypeTraitExpr" => false,
        "GenericSelectionExpr" => {
            let chosen = children.get(k).and_then(|c| c.get("selected"));
            chosen.and_then(Value::as_bool) == Some(true)
        }
        "ChooseExpr" => {
            let constant = children.first().and_then(|c| c.get("value"));
            match constant.and_then(Value::as_str) {
                Some("0") => k == 2,
                Some(_) => k == 1,
                None => false,
            }
        }
        "CallExpr" => k == 0 || !callee(children).is_some_and(|f| NEVER_RUN.contains(&f)),
        _ => true,
    }
}

/// Running `n` runs its part `k` every time: of a choice (`if`, `?:`, `&&`)
/// its condition only. A kind not listed is not known to.
fn always_runs(n: &Value, k: usize) -> bool {
    match clang::kind(n) {
        "IfStmt"
        | "SwitchStmt"
        | "WhileStmt"
        | "ConditionalOperator"
        | "BinaryConditionalOperator" => k == 0,
        "BinaryOperator" if matches!(opcode(n), "&&" | "||") => k == 0,
        "ForStmt" => k <= 2,
        "CompoundStmt"
        | "DeclStmt"
        | "VarDecl"
        | "ReturnStmt"
        | "LabelStmt"
        | "CaseStmt"
        | "DefaultStmt"
        | "AttributedStmt"
        | "ParenExpr"
        | "ImplicitCastExpr"
        | "CStyleCastExpr"
        | "ConstantExpr"
        | "ExprWithCleanups"
        | "OpaqueValueExpr"
        | "UnaryOperator"
        | "BinaryOperator"
        | "CompoundAssignOperator"
        | "ArraySubscriptExpr"
        | "MemberExpr"
        | "CallExpr"
        | "AtomicExpr"
        | "VAArgExpr"
        | "InitListExpr"
        | "DesignatedInitExpr"
        | "CompoundLiteralExpr"
        | "StmtExpr" => runs(n, k),
        _ => false,
    }
}

/// The variable a loop condition counts down by one a turn until zero:
/// `n--`, `n-- > 0`, `n-- != 0`, and in a `do` loop also `--n` (a
/// `while (--n)` loop turns n - 1 times).
fn count_down(cond: &Value, do_loop: bool) -> Option<&str> {
    let e = bare(cond);
    if let Some(v) = decrement(e, do_loop) {
        return Some(v);
    }
    let children = clang::children(e);
    let (lhs, rhs) = (children.first()?, children.get(1)?);
    match (clang::kind(e), opcode(e)) {
        ("BinaryOperator", ">") if is_zero(rhs) => decrement(lhs, do_loop),
        ("BinaryOperator", "<") if is_zero(lhs) => decrement(rhs, do_loop),
        ("BinaryOperator", "!=") if is_zero(rhs) => decrement(lhs, do_loop),
        ("BinaryOperator", "!=") if is_zero(lhs) => decrement(rhs, do_loop),
        _ => None,
    }
}

/// The variable `n--` (or, in a `do` loop, `--n`) counts down.
fn decrement(e: &Value, do_loop: bool) -> Option<&str> {
    let e = bare(e);
    let postfix = e.get("isPostfix").and_then(Value::as_bool) == Some(true);
    if clang::kind(e) == "UnaryOperator" && opcode(e) == "--" && (postfix || do_loop) {
        stored(clang::children(e).first()?)
    } else {
        None
    }
}

/// The variable a loop condition only tests on its way down to zero, and
/// whether every turn finds it at one or above: `n`, `n > 0`, `n >= 1`, `n !=
/// 0`; or at zero too: `i >= 0`, `i > -1`, `i != -1`. Either side may be the
/// number. An unsigned one is never above the largest there is (`i > -1`),
/// and a -1 cut short is another number (`i != (unsigned char)-1`).
fn above_zero(cond: &Value, own_bool: bool) -> Option<(&str, bool)> {
    let e = bare(cond);
    if clang::kind(e) == "DeclRefExpr" {
        return stored(e).filter(|_| number(type_of(e))).map(|v| (v, true));
    }
    let [lhs, rhs] = clang::children(e) else {
        return None;
    };
    if clang::kind(e) != "BinaryOperator" {
        return None;
    }
    let (var, op, to) = match literal(rhs) {
        Some(to) => (lhs, opcode(e), to),
        None => {
            let op = match opcode(e) {
                "<" => ">",
                "<=" => ">=",
                "!=" => "!=",
                _ => return None,
            };
            (rhs, op, literal(lhs)?)
        }
    };
    let other = if std::ptr::eq(var, lhs) { rhs } else { lhs };
    let positive = match (op, to) {
        (">" | "!=", 0) | (">=", 1) => true,
        (">", -1) if casts(other).any(|to| unsigned(type_of(to))) => return None,
        ("!=", -1) if casts(other).any(|to| narrows(to, own_bool)) => return None,
        (">" | "!=", -1) | (">=", 0) => false,
        _ => return None,
    };
    Some((exact_var(var, own_bool)?, positive))
}

/// The integer literal `e`, or one after a `-`, through casts.
fn literal(e: &Value) -> Option<i64> {
    let e = uncast(e);
    match clang::kind(e) {
        "IntegerLiteral" => e.get("value")?.as_str()?.parse().ok(),
        "UnaryOperator" if opcode(e) == "-" => {
            literal(clang::children(e).first().filter(|e| {
                // One `-` only.
                clang::kind(uncast(e)) == "IntegerLiteral"
            })?)
            .map(|v| -v)
        }
        _ => None,
    }
}

/// The value the start of a `for` loop always gives `var`, when it does
/// nothing else to it; None too past [`MAX_EXPR_NODES`] nodes.
fn given_to<'a>(start: &'a Value, var: &str) -> Option<&'a Value> {
    let mut value = None;
    let mut stack = vec![(start, true)];
    let mut nodes = 0usize;
    while let Some((n, always)) = stack.pop() {
        nodes += 1;
        let children = clang::children(n);
        let declared = clang::kind(n) == "VarDecl"
            && n.get("init").is_some()
            && n.get("id").and_then(Value::as_str) == Some(var);
        let changed = change_of(n).is_some_and(|(v, _)| v == var);
        if nodes > MAX_EXPR_NODES || ((declared || changed) && (!always || value.is_some())) {
            return None;
        }
        if declared {
            value = children.first();
        } else if changed {
            value = Some(children.get(1).filter(|_| opcode(n) == "=")?);
        }
        let always = always && runs_its_parts(n);
        stack.extend(children.iter().map(|c| (c, always)));
    }
    value
}

/// The last thing a turn does is to step `var`: the last part of it that
/// is not empty (a `for` loop's step, or the body's last statement), but for
/// steps of other variables after it (`i++, j++`).
fn steps_last(turn: &[&Value], var: &str) -> bool {
    let last = turn.iter().rev().find(|p| !clang::kind(p).is_empty());
    let mut stack: Vec<&Value> = last.copied().into_iter().collect();
    for _ in 0..MAX_EXPR_NODES {
        let Some(n) = stack.pop() else {
            return false;
        };
        match clang::kind(n) {
            "CompoundStmt" => stack = clang::children(n).last().into_iter().collect(),
            "ParenExpr" => stack.extend(clang::children(n)),
            "BinaryOperator" if opcode(n) == "," => stack.extend(clang::children(n)),
            _ => match change_of(n) {
                Some((_, By::Other)) | None => return false,
                Some((v, _)) if v == var => return true,
                Some(_) => {}
            },
        }
    }
    false
}

/// The most changes of the variables `walks` on any way through one turn of
/// a loop, from one test of its condition to the next: 2 for more than one,
/// and for a shape not read (a change in an inner loop, or in blocks nested
/// past [`MAX_NESTED`]). `parts` run in this order; a `continue` in the second,
/// the body, goes on to the third.
fn most_steps(parts: [Option<&Value>; 3], walks: &dyn Fn(&str) -> bool) -> usize {
    let [cond, inside, step] = parts;
    let once = |e: Option<&Value>| e.map_or(0, |e| changes_in(e, walks));
    let (falls, skips) = inside.map_or((Some(0), 0), |b| steps_through(b, walks, 0));
    once(cond) + falls.unwrap_or(0).max(skips) + once(step)
}

/// Blocks inside each other that [`most_steps`] reads.
const MAX_NESTED: usize = 32;

/// [`most_steps`] of one statement: (on the ways that go on to the next
/// one, None when there is none; on those that `continue`).
fn steps_through(n: &Value, walks: &dyn Fn(&str) -> bool, nested: usize) -> (Option<usize>, usize) {
    let children = clang::children(n);
    let through = |part: &Value| steps_through(part, walks, nested + 1);
    // More than one, when there is any.
    let unread = || changes_in(n, walks).min(1) * 2;
    match clang::kind(n) {
        _ if nested > MAX_NESTED => {
            let all = unread();
            (Some(all), all)
        }
        "ContinueStmt" => (None, 0),
        "CompoundStmt" => {
            let (mut falls, mut skips) = (0, 0);
            for part in children {
                let (on, back) = through(part);
                skips = skips.max(falls + back);
                match on {
                    Some(on) => falls += on,
                    None => return (None, skips),
                }
            }
            (Some(falls), skips)
        }
        "IfStmt" => {
            let test = children.first().map_or(0, |c| changes_in(c, walks));
            let (yes, no) = (
                children.get(1).map_or((Some(0), 0), through),
                children.get(2).map_or((Some(0), 0), through),
            );
            let falls = yes.0.max(no.0).map(|on| test + on);
            (falls, test + yes.1.max(no.1))
        }
        // Not read by its ways.
        "SwitchStmt" => {
            let all = changes_in(n, walks);
            (Some(all), all)
        }
        "WhileStmt" | "DoStmt" | "ForStmt" => (Some(unread()), 0),
        _ => (Some(changes_in(n, walks)), 0),
    }
}

/// The places in `n` that change one of the variables `walks`.
fn changes_in(n: &Value, walks: &dyn Fn(&str) -> bool) -> usize {
    let mut found = 0;
    let mut stack = vec![n];
    while let Some(n) = stack.pop() {
        found += usize::from(change_of(n).is_some_and(|(v, _)| walks(v)));
        stack.extend(clang::children(n));
    }
    found
}

/// What a loop body does ([`Body`]), read up to [`MAX_LOOP_NODES`] nodes
/// (None past that). Every turn reaches the body outside a branch, and in
/// a branch only its condition: an `if`, `switch`, `while`, `?:`, the left
/// of `&&`/`||`, and a `for` loop's start and condition ([`always_runs`]:
/// not what `sizeof` measures). A `break` inside
/// an inner loop or `switch`, or a `continue` inside an inner loop, does
/// not leave this one; a `case` inside a `switch` of the body does not
/// enter it from outside.
fn scan_body<'a>(
    parts: &[&'a Value],
    project: Option<&'a Project>,
    own_bool: bool,
) -> Option<Body<'a>> {
    let mut body = Body {
        own_bool,
        ..Body::default()
    };
    // (node, reached every turn, inside an inner loop, inside a switch)
    let mut stack: Vec<(&'a Value, bool, bool, bool)> =
        parts.iter().map(|p| (*p, true, false, false)).collect();
    let mut nodes = 0usize;
    while let Some((n, every, in_loop, in_switch)) = stack.pop() {
        nodes += 1;
        if nodes > MAX_LOOP_NODES {
            return None;
        }
        let kind = clang::kind(n);
        let children = clang::children(n);
        if kind == "VarDecl" {
            body.declared.extend(n.get("id").and_then(Value::as_str));
        }
        match kind {
            "ReturnStmt" | "GotoStmt" | "IndirectGotoStmt" => body.leaves = true,
            "BreakStmt" if !in_loop && !in_switch => body.leaves = true,
            "ContinueStmt" if !in_loop => body.skips = true,
            "LabelStmt" => body.enters = true,
            "CaseStmt" | "DefaultStmt" if !in_switch => body.enters = true,
            "UnaryOperator" if matches!(opcode(n), "++" | "--" | "&") => {
                body.changes
                    .extend(change_of(n).map(|(v, by)| (v, every, by)));
                if let Some(place) = children.first().filter(|_| opcode(n) != "&") {
                    body.store(place);
                }
            }
            "CompoundAssignOperator" | "BinaryOperator"
                if kind == "CompoundAssignOperator" || opcode(n) == "=" =>
            {
                body.changes
                    .extend(change_of(n).map(|(v, by)| (v, every, by)));
                if let Some(place) = children.first() {
                    body.store(place);
                }
            }
            // An atomic built-in (`atomic_store`) is no call to clang, and
            // has no function before its arguments.
            "CallExpr" | "AtomicExpr" => {
                body.through = true;
                body.calls |= kind == "CallExpr" && places::library(children, project).is_none();
                for arg in children.iter().skip(usize::from(kind == "CallExpr")) {
                    if may_store(type_of(arg)) {
                        body.lead(arg, None);
                    }
                }
                body.ways.extend(Way::by_call(n, true, project));
            }
            // `cleanup` calls a function at the end of the block, unshown.
            "GCCAsmStmt" | "MSAsmStmt" | "CleanupAttr" => {
                body.unread = true;
                body.through = true;
            }
            // `char name[strlen(s) + 1];` calls a function, unshown.
            _ if !repeats_type(kind) && types(n).any(|ty| code_in(ty) == Code::Calls) => {
                body.unread = true;
                body.through = true;
            }
            _ => {}
        }
        let is_loop = matches!(kind, "WhileStmt" | "ForStmt" | "DoStmt");
        for (k, child) in children.iter().enumerate() {
            stack.push((
                child,
                every && always_runs(n, k),
                in_loop || is_loop,
                in_switch || kind == "SwitchStmt",
            ));
        }
    }
    Some(body)
}

impl<'a> Uses<'a> {
    /// The uses of one body of a project defining `project`, `own` what
    /// its file or the body names `bool` ([`own_bool`]). One that is no
    /// number is written as C's is: nothing in the body is evidence.
    pub fn new(project: &'a Project, own: OwnBool) -> Self {
        Self {
            project: Some(project),
            own_bool: own != OwnBool::None,
            unseen: own == OwnBool::Other,
            ..Self::default()
        }
    }

    /// Reads one node of the body (every node, each before its parts). In
    /// what C never runs a store still counts, but no evidence.
    pub fn visit(&mut self, n: &'a Value) {
        let children = clang::children(n);
        let idle = self.idle.contains(&std::ptr::from_ref(n));
        let parts = children.iter().enumerate();
        let parts = parts.filter(|(k, _)| idle || !runs(n, *k));
        self.idle.extend(parts.map(|(_, c)| std::ptr::from_ref(c)));
        self.addresses(n, children);
        for pointer in places::kept(n, self.project) {
            self.kept.push(places::aims(pointer, self.project));
        }
        match clang::kind(n) {
            "VarDecl" => {
                let local = !matches!(
                    n.get("storageClass").and_then(Value::as_str),
                    Some("static" | "extern")
                );
                let id = n.get("id").and_then(Value::as_str);
                if local && let Some(id) = id {
                    self.declared.push(id);
                }
                if local
                    && n.get("init").is_some()
                    && let (Some(id), Some(init)) = (id, children.first())
                {
                    self.bind(id, n, init);
                }
            }
            "BinaryOperator" => self.binary(n, children, idle),
            "UnaryOperator" => {
                let operand = children.first();
                if matches!(opcode(n), "++" | "--" | "&")
                    && let Some(v) = operand.and_then(stored)
                {
                    self.mutated.push(v);
                    if opcode(n) == "--" && operand.is_some_and(is_pointer) {
                        self.backs.push(v);
                    }
                    if opcode(n) != "++" {
                        self.lowered.push(v);
                    }
                }
                if matches!(opcode(n), "++" | "--")
                    && let Some(base) = operand.and_then(|o| deref_base(bare(o)))
                {
                    self.reads.push(all_refs(base));
                }
            }
            "CompoundAssignOperator" => {
                if let Some(v) = children.first().and_then(stored) {
                    self.mutated.push(v);
                    let back = match opcode(n) {
                        "-=" => true,
                        "+=" => !children
                            .get(1)
                            .is_some_and(|by| nonnegative(by, self.own_bool)),
                        _ => false,
                    };
                    if back && children.first().is_some_and(is_pointer) {
                        self.backs.push(v);
                    }
                    // `i += n` for an `int i` and a `size_t n` may wrap
                    // below zero, and `i += 200` for a `signed char i`
                    // does; a literal added to an unsigned variable or
                    // one of `int` or wider, or a truth value or an
                    // unsigned variable added to an unsigned one, does
                    // not go below (when what is added is no negative
                    // made large: `raised`).
                    let to = children.first().map_or("", |lhs| type_of(bare(lhs)));
                    let up = opcode(n) == "+="
                        && match children
                            .get(1)
                            .map_or(Sign::Unknown, |v| sign_of(v, to, self.own_bool))
                        {
                            Sign::Literal => unsigned(to) || wide(to),
                            Sign::Truth => unsigned(to),
                            Sign::Variable(added) => {
                                self.raised.push((v, added));
                                unsigned(to)
                            }
                            Sign::Unknown => false,
                        };
                    if !up {
                        self.lowered.push(v);
                    }
                }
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
            "WhileStmt" | "DoStmt" | "ForStmt" if !idle => self.loop_stmt(n, children),
            "CompoundStmt" => {
                for (k, child) in children.iter().enumerate().skip(1) {
                    if matches!(clang::kind(child), "WhileStmt" | "DoStmt" | "ForStmt") {
                        self.before.push((child, &children[..k]));
                    }
                }
            }
            "CallExpr" => self.call(children, idle),
            _ => {}
        }
    }

    /// The addresses `n` takes ([`Uses::addressed`]): its operand's for `&`,
    /// and an array's it uses as a pointer (`int *flag = done`, `strcpy(buf,
    /// ..)`), unless it follows that right there (`done[0]`). And code in a
    /// type it writes ([`repeats_type`]), and a store or an address that
    /// does not say of what ([`Uses::unseen`]).
    fn addresses(&mut self, n: &'a Value, children: &'a [Value]) {
        let mut taken = Vec::new();
        if clang::kind(n) == "UnaryOperator" && opcode(n) == "&" {
            taken.extend(children.first().map(|of| (of, n)));
        }
        if deref_base(n).is_none() {
            let arrays = children
                .iter()
                .filter(|c| cast_kind(c) == "ArrayToPointerDecay")
                .filter_map(|c| clang::children(c).first());
            taken.extend(arrays.map(|of| (of, bare(of))));
        }
        for (of, at) in taken {
            self.addressed.extend(stored(base_of(of)).map(|v| (v, at)));
        }
        if !repeats_type(clang::kind(n)) {
            self.hidden |= types(n).any(code_in_type);
            self.unseen |= types(n).any(|ty| code_in(ty) == Code::Stores);
        }
        self.unseen |= touches_unseen(n, children);
    }

    /// A variable bound to `e` (a declaration or a store, `to` the
    /// declaration or the left side): it stands for `e`'s variables, and
    /// a pointer that may point before them is a [`Uses::backs`].
    fn bind(&mut self, id: &'a str, to: &Value, e: &'a Value) {
        let pointer = is_pointer(to);
        let how = if pointer {
            As::Pointer {
                bitcast: false,
                forward: false,
            }
        } else {
            As::Count
        };
        let from = roots(e, how, self.own_bool);
        if pointer && from.is_some() && roots(e, FORWARD, self.own_bool).is_none() {
            self.backs.push(id);
        }
        if pointer {
            self.binds.push((id, places::aims(e, self.project)));
        } else {
            self.starts
                .push((id, sign_of(e, type_of(to), self.own_bool)));
        }
        let exact = exact_var(e, self.own_bool).is_some();
        self.aliases.push((id, from, exact));
    }

    fn binary(&mut self, n: &'a Value, children: &'a [Value], idle: bool) {
        let (Some(lhs), Some(rhs)) = (children.first(), children.get(1)) else {
            return;
        };
        match opcode(n) {
            "=" => match (stored(lhs), change_of(n)) {
                // `i = i + 1` is `i += 1`.
                (Some(id), Some((_, by))) if by != By::Other => {
                    self.mutated.push(id);
                    if by == By::Down && is_pointer(lhs) {
                        self.backs.push(id);
                    }
                    let ty = type_of(bare(lhs));
                    if by == By::Down || !(unsigned(ty) || wide(ty)) {
                        self.lowered.push(id);
                    }
                }
                (Some(id), _) => self.bind(id, lhs, rhs),
                _ => {}
            },
            _ if idle => {}
            "+" if is_pointer(n) => {
                let (p, k) = if is_pointer(lhs) {
                    (lhs, rhs)
                } else {
                    (rhs, lhs)
                };
                if let (Some(p), Some(k)) = (
                    roots(p, FORWARD, self.own_bool),
                    exact_var(k, self.own_bool),
                ) {
                    self.ends.push((p, k));
                }
            }
            "<" | "<=" | ">" | ">=" | "==" | "!=" => {
                if !is_pointer(lhs)
                    && !is_pointer(rhs)
                    && let (Some(a), Some(b)) = (
                        roots(lhs, As::Count, self.own_bool),
                        roots(rhs, As::Count, self.own_bool),
                    )
                {
                    self.comparisons.push((a, b));
                }
            }
            _ => {}
        }
    }

    /// A loop: its condition and its body (a `for` loop's step with it).
    /// Nothing comes from a loop whose body may leave it early, be entered
    /// by a jump past the loop's start (a label in it, a `case` of a
    /// `switch` around the loop), or is too large to read. A `continue`
    /// skips the rest of a turn, so with one what the body itself steps
    /// (an index, a count, the pointer beside it) is not stepped every
    /// turn. It takes nothing where it cannot shorten what the loop
    /// reaches: a loop to a NUL steps by one or not at all and still ends
    /// at the NUL only, and what the condition or a `for` loop's step
    /// changes still changes every turn (which items are read then is for
    /// [`Bound::items`]).
    ///
    /// A condition counting down ([`count_down`]), or testing a count the
    /// body takes down ([`above_zero`]), gives a [`Step`] and, by the count
    /// as an index, a [`Bound`]; one ending at a NUL ([`nul_test`]), a
    /// string (when the item is at an index, one that starts at zero or
    /// above: here in a `for` loop's own start, or as
    /// [`Uses::started_before`] and [`Uses::starts_at_or_above`] find); one
    /// comparison of an index with
    /// a variable, testing no item, a [`Bound`] of the items the body
    /// reaches through that index when it steps the index by one `++`
    /// every turn and changes it no other way.
    fn loop_stmt(&mut self, n: &'a Value, children: &'a [Value]) {
        let kind = clang::kind(n);
        let (cond, parts): (Option<&'a Value>, Vec<&'a Value>) = match kind {
            "DoStmt" => (children.get(1), children.first().into_iter().collect()),
            "ForStmt" if children.len() > 4 => (
                children.get(2),
                children.get(3).into_iter().chain(children.last()).collect(),
            ),
            "ForStmt" => (None, Vec::new()),
            _ => (children.first(), children.last().into_iter().collect()),
        };
        if let [start, _, test, _, inside] = children
            && let Some((given, _)) = given_by(start).filter(|(given, _)| !given.is_empty())
            && let Some(body) = scan_body(&[test, inside], self.project, self.own_bool)
            && !body.leaves
            && !body.unread
            && !body.changes.iter().any(|(v, _, _)| given.contains(v))
            && !body.named.iter().any(|v| given.contains(v))
        {
            self.stepped.push(n);
        }
        let Some(cond) = cond.filter(|c| !clang::kind(c).is_empty()) else {
            return;
        };
        let Some(body) = scan_body(&parts, self.project, self.own_bool) else {
            return;
        };
        if body.leaves || body.enters {
            return;
        }
        if let Some((p, index)) = nul_test(cond, self.own_bool) {
            // The item moves forward one at a time: what walks to it (the
            // pointer, or the index) changes by one `++`, in the condition
            // (`*s++`) or the body, once at most on every way from one test
            // to the next, and no other way.
            let Some(tested) = scan_body(&[cond], self.project, self.own_bool) else {
                return;
            };
            let walks = |v: &str| p.contains(&v) || index.is_some_and(|i| i.var == v);
            let mut by = tested.changes.iter().chain(&body.changes);
            let up = by.clone().any(|(v, _, _)| walks(v))
                && by.all(|(v, _, by)| !walks(v) || *by == By::Up);
            let (inside, step) = match parts.as_slice() {
                [step, inside] => (Some(*inside), Some(*step)),
                _ => (parts.first().copied(), None),
            };
            if up && most_steps([Some(cond), inside, step], &walks) <= 1 {
                // An index the loop itself starts at a literal needs
                // nothing more; one its start leaves alone may get its
                // start right before the loop; any other, and a variable
                // it starts at, is judged from the whole body.
                let walk = index.and_then(|i| {
                    let own = match children.first() {
                        Some(init) if kind == "ForStmt" => start_in(init, i.var, self.own_bool),
                        _ => Start::Untouched,
                    };
                    match own {
                        Start::Literal => None,
                        Start::Variables(from) => Some(Walk::From(from)),
                        Start::Untouched => Some(Walk::Before(i, n)),
                        Start::Unknown => Some(Walk::Anywhere(i)),
                    }
                });
                let through = body.through || tested.through;
                let alone = index.filter(|_| through).map(|i| i.var);
                self.strings.push((p, walk, alone));
            }
            return;
        }
        // A `continue` skips what the body changes, not a `for` loop's step.
        let mut changes = body.changes.clone();
        if body.skips {
            let step = children.get(3).filter(|_| kind == "ForStmt");
            let step = step.and_then(|s| scan_body(&[s], self.project, self.own_bool));
            let sure = step.filter(|s| !s.skips).map_or(0, |s| s.changes.len());
            // `parts` holds the step first, and is read from its end.
            let skipped = changes.len().saturating_sub(sure);
            for (_, every, _) in &mut changes[..skipped] {
                *every = false;
            }
        }
        let of = |v: &str| -> Vec<Change<'a>> {
            changes
                .iter()
                .filter(|(c, _, _)| *c == v)
                .copied()
                .collect()
        };
        let turn: Vec<&'a Value> = parts.iter().rev().copied().collect();
        let bound = |index: &'a str, limit: Limit<'a>, last: bool, below: bool| {
            let here = |lead: &&Lead<'a>| last && lead.item.is_some_and(|(_, at)| at == index);
            let (at_index, others): (Vec<_>, Vec<_>) = body.beyond.iter().partition(here);
            Bound {
                index,
                limit,
                below,
                last,
                turn: turn.clone(),
                changed: body.named.clone(),
                beyond: (!others.is_empty())
                    .then(|| others.iter().flat_map(|lead| &lead.vars).copied().collect()),
                items: at_index.iter().filter_map(|l| Some(l.item?.0)).collect(),
                ways: body.ways.clone(),
                through: body.through,
                calls: body.calls,
                unread: body.unread,
                skips: body.skips,
            }
        };
        // Down to zero: the condition counts (`n-- > 0`), or it only tests
        // the count and the body takes one off every turn.
        let down = match count_down(cond, kind == "DoStmt") {
            Some(count) => of(count).is_empty().then_some((count, true, false)),
            None => above_zero(cond, self.own_bool)
                .filter(|(v, _)| matches!(of(v).as_slice(), [(_, true, By::Down)]))
                .map(|(v, positive)| (v, false, positive)),
        };
        if let Some((count, in_test, positive)) = down {
            // The test of a `do` loop comes after its first turn.
            if kind != "DoStmt" {
                let last = in_test || steps_last(&turn, count);
                let start = children.first().filter(|_| kind == "ForStmt");
                let given = start.and_then(|s| given_to(s, count));
                let own = start.map_or(Start::Untouched, |s| start_in(s, count, self.own_bool));
                let as_it_is = given.and_then(|v| exact_var(v, self.own_bool));
                // `i = n - 1`: the first turn is at the last item, unless
                // the test has gone one down already.
                let from_last = given
                    .filter(|_| !in_test)
                    .and_then(|v| less_one(v, self.own_bool));
                let below = positive && last;
                match (as_it_is, from_last) {
                    (Some(n), _) => self.bounds.push(bound(count, Limit::By(n), last, below)),
                    (_, Some(n)) => self
                        .bounds
                        .push(bound(count, Limit::LessOne(n), last, false)),
                    _ if own == Start::Untouched => {
                        self.bounds.push(bound(count, Limit::Itself, last, below));
                    }
                    _ => {}
                }
            }
            let declared = body.declared;
            self.steps.push(Step {
                count,
                changes,
                declared,
            });
            return;
        }
        let c = bare(cond);
        let sides = clang::children(c);
        let (Some(lhs), Some(rhs)) = (sides.first(), sides.get(1)) else {
            return;
        };
        if clang::kind(c) != "BinaryOperator" || is_pointer(lhs) || is_pointer(rhs) || reads_item(c)
        {
            return;
        }
        // The index is the side that stays below the bound.
        let pairs = match opcode(c) {
            "<" | "<=" => vec![(lhs, rhs)],
            ">" | ">=" => vec![(rhs, lhs)],
            "!=" => vec![(lhs, rhs), (rhs, lhs)],
            _ => return,
        };
        for (index, limit) in pairs {
            let (Some(i), Some(limit)) = (
                exact_var(index, self.own_bool),
                exact_var(limit, self.own_bool),
            ) else {
                continue;
            };
            if matches!(of(i).as_slice(), [(_, true, By::Up)]) {
                let last = steps_last(&turn, i);
                self.bounds.push(bound(i, Limit::By(limit), last, false));
            }
        }
    }

    fn call(&mut self, children: &'a [Value], idle: bool) {
        let Some(name) = callee(children) else {
            return;
        };
        let args = &children[1..];
        // A function of the project reads what its own body shows; one
        // outside reads every pointer it is not known only to write.
        if !self.project.is_some_and(|p| p.defined.contains_key(name)) {
            let write_only = WRITE_ONLY_ARGS
                .iter()
                .find(|(f, _)| *f == name)
                .map_or(&[][..], |(_, at)| *at);
            let read = As::Pointer {
                bitcast: true,
                forward: false,
            };
            for (i, a) in args.iter().enumerate() {
                if is_pointer(a) && !write_only.contains(&i) {
                    self.reads.push(roots(a, read, self.own_bool));
                }
            }
            if let Some((_, at)) = READ_ONLY_ARGS.iter().find(|(f, _)| *f == name) {
                self.only_read
                    .extend(at.iter().filter_map(|&i| args.get(i)).map(uncast));
            }
        }
        if idle {
            return;
        }
        let library = As::Pointer {
            bitcast: true,
            forward: true,
        };
        if let Some((_, at)) = STRING_ARGS.iter().find(|(f, _)| *f == name) {
            for &i in *at {
                if let Some(p) = args.get(i).and_then(|a| roots(a, library, self.own_bool)) {
                    self.strings.push((p, None, None));
                }
            }
            return;
        }
        if let Some((_, pointers, size)) = SIZED_ARGS.iter().find(|(f, _, _)| *f == name) {
            if let Some((count, unit)) = args.get(*size).and_then(|n| count_of(n, self.own_bool)) {
                for &i in *pointers {
                    if let Some(p) = args.get(i).and_then(|a| roots(a, library, self.own_bool)) {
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
                    roots(&pair[0], FORWARD, self.own_bool),
                    roots(&pair[1], As::Count, self.own_bool),
                )
            {
                self.pairs.push(Pair {
                    callee: name,
                    at: k,
                    pointer: p,
                    count: c,
                    call: children,
                });
            }
        }
    }

    /// What the body does with each parameter. Past [`MAX_PARAMS`]
    /// parameters, and in a body that changes something unseen
    /// ([`Uses::unseen`]), nothing is followed: no string or length, and
    /// every pointer read through (failing closed).
    pub fn finish(&self, params: &[Param<'a>]) -> Vec<ParamUse> {
        if params.len() > MAX_PARAMS || self.unseen {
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
        for (local, from, _) in &self.aliases {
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
        // but parameters, and that n is reached only through variables
        // bound to one as it is.
        let may = |vars: &[&str]| -> BTreeSet<usize> {
            vars.iter()
                .filter_map(|v| stands_for.get(v))
                .flatten()
                .copied()
                .collect()
        };
        let tainted = self.tainted(params, &bound_by, false, &[]);
        let inexact = self.tainted(params, &bound_by, true, &[]);
        let moved = self.tainted(params, &bound_by, true, &self.mutated);
        let through = |vars: &[&str], skip: &BTreeSet<&str>| -> BTreeSet<usize> {
            vars.iter()
                .filter(|v| !skip.contains(*v))
                .filter_map(|v| stands_for.get(v))
                .flatten()
                .copied()
                .filter(|&i| i != UNKNOWN)
                .collect()
        };
        let resolve = |vars: &[&str]| through(vars, &tainted);
        // `v` holds parameter n as it came, wherever the body reads it.
        let reaches = |v: &str, n: usize| through(&[v], &moved) == BTreeSet::from([n]);
        // `v` was bound to parameter n as it came, and one place changes it.
        let mut places: BTreeMap<&str, usize> = BTreeMap::new();
        for v in &self.mutated {
            *places.entry(v).or_default() += 1;
        }
        let mut bound_to: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        for (v, from, _) in &self.aliases {
            bound_to.entry(v).or_default().extend(from.iter().flatten());
        }
        let counts = |v: &str, n: usize| {
            let from = bound_to.get(v).into_iter().flatten();
            through(&[v], &inexact) == BTreeSet::from([n])
                && places.get(v) == Some(&1)
                && from.into_iter().all(|f| reaches(f, n))
        };
        let above = self.starts_at_or_above(params);
        let before = self.started_before(params);
        let open: BTreeSet<&str> = self.open_to_stores().into_iter().collect();
        let own: BTreeSet<&str> = self
            .declared
            .iter()
            .copied()
            .chain(params.iter().map(|p| p.id))
            .collect();
        let points = |together: bool| {
            let given = params.iter().filter(|p| p.pointer).map(|p| p.id);
            Points::new(given, &own, &open, &self.binds, &self.kept, together)
        };
        let mut reach = Reach {
            points: points(false),
            open: open.clone(),
            own: own.clone(),
            hidden: self.hidden,
            project: self.project,
            own_bool: self.own_bool,
        };
        let mut out = vec![ParamUse::default(); params.len()];
        for (p, walk, alone) in &self.strings {
            if alone.is_some_and(|i| reach.open.contains(i)) {
                continue;
            }
            let from_the_pointer_on = match walk {
                None => true,
                Some(Walk::From(vars)) => vars.iter().all(|v| above(v, true)),
                Some(Walk::Before(i, at)) => before(i, at) || above(i.var, i.unsigned),
                Some(Walk::Anywhere(i)) => above(i.var, i.unsigned),
            };
            if !from_the_pointer_on {
                continue;
            }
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
        // Lengths: per pointer, what reaches its n-th item (an end, a
        // bounded index, a count-down loop) and its library counts; per
        // count parameter, what it is compared with anywhere (a capacity
        // check).
        let mut counts_of: BTreeMap<usize, Vec<(&[&str], &Unit)>> = BTreeMap::new();
        for (p, c, unit) in &self.counts {
            for i in resolve(p) {
                counts_of.entry(i).or_default().push((c.as_slice(), unit));
            }
        }
        let stepped: BTreeSet<*const Value> = self
            .stepped
            .iter()
            .map(|n| std::ptr::from_ref::<Value>(n))
            .collect();
        let mut reached: BTreeSet<usize> = BTreeSet::new();
        for (p, k) in &self.ends {
            for i in resolve(p) {
                if params.get(i + 1).is_some_and(|n| !n.pointer) && reaches(k, i + 1) {
                    reached.insert(i);
                }
            }
        }
        // A count-down loop: n's own `n--` its only change, the pointer
        // stepped by one `++` every turn and changed no other way in it
        // (through any local that may hold it), by a variable that holds
        // the pointer as it is and nothing else (`reaches`) from before the
        // loop: the loop ends at `p + n`.
        for step in &self.steps {
            let counted = through(&[step.count], &inexact);
            let Some(&n) = counted.iter().next().filter(|_| counted.len() == 1) else {
                continue;
            };
            if n == 0 || params[n].pointer || !params[n - 1].pointer || !counts(step.count, n) {
                continue;
            }
            let i = n - 1;
            let moves: Vec<_> = step
                .changes
                .iter()
                .filter(|(v, _, _)| may(&[*v]).contains(&i))
                .collect();
            if let [(v, true, By::Up)] = moves.as_slice()
                && through(&[*v], &inexact) == BTreeSet::from([i])
                && !step.declared.contains(v)
            {
                reached.insert(i);
            }
        }
        let mut pairs_of: BTreeMap<usize, Vec<&Pair>> = BTreeMap::new();
        for pair in &self.pairs {
            for i in resolve(&pair.pointer) {
                pairs_of.entry(i).or_default().push(pair);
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
        // What shows the lengths, given where the pointers lead.
        let lengths = |reach: &Reach<'a>| -> Vec<Length> {
            let mut reached = reached.clone();
            for b in &self.bounds {
                for p in b.items(reach, &stepped) {
                    for i in resolve(&p) {
                        let n = i + 1;
                        let ends_there = match b.limit {
                            Limit::By(v) | Limit::LessOne(v) => reaches(v, n),
                            Limit::Itself => counts(b.index, n),
                        };
                        if params.get(n).is_some_and(|n| !n.pointer) && ends_there {
                            reached.insert(i);
                        }
                    }
                }
            }
            // By the call, as every pair of its arguments asks.
            let mut together: BTreeMap<*const Value, bool> = BTreeMap::new();
            let mut out = vec![Length::default(); params.len()];
            for i in 0..params.len().saturating_sub(1) {
                let n = i + 1;
                if !params[i].pointer || params[n].pointer {
                    continue;
                }
                let empty = BTreeSet::new();
                let with_n = partners.get(&n).unwrap_or(&empty);
                let capped =
                    |c: &[&str]| resolve(c).contains(&n) || c.iter().any(|v| with_n.contains(v));
                let byte = matches!(
                    params[i].pointee.as_str(),
                    "char" | "signed char" | "unsigned char"
                );
                let shows = |c: &[&str], unit: &Unit| match unit {
                    Unit::Bytes => byte && capped(c),
                    Unit::TimesSizeOf(ty) => !byte && *ty == params[i].pointee && capped(c),
                };
                out[i].shown = reached.contains(&i)
                    || counts_of
                        .get(&i)
                        .is_some_and(|cs| cs.iter().any(|(c, unit)| shows(c, unit)));
                if out[i].shown {
                    continue;
                }
                let pairs = pairs_of.get(&i).into_iter().flatten();
                for pair in pairs.filter(|p| capped(&p.count)) {
                    let one_place = || reach.points.overlap(pair.call, self.project);
                    out[i].from.push(Via {
                        callee: pair.callee.to_string(),
                        at: pair.at,
                        together: *together.entry(pair.call.as_ptr()).or_insert_with(one_place),
                    });
                }
                out[i].from.sort();
                out[i].from.dedup();
            }
            out
        };
        let apart = lengths(&reach);
        // With one pointer there is nothing to share its place with.
        let together = if params.iter().filter(|p| p.pointer).count() > 1 {
            reach.points = points(true);
            lengths(&reach)
        } else {
            apart.clone()
        };
        for ((u, length), together) in out.iter_mut().zip(apart).zip(together) {
            u.length = length;
            u.together = together;
        }
        out
    }

    /// Whether a variable (its id, and whether its type is unsigned) is at
    /// zero or above wherever the body may read it, and no negative made
    /// large, the order of statements not looked at: a local the body
    /// declares and stores to, or an unsigned parameter, every value
    /// stored to it one that cannot be negative ([`sign_of`]) or a variable
    /// of which the same holds, never lowered and its address never taken
    /// ([`Uses::lowered`]). A signed parameter, a global and a `static`
    /// local hold what the body does not show; an unsigned parameter is
    /// taken for what its type says, as the caller made it. One pass over
    /// the stores and one walk from the variables that may be negative to
    /// those given their value; each answer is a lookup.
    fn starts_at_or_above(&self, params: &[Param<'a>]) -> impl Fn(&str, bool) -> bool {
        let declared: BTreeSet<&str> = self.declared.iter().copied().collect();
        let parameters: BTreeSet<&str> = params.iter().map(|p| p.id).collect();
        let stores: BTreeSet<&str> = self.starts.iter().map(|(v, _)| *v).collect();
        let known = move |var: &str, unsigned: bool| {
            if parameters.contains(var) {
                unsigned
            } else {
                declared.contains(var) && stores.contains(var)
            }
        };
        // Per unsigned variable: the variables its value is stored or
        // added to.
        let mut gives: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        let mut queue: Vec<&str> = self.lowered.clone();
        for (v, sign) in &self.starts {
            match sign {
                Sign::Literal | Sign::Truth => {}
                Sign::Variable(from) => gives.entry(from).or_default().push(v),
                Sign::Unknown => queue.push(v),
            }
        }
        for (v, added) in &self.raised {
            gives.entry(added).or_default().push(v);
        }
        queue.extend(gives.keys().filter(|v| !known(v, true)));
        let mut below: BTreeSet<&str> = BTreeSet::new();
        while let Some(v) = queue.pop() {
            if below.insert(v) {
                queue.extend(gives.get(v).into_iter().flatten().copied());
            }
        }
        move |var: &str, unsigned: bool| known(var, unsigned) && !below.contains(var)
    }

    /// Whether the statement before a loop starts its index at zero or
    /// above, whatever the body does to the index elsewhere (`i--` after
    /// the loop): the loop is a statement of a block, the one before it in
    /// that block gives the index an integer literal ([`Start::Literal`]),
    /// nothing but declarations that leave the index alone between the two
    /// ([`only_declares`]), and the index is a parameter or a local the
    /// body declares, `int` or wider ([`wide`]), its address never taken
    /// but to be read ([`Uses::open_to_stores`]).
    /// An unsigned variable is no start here, though a `for` start and the
    /// whole body ([`Uses::starts_at_or_above`]) take one: this rule
    /// brings back functions those two leave out, and holds without a look
    /// at what the variable was given. Control comes to the loop's start
    /// from that statement only: a label or a `case` makes the loop, or
    /// the declaration it is on, no such statement of the block, a jump
    /// into the loop's body gives no evidence at all ([`Uses::loop_stmt`]),
    /// and an outer loop coming round passes the statement again. Between the
    /// two, and in the loop beyond what its body shows, nothing changes a
    /// variable no pointer reaches. One pass over the loops; each answer
    /// is a lookup and the declarations right before the loop, which no
    /// other loop reads, with the one statement before them.
    fn started_before(&self, params: &[Param<'a>]) -> impl Fn(&Index<'a>, &'a Value) -> bool {
        let own: BTreeSet<&str> = self
            .declared
            .iter()
            .copied()
            .chain(params.iter().map(|p| p.id))
            .collect();
        let addressed: BTreeSet<&str> = self.open_to_stores().into_iter().collect();
        let before: BTreeMap<*const Value, &'a [Value]> = self
            .before
            .iter()
            .map(|(l, s)| (std::ptr::from_ref::<Value>(l), *s))
            .collect();
        move |index: &Index<'a>, at: &'a Value| {
            index.wide
                && own.contains(index.var)
                && !addressed.contains(index.var)
                && before
                    .get(&std::ptr::from_ref::<Value>(at))
                    .and_then(|earlier| earlier.iter().rev().find(|s| !only_declares(s, index.var)))
                    .is_some_and(|s| start_in(s, index.var, self.own_bool) == Start::Literal)
        }
    }

    /// The variables whose address is taken where a store through it may
    /// follow ([`Uses::addressed`]): anywhere for a pointer, and for a
    /// count at any place but an argument only read ([`READ_ONLY_ARGS`]).
    /// One lookup a place.
    fn open_to_stores(&self) -> Vec<&'a str> {
        let only_read: BTreeSet<*const Value> = self
            .only_read
            .iter()
            .map(|n| std::ptr::from_ref::<Value>(n))
            .collect();
        self.addressed
            .iter()
            .filter(|(_, n)| {
                clang::children(n).first().is_some_and(is_pointer)
                    || !only_read.contains(&std::ptr::from_ref::<Value>(n))
            })
            .map(|(v, _)| *v)
            .collect()
    }

    /// The variables that may hold something other than a parameter: one
    /// bound to an expression with no variable in it (`s = "fixed"`,
    /// `count = 2`), to one too large to read, or to a variable nothing
    /// binds (a global), a pointer that may move back ([`Uses::backs`]), a
    /// variable whose address is taken ([`Uses::open_to_stores`]),
    /// and every variable bound to those; with `exact`, also one bound to
    /// anything but one variable as it is (`n - 1`), and those in `also`.
    /// One walk along `bound_by` (variable to the variables bound to it).
    fn tainted(
        &self,
        params: &[Param<'a>],
        bound_by: &BTreeMap<&'a str, Vec<&'a str>>,
        exact: bool,
        also: &[&'a str],
    ) -> BTreeSet<&'a str> {
        let bound: BTreeSet<&str> = self
            .aliases
            .iter()
            .map(|(v, _, _)| *v)
            .chain(params.iter().map(|p| p.id))
            .collect();
        let mut queue: Vec<&'a str> = self
            .aliases
            .iter()
            .filter(|(_, from, one)| {
                (exact && !one)
                    || match from {
                        Some(from) => from.is_empty() || from.iter().any(|f| !bound.contains(f)),
                        None => true,
                    }
            })
            .map(|(v, _, _)| *v)
            .chain(self.backs.iter().copied())
            .chain(self.open_to_stores())
            .chain(also.iter().copied())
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
    use serde_json::json;

    use super::*;

    #[test]
    fn types_lose_their_qualifiers() {
        assert_eq!(pointee("const unsigned char *"), "unsigned char");
        assert_eq!(pointee("int *const"), "int");
        assert_eq!(pointee("char *"), "char");
        assert_eq!(unqualified("const  volatile int"), "int");
    }

    #[test]
    fn code_in_a_type_does_what_its_operators_say() {
        for ty in [
            "char[n]",
            "char[(size_t)(n + 1)]",
            "char[(unsigned long)(n & 7) + 1]",
            "int[(n == 0 || n >= 2 || n != 3 || n <= 9 && a && b) + 1]",
            "int[sizeof(int) * (n)]",
            "int (*)[_Alignof (struct pair) << n]",
            "int[p->count - -n]",
            "int[c == '=' ? 1 : '\\'' + sizeof(\"i++ (\")]",
            "typeof (v[0]) *",
        ] {
            assert_eq!(code_of(ty), Code::Reads, "{ty}");
        }
        for ty in [
            "char[strlen(s) + 1]",
            "char[(*size)(n)]",
            "char[sizes[k](n)]",
            "char[_Generic(0, int: n)]",
            "typeof (next(x))[3]",
        ] {
            assert_eq!(code_of(ty), Code::Calls, "{ty}");
        }
        for ty in [
            "int (*[1])[(done = 1)]",
            "int[(n += 2)]",
            "int[(n <<= 1)]",
            "int[n++]",
            "int[--n]",
            "int[next(&n)]",
            "int[n & *&k]",
            "char[({\n    n;\n})]",
        ] {
            assert_eq!(code_of(ty), Code::Stores, "{ty}");
        }
    }

    #[test]
    fn a_type_that_comes_to_a_plain_one_runs_nothing() {
        let ty = |text: &str, plain: Option<&str>| {
            let mut ty = serde_json::json!({ "qualType": text });
            if let Some(plain) = plain {
                ty["desugaredQualType"] = plain.into();
            }
            code_in(&ty)
        };
        assert_eq!(ty("typeof (n++)", Some("int")), Code::Reads);
        assert_eq!(ty("row", Some("int[(n = 2)]")), Code::Stores);
        assert_eq!(
            ty("typeof (int[(n = 2)])", Some("int[(n = 2)]")),
            Code::Stores
        );
        assert_eq!(ty("int[f(n)]", None), Code::Calls);
        assert_eq!(ty("int[12]", None), Code::Reads);
    }

    /// A `typedef` of `bool` as clang writes it, of the type `of`.
    fn named_bool(of: &Value) -> Value {
        json!({"kind": "TypedefDecl", "name": "bool", "inner": [of]})
    }

    #[test]
    fn only_a_type_of_the_programs_own_makes_a_bool() {
        let builtin = |name: &str| json!({"kind": "BuiltinType", "type": {"qualType": name}});
        let own = json!({"kind": "EnumType", "type": {"qualType": "bool"}});
        assert_eq!(own_bool(&named_bool(&own)), OwnBool::Number);
        assert_eq!(own_bool(&named_bool(&builtin("int"))), OwnBool::Number);
        // `typedef _Bool bool;`, written either way.
        assert_eq!(own_bool(&named_bool(&builtin("_Bool"))), OwnBool::None);
        assert_eq!(own_bool(&named_bool(&builtin("bool"))), OwnBool::None);
        let flag = json!({"kind": "TypedefDecl", "name": "flag", "inner": [own.clone()]});
        assert_eq!(own_bool(&flag), OwnBool::None);
        // `typedef struct { .. } bool;`, `typedef int *bool;`.
        let record = json!({"kind": "RecordType", "type": {"qualType": "bool"}});
        let named = json!({"kind": "ElaboratedType", "inner": [record]});
        assert_eq!(own_bool(&named_bool(&named)), OwnBool::Other);
        let pointer = json!({"kind": "PointerType", "inner": [builtin("int")]});
        assert_eq!(own_bool(&named_bool(&pointer)), OwnBool::Other);
        // In a function's body.
        let declared = json!({"kind": "DeclStmt", "inner": [named_bool(&own)]});
        let body = json!({"kind": "CompoundStmt", "inner": [declared]});
        let function = json!({"kind": "FunctionDecl", "inner": [body]});
        assert_eq!(own_bool(&function), OwnBool::Number);
    }

    #[test]
    fn a_bool_is_cs_own_only_in_a_file_without_another() {
        let read = json!({"type": {"qualType": "enum bool", "desugaredQualType": "bool"}});
        assert_eq!(value_type(&read, false), "_Bool");
        assert_eq!(value_type(&read, true), "bool");
        let named = json!({"type": {"qualType": "bool", "typeAliasDeclId": "0x1"}});
        assert_eq!(value_type(&named, false), "bool");
        // C's own keeps its name whatever the file calls `bool`.
        let of_c = json!({"type": {"qualType": "const _Bool"}});
        assert_eq!(value_type(&of_c, true), "_Bool");
    }

    #[test]
    fn a_cast_to_a_bool_of_the_programs_own_cuts_other_numbers() {
        let cast = |to: &str, from: &str| {
            let from = json!({"type": {"qualType": from}});
            json!({"kind": "CStyleCastExpr", "type": {"qualType": to}, "inner": [from]})
        };
        assert!(narrows(&cast("bool", "int"), true));
        assert!(!narrows(&cast("bool", "bool"), true));
        assert!(!narrows(&cast("int", "bool"), true));
        assert!(narrows(&cast("unsigned char", "bool"), true));
        assert!(!narrows(&cast("unsigned char", "bool"), false));
    }

    #[test]
    fn a_cast_to_a_type_of_unknown_width_cuts_other_numbers() {
        let cast = |to: &str, from: &str| {
            let from = json!({"type": {"qualType": from}});
            narrows(
                &json!({"kind": "CStyleCastExpr", "type": {"qualType": to}, "inner": [from]}),
                false,
            )
        };
        assert!(cast("enum tiny", "unsigned long"));
        assert!(cast("unsigned _BitInt(4)", "unsigned long"));
        assert!(!cast("enum tiny", "const enum tiny"));
        // Out of one it holds all there was.
        assert!(!cast("int", "enum tiny"));
        assert!(cast("short", "enum tiny"));
        // `(int)n` is taken for n, wider or not.
        assert!(!cast("int", "unsigned long"));
        assert!(!cast("long", "int"));
        assert!(cast("short", "int"));
        assert!(!cast("double", "int"));
    }

    fn var(id: &str) -> Value {
        json!({"kind": "DeclRefExpr", "type": {"qualType": "int"},
            "referencedDecl": {"kind": "VarDecl", "id": id}})
    }

    fn one_of(value: &str) -> Value {
        json!({"kind": "IntegerLiteral", "type": {"qualType": "int"}, "value": value})
    }

    fn cast(to: &str, from: &Value) -> Value {
        json!({"kind": "CStyleCastExpr", "type": {"qualType": to}, "inner": [from]})
    }

    fn op(kind: &str, opcode: &str, inner: &[&Value]) -> Value {
        json!({"kind": kind, "opcode": opcode, "type": {"qualType": "int"}, "inner": inner})
    }

    #[test]
    fn one_up_and_one_down_are_told_from_other_stores() {
        let (i, j) = (var("i"), var("j"));
        let (one, two) = (one_of("1"), one_of("2"));
        let compound = |o: &str, by: &Value| op("CompoundAssignOperator", o, &[&i, by]);
        let set = |o: &str, a: &Value, b: &Value| {
            let sum = op("BinaryOperator", o, &[a, b]);
            op("BinaryOperator", "=", &[&i, &sum])
        };
        for (n, by) in [
            (op("UnaryOperator", "++", &[&i]), By::Up),
            (compound("+=", &one), By::Up),
            (set("+", &i, &one), By::Up),
            (set("+", &one, &i), By::Up),
            (op("UnaryOperator", "--", &[&i]), By::Down),
            (compound("-=", &one), By::Down),
            (set("-", &i, &one), By::Down),
            (compound("+=", &two), By::Other),
            (compound("-=", &j), By::Other),
            (compound("*=", &one), By::Other),
            (set("+", &j, &one), By::Other),
            (set("+", &i, &two), By::Other),
            (set("-", &one, &i), By::Other),
            (set("*", &i, &one), By::Other),
            (op("BinaryOperator", "=", &[&i, &one]), By::Other),
            (op("UnaryOperator", "&", &[&i]), By::Other),
        ] {
            assert_eq!(change_of(&n), Some(("i", by)), "{n}");
        }
        assert_eq!(change_of(&op("UnaryOperator", "-", &[&i])), None);
        assert_eq!(change_of(&op("BinaryOperator", "+", &[&i, &one])), None);
        // What a pointer leads to is no variable.
        let behind = op("UnaryOperator", "*", &[&j]);
        assert_eq!(change_of(&op("UnaryOperator", "++", &[&behind])), None);
    }

    #[test]
    fn a_test_against_zero_says_where_it_ends() {
        let less = op("UnaryOperator", "-", &[&one_of("1")]);
        let of = |o: &str, a: &Value, b: &Value| {
            let cond = op("BinaryOperator", o, &[a, b]);
            above_zero(&cond, false).map(|(v, positive)| (v.to_string(), positive))
        };
        let (n, zero, one) = (var("n"), one_of("0"), one_of("1"));
        let ends = |positive: bool| Some(("n".to_string(), positive));
        assert_eq!(above_zero(&n, false), Some(("n", true)));
        assert_eq!(of(">", &n, &zero), ends(true));
        assert_eq!(of("!=", &n, &zero), ends(true));
        assert_eq!(of(">=", &n, &one), ends(true));
        assert_eq!(of("<", &zero, &n), ends(true));
        assert_eq!(of("<=", &one, &n), ends(true));
        assert_eq!(of(">=", &n, &zero), ends(false));
        assert_eq!(of(">", &n, &less), ends(false));
        assert_eq!(of("!=", &less, &n), ends(false));
        for (o, a, b) in [
            (">", &n, &one),
            (">=", &n, &less),
            ("<", &n, &zero),
            ("==", &n, &zero),
            (">", &zero, &n),
            (">", &n, &var("k")),
            ("-", &n, &zero),
        ] {
            assert_eq!(of(o, a, b), None, "{o} {a} {b}");
        }
        // Compared as a `size_t` it is never above -1; as a byte -1 is 255.
        let (large, byte) = (cast("unsigned long", &less), cast("unsigned char", &less));
        assert_eq!(of(">", &n, &large), None);
        assert_eq!(of("<", &large, &n), None);
        assert_eq!(of("!=", &n, &large), ends(false));
        assert_eq!(of("!=", &n, &byte), None);
    }

    #[test]
    fn a_number_less_one_is_not_one_cut_short() {
        let (n, one) = (var("n"), one_of("1"));
        let less = op("BinaryOperator", "-", &[&n, &one]);
        assert_eq!(less_one(&less, false), Some("n"));
        assert_eq!(less_one(&cast("unsigned long", &less), false), Some("n"));
        assert_eq!(less_one(&cast("unsigned char", &less), false), None);
        // Cut to a byte once, it is not made whole again.
        let twice = cast("int", &cast("unsigned char", &less));
        assert_eq!(less_one(&twice, false), None);
        // A byte less one is a byte, but no `signed char`.
        let mut byte = var("n");
        byte["type"] = json!({"qualType": "unsigned char"});
        let less = op("BinaryOperator", "-", &[&cast("int", &byte), &one]);
        assert_eq!(less_one(&cast("unsigned char", &less), false), Some("n"));
        assert_eq!(less_one(&cast("signed char", &less), false), None);
        for no in [
            op("BinaryOperator", "-", &[&n, &one_of("2")]),
            op("BinaryOperator", "-", &[&one, &n]),
            op("BinaryOperator", "+", &[&n, &one]),
            op("UnaryOperator", "-", &[&n]),
            n,
        ] {
            assert_eq!(less_one(&no, false), None, "{no}");
        }
    }

    #[test]
    fn the_size_of_what_may_be_empty_is_not_above_zero() {
        let size = |of: Value| json!({"kind": "UnaryExprOrTypeTraitExpr", "name": "sizeof", "argType": of});
        for ty in [
            "int",
            "char *",
            "char[3]",
            "int *[2][4]",
            "int (*)[3]",
            "const unsigned char[1]",
        ] {
            assert!(takes_a_byte(&size(json!({"qualType": ty}))), "{ty}");
        }
        for ty in [
            "struct none",
            "struct none[3]",
            "char[0]",
            "char[n]",
            "int[2][n]",
            "int[2][0]",
            "int[]",
        ] {
            assert!(!takes_a_byte(&size(json!({"qualType": ty}))), "{ty}");
        }
        let named = json!({"qualType": "word", "desugaredQualType": "struct none"});
        assert!(!takes_a_byte(&size(named)));
        // `sizeof buf` says its type in what it is asked about.
        let of = |ty: &str| json!({"kind": "UnaryExprOrTypeTraitExpr", "name": "sizeof", "inner": [{"kind": "DeclRefExpr", "type": {"qualType": ty}}]});
        assert!(takes_a_byte(&of("char[3]")));
        assert!(!takes_a_byte(&of("char[n]")));
        assert!(!takes_a_byte(&one_of("3")));
    }

    #[test]
    fn a_walk_steps_once_on_every_way_however_deep_the_branches_are() {
        let step = op("UnaryOperator", "++", &[&var("s")]);
        let block = |parts: &[Value]| json!({"kind": "CompoundStmt", "inner": parts});
        // `if (c) {} else if (c) {} .. else <last>`, n long.
        let chain = |n: usize, last: &Value| {
            let empty = block(&[]);
            (0..n).fold(
                last.clone(),
                |rest, _| json!({"kind": "IfStmt", "inner": [var("c"), empty, rest]}),
            )
        };
        let steps = |parts: &[Value]| {
            let body = block(parts);
            most_steps([None, Some(&body), None], &|v| v == "s")
        };
        let next = json!({"kind": "ContinueStmt"});
        let nothing = block(&[]);
        assert_eq!(steps(&[chain(5, &nothing), step.clone()]), 1);
        assert_eq!(steps(&[chain(5, &step)]), 1);
        assert_eq!(steps(&[chain(5, &step), step.clone()]), 2);
        let and_next = block(&[step.clone(), next.clone()]);
        assert_eq!(steps(&[chain(5, &and_next), step.clone()]), 1);
        // Past the depth it reads, blocks without a step still count none,
        // and any step in them is taken for two.
        assert_eq!(steps(&[chain(MAX_NESTED + 8, &nothing), step.clone()]), 1);
        assert_eq!(steps(&[chain(MAX_NESTED + 8, &next), step.clone()]), 1);
        assert_eq!(steps(&[chain(MAX_NESTED + 8, &step)]), 2);
        // An inner loop may take any number.
        let inner = json!({"kind": "WhileStmt", "inner": [var("c"), step.clone()]});
        assert_eq!(steps(&[inner]), 2);
        assert_eq!(steps(&[]), 0);
    }

    /// The type of an array whose size stands in 100000 or 200000
    /// parentheses is read in linear time. Before, what each `)` closes was
    /// read again.
    #[test]
    fn a_type_in_many_parentheses_reads_in_time() {
        let time = |n: usize| {
            let ty = format!("int[{}n{}]", "(".repeat(n), ")".repeat(n));
            let started = std::time::Instant::now();
            assert_eq!(code_of(&ty), Code::Reads);
            started.elapsed().as_secs_f64()
        };
        let (one, two) = (time(100_000), time(200_000));
        assert!(two < 3.0 * one + 1.0, "{one:.2}s, {two:.2}s");
        assert!(two < 10.0, "{two:.2}s");
    }
}
