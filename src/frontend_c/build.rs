//! clang syntax trees to the intermediate representation.
//!
//! - One module per `.c` file. A header's declarations go to the module of
//!   the `.c` file with the same name (`table.h` to `table.c`), or to a
//!   module of the header itself when there is none. A header read by
//!   several files is taken once.
//! - Structs are `interface` items, enums `enum` items, typedefs
//!   `type_alias` items, file-scope variables `const` items (`mutated`
//!   unless `const`, or a table of string literals the program only
//!   reads), function definitions `function` items. Prototypes and
//!   everything from the system headers are left out.
//! - `typedef struct {...} point;` and `typedef enum {...} status;` are
//!   one item, named by the typedef.
//! - The constants of an enum without a name are `const` items of the type
//!   C gives them (`int`). So are those of an enum whose values the program
//!   combines (`READ | WRITE`) or repeats, and the enum is a `type_alias`
//!   of its integer type: a Rust enum holds one of its values only.
//! - A name is the one its file sees: two `.c` files may each have a
//!   `struct entry` or a typedef `point` of their own.
//! - What v1 does not convert is listed in `unsupported` (stage 3
//!   decision 5 and 6, `docs/convert-c.md`).

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;

use super::clang;
use super::ctype::{self, Base, CType};
// `FILE_OPERATION_OUTSIDE_V1`: a call that changes files in a way no
// runtime function does (`remove`, `rename`, `fopen` with `r+`); `convert`
// stops on it before any model call, as for Python and TypeScript.
// `STD_FUNCTION_OUTSIDE_V1`, a standard function the runtime lacks, too.
use crate::ir::{
    DECLARATION_NOT_READ, EnumDecl, EnumMember, FILE_OPERATION_OUTSIDE_V1, Field, Function,
    FunctionName, Import, ImportedName, Interface, Item, Module, Param, Program,
    RUN_BY_ITSELF_OUTSIDE_V1, SCHEMA_VERSION, STD_FUNCTION_OUTSIDE_V1, Snippet, Span, Type,
    TypeAlias, Unsupported,
};
use crate::skeleton::RUNTIME_C_ON_USE;
use crate::text::cut;

/// One `.c` file's syntax tree, cut down to what the program needs: its
/// top-level declarations from project files (`.c` and `.h` in `src`),
/// as (project file, declaration), in clang's order.
pub struct Unit {
    /// Relative to `src`.
    pub file: String,
    pub decls: Vec<(String, Value)>,
}

/// The file clang names `raw` by, what [`clang::top_level_decls`] keeps: a
/// project file relative to `src`, or one the program includes that
/// `sources` lacks (`edit.inc`, a link), for [`unread`]. `None` for a system
/// header and for what clang makes up (`<built-in>`).
pub fn file_of(raw: &str, sources: &BTreeMap<String, String>) -> Option<String> {
    if raw.starts_with(['/', '<']) {
        return None;
    }
    let plain = || raw.trim_start_matches("./").to_string();
    Some(project_file(raw, sources).unwrap_or_else(plain))
}

/// The entry for a declaration of an included file that is not read, if the
/// program loses something with it: a prototype says nothing more than the
/// calls. `text` is the file's, when it can be read.
pub fn unread(file: &str, node: &Value, text: &str) -> Option<Unsupported> {
    let lost = match clang::kind(node) {
        "FunctionDecl" => clang::children(node)
            .iter()
            .any(|child| clang::kind(child) == "CompoundStmt"),
        "VarDecl" => {
            node.get("init").is_some()
                || node.get("storageClass").and_then(Value::as_str) != Some("extern")
        }
        "RecordDecl" => record_is_complete(node),
        "EnumDecl" | "TypedefDecl" => true,
        _ => false,
    };
    if !lost {
        return None;
    }
    let (line, column) = line_col(text, node_offset(node).unwrap_or(0));
    let source = text.lines().nth(line as usize - 1);
    let shown = source.or(clang::name(node)).unwrap_or("").trim();
    Some(Unsupported {
        file: file.to_string(),
        line,
        column,
        construct: DECLARATION_NOT_READ.into(),
        excerpt: shown.chars().take(EXCERPT_CHARS).collect(),
    })
}

/// The headers of the C11 standard library.
const STANDARD_HEADERS: &[&str] = &[
    "assert.h",
    "complex.h",
    "ctype.h",
    "errno.h",
    "fenv.h",
    "float.h",
    "inttypes.h",
    "iso646.h",
    "limits.h",
    "locale.h",
    "math.h",
    "setjmp.h",
    "signal.h",
    "stdalign.h",
    "stdarg.h",
    "stdatomic.h",
    "stdbool.h",
    "stddef.h",
    "stdint.h",
    "stdio.h",
    "stdlib.h",
    "stdnoreturn.h",
    "string.h",
    "tgmath.h",
    "threads.h",
    "time.h",
    "uchar.h",
    "wchar.h",
    "wctype.h",
];

/// Standard headers whose use is outside v1 (decision 5), and why.
const HEADERS_OUTSIDE_V1: &[(&str, &str)] = &[
    ("setjmp.h", "setjmp"),
    ("signal.h", "signals"),
    ("threads.h", "threads"),
    ("stdatomic.h", "threads (atomics)"),
    ("locale.h", "locale (the runtime is the C locale only)"),
];

/// Longest excerpt of a source line.
const EXCERPT_CHARS: usize = 120;

/// Most bytes of a reason, which may have a text of the program in it (a
/// `scanf` format, an `fopen` mode, the path of a file): the report has one
/// for each call or field.
const REASON_BYTES: usize = 300;

/// A top-level declaration of a project file.
struct Decl<'a> {
    file: String,
    node: &'a Value,
}

/// What a declared tag or typedef names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Struct,
    Enum,
    /// A typedef that is an item of its own.
    Alias,
}

/// Where a declared tag or typedef went: its module and item name.
#[derive(Debug, Clone)]
struct Place {
    module: String,
    item: String,
    kind: Kind,
    /// The headers that declare it: the files that include one see it.
    headers: BTreeSet<String>,
    /// The file that defines it; `None` when it is only named there
    /// (`struct entry;`).
    defined: Option<String>,
    /// The type a typedef gives the name to, as clang writes it.
    means: String,
}

/// The tags or typedefs of the program by name. Two files may each declare
/// their own under one name.
#[derive(Debug, Default)]
struct Places(BTreeMap<String, Vec<Place>>);

impl Places {
    /// Adds a declaration; the first of a module gives the item.
    fn add(&mut self, name: &str, place: Place) {
        let places = self.0.entry(name.to_string()).or_default();
        match places.iter_mut().find(|p| p.module == place.module) {
            Some(known) => {
                known.headers.extend(place.headers);
                known.defined = known.defined.take().or(place.defined);
            }
            None => places.push(place),
        }
    }

    /// The definition of `name` in `module` itself.
    fn own(&self, name: &str, module: &str) -> Option<&Place> {
        let places = self.0.get(name)?;
        places
            .iter()
            .find(|p| p.defined.is_some() && p.module == module)
    }

    /// Whether other files see the definition of `name` in `module`: a
    /// header has it, or names the tag (`typedef struct list list;`).
    fn is_exported(&self, name: &str, module: &str) -> bool {
        let places = self.0.get(name).into_iter().flatten();
        places
            .filter(|p| !p.headers.is_empty())
            .any(|p| p.module == module || p.defined.is_none())
    }
}

struct Builder<'a> {
    sources: &'a BTreeMap<String, String>,
    c_files: &'a [String],
    /// The module whose declarations are being read: names are looked up
    /// from there.
    module: String,
    /// The `.c` files clang read each project file with.
    readers: BTreeMap<&'a str, BTreeSet<&'a str>>,
    /// By tag; also by the typedef that names a struct without a tag.
    structs: Places,
    enums: Places,
    /// [`Kind::Struct`]: the typedef names a struct of its own name
    /// (`typedef struct {...} point;`, `typedef struct point point;`).
    /// [`Kind::Enum`]: it names an enum without a tag, which is the item.
    typedefs: Places,
    /// The values and C types of the enum constants by name, in the unit
    /// being read.
    enum_values: BTreeMap<String, (i128, Option<IntType>)>,
    /// The integer type C keeps each enum in, by its name in clang's types
    /// (`enum level`, or its typedef), as the enums before give it.
    enum_types: BTreeMap<String, Option<IntType>>,
    /// The width of each field of the structs that have bit fields, by module
    /// and item: `None` for any other field.
    bit_fields: BTreeMap<(String, String), Vec<Option<BitField>>>,
    /// The integer type of the last enum without a name, for the variable
    /// or field declared with it (`enum { ON, OFF } lamp;`).
    unnamed_enum_type: &'static str,
    /// Names of enums and enum constants the program combines
    /// ([`combined_enums`]).
    combined: BTreeSet<String>,
    /// File-scope variables the program may change ([`changed_globals`]).
    changed: BTreeSet<String>,
    /// File-scope variables, by module, that have an initializer: another
    /// declaration of one (`static int n;`) says nothing about its value.
    initialized: BTreeSet<(String, String)>,
    /// String tables read so far, by module and name, and the sum of their
    /// sizes ([`Builder::table`]).
    tables: BTreeSet<(String, String)>,
    table_cells: u64,
    unsupported: Vec<Unsupported>,
    uses_qsort: bool,
    /// The functions given to the library's `qsort` by name, each with the
    /// file of the call ([`answers_left_out`]).
    comparisons: BTreeSet<(String, String)>,
    /// The program calls the library's `srand` ([`SEED_SOURCES`]).
    uses_srand: bool,
    /// The program gives `atexit` a function where `main` reaches it, or has
    /// a `destructor` ([`ENDS_WITHOUT_ATEXIT`]).
    runs_at_exit: bool,
    /// A `scanf` format has a `%s` or `%[` without a width.
    scanf_no_width: bool,
    /// [`Program::library_calls`].
    library_calls: BTreeSet<String>,
    /// A note for each enum whose constants have another type before GCC 13
    /// ([`Builder::enum_members`]).
    enum_notes: BTreeSet<String>,
    /// What [`reached_from_main`] gives.
    reached: Option<BTreeSet<String>>,
    /// Uses of [`PROCESS_OUTSIDE_V1`] and, in a program that has something
    /// for its end, of [`ENDS_WITHOUT_ATEXIT`] in functions `main` does not
    /// reach, as `function: call`: a note.
    unreached_calls: BTreeSet<String>,
    /// Functions the project defines: a call of one is never a standard
    /// function outside v1, whatever its name. One it only declares
    /// (`int fork(void);`) is the library's.
    project_functions: BTreeSet<String>,
    /// Pointer parameters (clang node ids) used as arrays, also through
    /// calls ([`pointer_params`]).
    indexed: BTreeSet<String>,
    /// Pointer parameters used only as `*p` and `p->field`.
    deref_only: BTreeSet<String>,
    /// Pointer parameters the body compares with NULL
    /// ([`BodyFacts::null_checked`]).
    null_checked: BTreeSet<String>,
}

/// Standard C functions the runtime does not have (issue #28): a call of
/// one is outside v1 and listed, rather than left to the model to invent.
/// String and memory functions (`strlen`, `memcpy`, `malloc`) are not here:
/// the model writes them with Rust's own types.
const STD_OUTSIDE_V1: &[&str] = &[
    "rand_r",
    "random",
    "srandom",
    "drand48",
    "vscanf",
    "vfscanf",
    "vsscanf",
    "strtold",
    "time",
    "clock",
    "difftime",
    "mktime",
    "localtime",
    "gmtime",
    "localtime_r",
    "gmtime_r",
    "strftime",
    "ctime",
    "asctime",
    "timespec_get",
    "fgetpos",
    "fsetpos",
    "getdelim",
    "gets",
    "setvbuf",
    "setbuf",
    "vprintf",
    "vfprintf",
    "vsnprintf",
    "vsprintf",
    "system",
    "popen",
    "pclose",
    // Lists of functions the runtime's `exit` does not have (`atexit` is
    // its own).
    "on_exit",
    "at_quick_exit",
];

/// Functions that start or wait for another process, handle, send or wait
/// for a signal or jump out of a function (issue #317): nothing in the
/// runtime or in safe Rust without `std::process` does what they do. A call
/// `main` reaches stops the conversion like one of [`STD_OUTSIDE_V1`].
/// `write`, `strtok` or `opendir` are not here: the model can write those
/// with `std`.
///
/// The two that start a thread are here for the runtime's sake. Its streams
/// are `thread_local!` and `exit` writes out those of its own thread only,
/// so with `std::thread` what another thread printed and did not flush
/// would be lost without a word.
const PROCESS_OUTSIDE_V1: &[&str] = &[
    "fork",
    "vfork",
    "posix_spawn",
    "posix_spawnp",
    "execl",
    "execle",
    "execlp",
    "execv",
    "execve",
    "execvp",
    "execvpe",
    "fexecve",
    "wait",
    "wait3",
    "wait4",
    "waitid",
    "waitpid",
    "pthread_create",
    "thrd_create",
    "signal",
    "sigaction",
    "kill",
    "alarm",
    "pause",
    "setjmp",
    "sigsetjmp",
    "longjmp",
    "siglongjmp",
    // What the macros `setjmp` and `sigsetjmp` of glibc call.
    "_setjmp",
    "__sigsetjmp",
];

/// Functions that end a program without what `atexit` was given and without
/// its `destructor`s (`raise` unless the signal does nothing). The runtime's
/// only end, `exit`, calls both, so in a program that has either
/// ([`Builder::runs_at_exit`]) a use `main` reaches is outside v1 (issue
/// #316). In any other the model writes the end: 40 of 2,613 public programs
/// call `abort`, one of them with `atexit`.
const ENDS_WITHOUT_ATEXIT: &[&str] = &["_exit", "_Exit", "quick_exit", "abort", "raise"];

/// Functions whose result changes from run to run, besides those of
/// [`STD_OUTSIDE_V1`]: in a program that calls `srand` they are where its
/// seed comes from, and then `rand` gives other numbers on every run.
const SEED_SOURCES: &[&str] = &[
    "getpid",
    "getppid",
    "gettimeofday",
    "clock_gettime",
    "getrandom",
    "getentropy",
    "arc4random",
];

/// Reads a `scanf` format: whether a `%s` or `%[` in it has no width, or
/// the first conversion the runtime's `scan` does not have (`%p`, `%ms`,
/// `%Lf`, a `%[` without its `]`).
fn scanf_format(fmt: &[u8]) -> Result<bool, String> {
    let mut no_width = false;
    let mut i = 0;
    while i < fmt.len() {
        i += 1;
        if !fmt[i - 1].is_ascii() {
            // glibc reads it by the locale.
            return Err("a character outside ASCII in its format".to_string());
        }
        if fmt[i - 1] != b'%' {
            continue;
        }
        let from = i;
        let skip = |mut at: usize, bytes: &[u8]| {
            while fmt.get(at).is_some_and(|b| bytes.contains(b)) {
                at += 1;
            }
            at
        };
        let width = from + usize::from(fmt.get(from) == Some(&b'*'));
        let length = skip(width, b"0123456789");
        let at = skip(length, b"hlzjt");
        let known = match (fmt.get(at), &fmt[length..at]) {
            (Some(b'd' | b'i' | b'u' | b'x' | b'X' | b'o' | b'n'), length) => {
                matches!(
                    length,
                    b"" | b"h" | b"hh" | b"l" | b"ll" | b"z" | b"j" | b"t"
                )
            }
            // `%as`, `%a[`: an allocated string in old GNU C.
            (Some(b'a'), _) if matches!(fmt.get(at + 1), Some(b's' | b'S' | b'[')) => false,
            (Some(b'e' | b'E' | b'f' | b'F' | b'g' | b'G' | b'a' | b'A'), length) => {
                matches!(length, b"" | b"l")
            }
            (Some(b'c' | b's' | b'[' | b'%'), length) => length.is_empty(),
            _ => false,
        };
        // Past a `%[...]`: a first `]` (after `^`) is one of its bytes.
        let end = if known && fmt[at] == b'[' {
            let first = at + 1 + usize::from(fmt.get(at + 1) == Some(&b'^'));
            let rest = fmt.get(first + 1..).unwrap_or_default();
            rest.iter().position(|b| *b == b']').map(|n| first + n + 2)
        } else {
            known.then_some(at + 1)
        };
        let Some(end) = end else {
            let letters = b"diouxXeEfFgGaAcsCSpnb[%";
            let len = fmt[from..]
                .iter()
                .position(|b| letters.contains(b))
                .map_or(fmt.len() - from, |n| {
                    n + 1 + usize::from(fmt[from + n] == b'a')
                });
            return Err(format!(
                "%{}",
                String::from_utf8_lossy(&fmt[from..from + len])
            ));
        };
        no_width |= matches!(fmt[at], b's' | b'[') && width == length && width == from;
        i = end;
    }
    Ok(no_width)
}

/// Whether C runs a function by itself, before `main` or after it
/// (`__attribute__((constructor))`, `destructor`).
fn runs_by_itself(function: &Value) -> bool {
    clang::children(function)
        .iter()
        .any(|c| matches!(clang::kind(c), "ConstructorAttr" | "DestructorAttr"))
}

/// The text of the attribute `name`, which clang's tree gives no values of:
/// where it is written in the file `text`, else in any file of the program.
/// It is in another one, which the tree does not name here, when a macro
/// writes it (`#define AUTO __attribute__((cleanup(drop)))`) or an earlier
/// declaration of the function does.
fn attribute_texts<'a>(
    attribute: &Value,
    name: &str,
    text: &'a str,
    sources: &'a BTreeMap<String, String>,
) -> Vec<&'a str> {
    let is = |t: &&str| {
        let word = t.split('(').next().unwrap_or("");
        let word = word.rsplit(':').next().unwrap_or("");
        word.trim().trim_matches('_') == name
    };
    let places = [
        clang::byte_range(attribute),
        clang::spelled_range(attribute),
    ];
    let inherited = attribute.get("inherited").is_some();
    let own = places[0].and_then(|(start, end)| text.get(start..end));
    if let Some(own) = own.filter(|t| !inherited && is(t)) {
        return vec![own];
    }
    let places = places.into_iter().flatten();
    places
        .flat_map(|(start, end)| sources.values().filter_map(move |t| t.get(start..end)))
        .filter(is)
        .collect()
}

/// The function C calls at the end of a variable's scope, for a `cleanup`
/// attribute of it in the file `text`. A clang whose tree does not name it
/// leaves the words of the attribute.
fn cleanup_names<'a>(
    attribute: &'a Value,
    text: &'a str,
    sources: &'a BTreeMap<String, String>,
) -> Vec<&'a str> {
    if let Some(function) = attribute.get("cleanup_function").and_then(clang::name) {
        return vec![function];
    }
    attribute_texts(attribute, "cleanup", text, sources)
        .into_iter()
        .flat_map(|t| t.split(|c: char| !c.is_alphanumeric() && c != '_'))
        .collect()
}

/// The functions the size of an array calls (`char row[wait(0) + 2]`):
/// clang gives a size that is no constant only in the text of the type.
fn called_in_a_size(variable: &Value) -> impl Iterator<Item = &str> {
    let text = clang::qual_type(variable).map_or("", |(text, _)| text);
    let sizes = text.split_once('[').map_or("", |(_, sizes)| sizes);
    sizes.match_indices('(').filter_map(|(at, _)| {
        let before = sizes[..at].trim_end();
        let name = before.rsplit(|c: char| !c.is_alphanumeric() && c != '_');
        name.into_iter().next().filter(|name| !name.is_empty())
    })
}

/// The priority in the text of a `constructor` or `destructor` attribute:
/// without a number it is 65535 (gcc's "Common Attributes").
/// `None` when it is not a plain number (`constructor(FIRST)`; `0101` is 65
/// in C).
fn priority(text: &str) -> Option<u16> {
    let Some((_, rest)) = text.split_once('(') else {
        return Some(u16::MAX);
    };
    let number = rest.trim_end().strip_suffix(')')?.trim();
    let plain = !number.starts_with(['0', '+']) || number == "0";
    number.parse().ok().filter(|_| plain)
}

/// The functions `main` reaches: those its body names (a call, a function
/// handed on, or one a variable's `cleanup` attribute or the size of an
/// array calls), those their bodies name, and those the first values of the
/// global variables name.
/// So are the functions C runs by itself and what they name. By name alone:
/// two static functions of one name are reached together. `None` without a
/// `main`: any may be called.
fn reached_from_main(
    decls: &[Decl],
    sources: &BTreeMap<String, String>,
) -> Option<BTreeSet<String>> {
    let mut names: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    let mut next = vec!["main"];
    for decl in decls {
        let text = sources.get(&decl.file).map_or("", String::as_str);
        let mut named = BTreeSet::new();
        let mut stack = vec![decl.node];
        while let Some(node) = stack.pop() {
            named.extend(callee_name(node));
            match clang::kind(node) {
                "CleanupAttr" => named.extend(cleanup_names(node, text, sources)),
                "VarDecl" => named.extend(called_in_a_size(node)),
                _ => {}
            }
            stack.extend(clang::children(node));
        }
        match clang::name(decl.node) {
            Some(name) if clang::kind(decl.node) == "FunctionDecl" => {
                names.entry(name).or_default().extend(named);
                if runs_by_itself(decl.node) {
                    next.push(name);
                }
            }
            _ => next.extend(named),
        }
    }
    names.contains_key("main").then(|| {
        let mut reached = BTreeSet::new();
        while let Some(name) = next.pop() {
            if reached.insert(name.to_string()) {
                next.extend(names.get(name).into_iter().flatten());
            }
        }
        reached
    })
}

/// Whether a declaration's code calls the function `name`.
fn calls(node: &Value, name: &str) -> bool {
    let mut stack = vec![node];
    while let Some(node) = stack.pop() {
        let inner = clang::children(node);
        if clang::kind(node) == "CallExpr" && inner.first().and_then(callee_name) == Some(name) {
            return true;
        }
        stack.extend(inner);
    }
    false
}

/// Standard functions that take arrays, with the argument positions that
/// are arrays: a pointer parameter passed there is a slice (Momus on
/// issue #28: `void reset(int *a) { memset(a, 0, N * sizeof *a); }` must
/// not be `&mut i32`). `bsearch`'s key (position 0) is one value.
const ARRAY_ARGUMENTS: &[(&str, &[usize])] = &[
    ("memset", &[0]),
    ("memcpy", &[0, 1]),
    ("memmove", &[0, 1]),
    ("memcmp", &[0, 1]),
    ("qsort", &[0]),
    ("bsearch", &[1]),
];

/// Standard functions that only read what they print, with the place of
/// the first printed argument (1 is the first argument). C gives those
/// arguments no parameter type, so a `char` row goes as `char *`.
const PRINTED_ARGUMENTS: &[(&str, usize)] = &[
    ("printf", 2),
    ("fprintf", 3),
    ("sprintf", 3),
    ("snprintf", 4),
];

/// Standard functions that return a pointer into the array they take as
/// `const`, with the place of that argument (1 is the first argument).
const POINTER_INSIDE: &[(&str, usize)] = &[
    ("strchr", 1),
    ("strrchr", 1),
    ("strstr", 1),
    ("strpbrk", 1),
    ("memchr", 1),
    ("bsearch", 2),
];

/// Standard functions that put such a pointer where their second argument
/// points, unless it is `NULL` (`strtol(text, &end, 10)`).
const END_POINTER: &[&str] = &[
    "strtod",
    "strtof",
    "strtoimax",
    "strtol",
    "strtold",
    "strtoll",
    "strtoul",
    "strtoull",
    "strtoumax",
];

/// What a function body does with its parameters (by clang node id).
#[derive(Debug, Default)]
struct BodyFacts {
    /// Used as arrays in the body itself: `p[i]`, `p + n`, `p - n`, `p++`,
    /// `--p`, `p += n`, passed to an [`ARRAY_ARGUMENTS`] position, or put
    /// in a local pointer (`int *q = p;`, `q = p`).
    indexed: BTreeSet<String>,
    /// Passed to a function other than those: (callee, argument position,
    /// parameter id), for [`pointer_params`] to follow.
    passed: Vec<(String, usize, String)>,
    /// Used: every place the body names the parameter.
    used: BTreeSet<String>,
    /// Used other than as `*p`, `p->field` or a call argument.
    other_use: BTreeSet<String>,
    /// Compared with NULL: `p == NULL`, `p != 0`, `!p`, or `p` as a
    /// condition (`if (p)`, `p && ...`, `p ? a : b`), issue #35.
    null_checked: BTreeSet<String>,
}

/// Whether an expression is the null pointer constant (`NULL`, `0`,
/// `(void *)0`), through casts and parentheses.
fn is_null_constant(node: &Value) -> bool {
    let mut n = node;
    while matches!(
        clang::kind(n),
        "ImplicitCastExpr" | "ParenExpr" | "CStyleCastExpr"
    ) {
        match clang::children(n).first() {
            Some(c) => n = c,
            None => return false,
        }
    }
    match clang::kind(n) {
        "GNUNullExpr" => true,
        "IntegerLiteral" => n.get("value").and_then(Value::as_str) == Some("0"),
        _ => false,
    }
}

/// How an expression is used by the nearest node above it that is not a
/// cast or parentheses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Use {
    /// `*p`
    Deref,
    /// `p->field`
    Arrow,
    /// An argument of a call ([`BodyFacts::passed`] decides).
    Passed,
    Other,
}

/// The parameter id an operand names, through casts and parentheses
/// (`pointer_only`: only when its type is a pointer or an array).
fn param_of(node: &Value, pointer_only: bool) -> Option<String> {
    let mut n = node;
    while matches!(
        clang::kind(n),
        "ImplicitCastExpr" | "ParenExpr" | "CStyleCastExpr"
    ) {
        n = clang::children(n).first()?;
    }
    if clang::kind(n) != "DeclRefExpr" {
        return None;
    }
    let target = n.get("referencedDecl")?;
    if target.get("kind").and_then(Value::as_str) != Some("ParmVarDecl") {
        return None;
    }
    let ty = clang::qual_type(n).map_or("", |(q, _)| q);
    if pointer_only && !ty.contains('*') && !ty.contains('[') {
        return None;
    }
    target.get("id").and_then(Value::as_str).map(str::to_string)
}

/// Whether a declaration or expression has a pointer type.
fn is_pointer(node: &Value) -> bool {
    clang::qual_type(node).is_some_and(|(q, _)| q.contains('*'))
}

/// Whether an assignment target is a local pointer variable (not a
/// parameter, a field or `*q`).
fn is_local_pointer(node: &Value) -> bool {
    let mut n = node;
    while matches!(clang::kind(n), "ImplicitCastExpr" | "ParenExpr") {
        match clang::children(n).first() {
            Some(c) => n = c,
            None => return false,
        }
    }
    clang::kind(n) == "DeclRefExpr"
        && is_pointer(n)
        && n.get("referencedDecl")
            .and_then(|d| d.get("kind"))
            .and_then(Value::as_str)
            == Some("VarDecl")
}

fn body_facts(node: &Value, used_as: Use, facts: &mut BodyFacts) {
    let children = clang::children(node);
    let opcode = node.get("opcode").and_then(Value::as_str).unwrap_or("");
    let kind = clang::kind(node);
    if kind == "DeclRefExpr"
        && let Some(id) = param_of(node, false)
    {
        facts.used.insert(id.clone());
        if used_as == Use::Other {
            facts.other_use.insert(id);
        }
    }
    let mut indexed: Vec<String> = Vec::new();
    // Call arguments a later pass follows into the callee.
    let mut followed = false;
    match kind {
        "BinaryOperator" if matches!(opcode, "==" | "!=") && children.len() == 2 => {
            for (p, other) in [(&children[0], &children[1]), (&children[1], &children[0])] {
                if is_null_constant(other)
                    && let Some(id) = param_of(p, true)
                {
                    facts.null_checked.insert(id);
                }
            }
        }
        "UnaryOperator" if opcode == "!" => {
            facts
                .null_checked
                .extend(children.first().and_then(|c| param_of(c, true)));
        }
        // C has no conversion to bool: a condition is the pointer itself
        // (`if (p)`, `while (p)`, `p ? a : b`, `p && q`).
        "IfStmt" | "WhileStmt" | "ConditionalOperator" => {
            facts
                .null_checked
                .extend(children.first().and_then(|c| param_of(c, true)));
        }
        "DoStmt" => {
            facts
                .null_checked
                .extend(children.get(1).and_then(|c| param_of(c, true)));
        }
        "ForStmt" => {
            facts
                .null_checked
                .extend(children.get(2).and_then(|c| param_of(c, true)));
        }
        "BinaryOperator" if matches!(opcode, "&&" | "||") => {
            facts
                .null_checked
                .extend(children.iter().filter_map(|c| param_of(c, true)));
        }
        _ => {}
    }
    match kind {
        "ArraySubscriptExpr" => indexed.extend(children.first().and_then(|c| param_of(c, false))),
        "UnaryOperator" if matches!(opcode, "++" | "--") => {
            indexed.extend(children.first().and_then(|c| param_of(c, true)));
        }
        "BinaryOperator" if matches!(opcode, "+" | "-") => {
            indexed.extend(children.iter().find_map(|c| param_of(c, true)));
        }
        "CompoundAssignOperator" if matches!(opcode, "+=" | "-=") => {
            indexed.extend(children.first().and_then(|c| param_of(c, true)));
        }
        // `q = p` with a local pointer `q`.
        "BinaryOperator"
            if opcode == "=" && children.len() == 2 && is_local_pointer(&children[0]) =>
        {
            indexed.extend(param_of(&children[1], true));
        }
        // `int *q = p;`
        "VarDecl" if is_pointer(node) => {
            indexed.extend(children.first().and_then(|c| param_of(c, true)));
        }
        "CallExpr" => {
            if let Some(callee) = children.first().and_then(callee_name) {
                let array_at = ARRAY_ARGUMENTS
                    .iter()
                    .find(|(name, _)| *name == callee)
                    .map(|(_, at)| *at);
                followed = array_at.is_none();
                for (pos, arg) in children.iter().skip(1).enumerate() {
                    let Some(id) = param_of(arg, true) else {
                        continue;
                    };
                    match array_at {
                        Some(at) if at.contains(&pos) => indexed.push(id),
                        Some(_) => {}
                        None => facts.passed.push((callee.to_string(), pos, id)),
                    }
                }
            }
        }
        _ => {}
    }
    facts.indexed.extend(indexed);
    let inner = match kind {
        "ImplicitCastExpr" | "ParenExpr" => used_as,
        "UnaryOperator" if opcode == "*" => Use::Deref,
        "MemberExpr" if node.get("isArrow").and_then(Value::as_bool) == Some(true) => Use::Arrow,
        _ => Use::Other,
    };
    for (i, child) in children.iter().enumerate() {
        let used_as = if followed && i > 0 {
            Use::Passed
        } else {
            inner
        };
        body_facts(child, used_as, facts);
    }
}

/// One function definition's parameters, for [`pointer_params`].
struct FnParams {
    name: String,
    /// Parameter ids in order, each with whether a length parameter
    /// follows it (an integer named like one, [`crate::ir::is_length_name`]).
    params: Vec<(String, bool)>,
    facts: BodyFacts,
}

/// The pointer parameters (clang node ids) of every function definition
/// that are arrays, and those that are one value, also through calls.
///
/// - Arrays: [`BodyFacts::indexed`], and a parameter passed to a project
///   function where that function takes a slice: an array parameter
///   there, or one a length follows that is not one value.
/// - One value: used only as `*p`, `p->field`, or passed to a project
///   function where that function takes one value; passed anywhere else
///   (`strlen(p)`, a slice parameter) it is not.
///
/// Both follow calls to a fixed point (arrays only grow, one-value
/// parameters only shrink). A name defined twice (two `static` functions)
/// counts for both.
fn pointer_params(fns: &[FnParams]) -> (BTreeSet<String>, BTreeSet<String>) {
    let mut indexed: BTreeSet<String> = fns
        .iter()
        .flat_map(|f| f.facts.indexed.iter().cloned())
        .collect();
    let mut one_value: BTreeSet<String> = fns
        .iter()
        .flat_map(|f| {
            f.facts
                .used
                .iter()
                .filter(|id| !f.facts.other_use.contains(*id))
                .cloned()
        })
        .collect();
    loop {
        let mut changed = false;
        for f in fns {
            for (callee, pos, id) in &f.facts.passed {
                let targets: Vec<&(String, bool)> = fns
                    .iter()
                    .filter(|g| g.name == *callee)
                    .filter_map(|g| g.params.get(*pos))
                    .collect();
                let slice = targets.iter().any(|(gid, len_follows)| {
                    indexed.contains(gid) || (*len_follows && !one_value.contains(gid))
                });
                if slice && indexed.insert(id.clone()) {
                    changed = true;
                }
                if (slice || targets.is_empty()) && one_value.remove(id) {
                    changed = true;
                }
            }
        }
        if !changed {
            return (indexed, one_value);
        }
    }
}

/// The file-scope variables, by name, that some code of the program may
/// change: every one named other than where its value is only read. `x`,
/// `T[i]`, `*T` and `s.field` as values, `T` or `&x` handed to a pointer to
/// `const` (`const char *const *`, `const void *`), text printed
/// ([`PRINTED_ARGUMENTS`]), compared, or under `sizeof` only read it;
/// assigned to, or handed to any other pointer (`&x`), it may change. So it
/// may through the pointer `strchr` and the like return
/// ([`POINTER_INSIDE`], [`END_POINTER`]). A pointer cast back from `const`
/// is not followed.
/// The files share the names: a `static` variable counts as changed when
/// another file changes its own of the same name.
fn changed_globals(units: &[Unit]) -> BTreeSet<String> {
    let mut changed = BTreeSet::new();
    for unit in units {
        // Variables declared in a function, by id (ids are per file).
        let mut locals = BTreeSet::new();
        for (_, decl) in &unit.decls {
            let in_function = clang::kind(decl) == "FunctionDecl";
            global_uses(decl, false, in_function, &mut locals, &mut changed);
        }
    }
    changed
}

/// Walks an expression or declaration for [`changed_globals`]. `read_only`:
/// what `node` names is only read where it stands.
fn global_uses(
    node: &Value,
    read_only: bool,
    in_function: bool,
    locals: &mut BTreeSet<String>,
    changed: &mut BTreeSet<String>,
) {
    let opcode = node.get("opcode").and_then(Value::as_str).unwrap_or("");
    let read_only = match clang::kind(node) {
        "DeclRefExpr" => {
            if !read_only
                && let Some(variable) = node.get("referencedDecl")
                && clang::kind(variable) == "VarDecl"
                && !locals.contains(&node_id(variable))
                && let Some(name) = clang::name(variable)
            {
                changed.insert(name.to_string());
            }
            return;
        }
        // An `extern` declaration in a function names the file's variable.
        "VarDecl" if in_function => {
            if node.get("storageClass").and_then(Value::as_str) != Some("extern") {
                locals.insert(node_id(node));
            }
            false
        }
        "ImplicitCastExpr" => {
            read_only
                || node.get("castKind").and_then(Value::as_str) == Some("LValueToRValue")
                || points_to_const(node)
        }
        "UnaryExprOrTypeTraitExpr" => true,
        "ParenExpr" | "ArraySubscriptExpr" | "MemberExpr" => read_only,
        "UnaryOperator" if matches!(opcode, "*" | "&") => read_only,
        "BinaryOperator" if matches!(opcode, "+" | "-") => read_only,
        "BinaryOperator" => matches!(opcode, "==" | "!=" | "<" | ">" | "<=" | ">="),
        _ => false,
    };
    // The arguments of a call come after the function it calls.
    let callee = clang::children(node)
        .first()
        .filter(|_| clang::kind(node) == "CallExpr")
        .and_then(callee_name);
    let place = |of: &[(&str, usize)]| {
        of.iter()
            .find(|(name, _)| Some(*name) == callee)
            .map_or(usize::MAX, |(_, at)| *at)
    };
    let printed = place(PRINTED_ARGUMENTS);
    let gives_end = callee.is_some_and(|name| END_POINTER.contains(&name))
        && !clang::children(node).get(2).is_some_and(is_null_constant);
    let inside = if gives_end { 1 } else { place(POINTER_INSIDE) };
    for (at, child) in clang::children(node).iter().enumerate() {
        let child = if at == inside {
            without_const(child)
        } else {
            child
        };
        // Text only: `%n` writes through its `int *`.
        let read_only = read_only || (at >= printed && points_to_char(child));
        global_uses(child, read_only, in_function, locals, changed);
    }
}

/// Whether an expression is a `char *`.
fn points_to_char(node: &Value) -> bool {
    clang::qual_type(node)
        .and_then(|(text, _)| ctype::parse(text))
        .is_some_and(|ty| {
            matches!(ty, CType::Pointer { target, .. }
                if matches!(*target, CType::Base { name: Base::Builtin("char"), .. }))
        })
}

/// The enums, by tag, typedef or constant, whose values the program
/// combines as bits: an operand of `|`, `&`, `^`, `~` or their assignments
/// is one of its constants or has its type; and the enum a typedef calls
/// `bool`, which C gives the result of any comparison and any other number
/// (`return n;`). By name over all files, so one of the same name elsewhere
/// counts too: an integer type is right for any enum.
fn combined_enums(units: &[Unit]) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    let mut todo: Vec<&Value> = units
        .iter()
        .flat_map(|unit| unit.decls.iter().map(|(_, node)| node))
        .collect();
    while let Some(node) = todo.pop() {
        let children = clang::children(node);
        let opcode = node.get("opcode").and_then(Value::as_str).unwrap_or("");
        let combines = match clang::kind(node) {
            "BinaryOperator" => matches!(opcode, "|" | "&" | "^"),
            "CompoundAssignOperator" => matches!(opcode, "|=" | "&=" | "^="),
            "UnaryOperator" => opcode == "~",
            _ => false,
        };
        if combines {
            for operand in children {
                enum_names(operand, &mut found);
            }
        }
        if clang::kind(node) == "TypedefDecl" && clang::name(node) == Some("bool") {
            enum_names(node, &mut found);
        }
        todo.extend(children);
    }
    found
}

/// The enum names of an operand, through casts, parentheses and `? :`.
fn enum_names(node: &Value, found: &mut BTreeSet<String>) {
    if let Some((written, plain)) = clang::qual_type(node) {
        for text in [Some(written), plain].into_iter().flatten() {
            if let Some(CType::Base {
                name: Base::Enum(name) | Base::Typedef(name),
                ..
            }) = ctype::parse(text)
            {
                found.insert(name);
            }
        }
    }
    match clang::kind(node) {
        "ImplicitCastExpr" | "ParenExpr" | "CStyleCastExpr" | "ConstantExpr" => {
            for child in clang::children(node) {
                enum_names(child, found);
            }
        }
        "ConditionalOperator" => {
            for branch in clang::children(node).iter().skip(1) {
                enum_names(branch, found);
            }
        }
        "DeclRefExpr" => {
            if let Some(constant) = node.get("referencedDecl")
                && clang::kind(constant) == "EnumConstantDecl"
            {
                found.extend(clang::name(constant).map(str::to_string));
            }
        }
        _ => {}
    }
}

/// An argument without the casts to its `const` parameter.
fn without_const(node: &Value) -> &Value {
    let mut node = node;
    while clang::kind(node) == "ImplicitCastExpr"
        && matches!(
            node.get("castKind").and_then(Value::as_str),
            Some("NoOp" | "BitCast")
        )
        && let Some(child) = clang::children(node).first()
    {
        node = child;
    }
    node
}

/// Whether an expression is a pointer to something `const`.
fn points_to_const(node: &Value) -> bool {
    clang::qual_type(node)
        .and_then(|(text, _)| ctype::parse(text))
        .is_some_and(|ty| matches!(ty, CType::Pointer { target, .. } if target.is_const()))
}

/// `./table.h` gives `table.h`; a path outside `src` or a system header
/// gives `None`.
fn project_file(raw: &str, sources: &BTreeMap<String, String>) -> Option<String> {
    if raw.starts_with('/') {
        return None;
    }
    let mut parts: Vec<&str> = Vec::new();
    for part in raw.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            p => parts.push(p),
        }
    }
    let rel = parts.join("/");
    sources.contains_key(&rel).then_some(rel)
}

/// Most project files one module's prompts show besides its own; the rest
/// is left out with a note (issue #37).
const MAX_INCLUDED_FILES: usize = 64;
/// Most bytes of those files together (one source file's cap in
/// `convert`), so the prompt stays bounded (PR #38 review).
const MAX_INCLUDED_BYTES: usize = 1024 * 1024;

/// The project files the module's own files (`calc.c`, `calc.h`) include,
/// directly or through other project headers (`main.c` -> `calc.h` ->
/// `common.h`), in the order first reached and without the module's own
/// files: what its prompts show besides its source. Every resolved
/// `#include "..."` counts, whether or not the frontend makes an item of
/// anything in it: a header of `#define`s and prototypes has none (issue
/// #37). The bool says [`MAX_INCLUDED_FILES`] or [`MAX_INCLUDED_BYTES`]
/// cut the list.
fn project_includes(
    read: &[String],
    module: &str,
    c_files: &[String],
    sources: &BTreeMap<String, String>,
) -> (Vec<String>, bool) {
    let mut queue: Vec<String> = read
        .iter()
        .filter(|f| module_of(f, c_files) == module)
        .cloned()
        .collect();
    let mut found = Vec::new();
    let mut bytes = 0;
    let mut at = 0;
    while at < queue.len() {
        let file = queue[at].clone();
        at += 1;
        for header in quoted_includes(sources.get(&file).map_or("", String::as_str)) {
            let Some(path) = resolve_include(&file, &header, sources) else {
                continue;
            };
            if queue.contains(&path) {
                continue;
            }
            let size = sources.get(&path).map_or(0, String::len);
            if found.len() == MAX_INCLUDED_FILES || bytes + size > MAX_INCLUDED_BYTES {
                return (found, true);
            }
            bytes += size;
            queue.push(path.clone());
            found.push(path);
        }
    }
    (found, false)
}

/// The declarations with their C name, and whether they are typedefs, behind
/// each type item, by module and item.
type TypesByItem<'a> = BTreeMap<(&'a str, &'a str), Vec<(&'a Places, &'a str, bool)>>;

/// Files named in the reason for a type with several definitions.
const MAX_NAMED_FILES: usize = 3;

/// A type C calls `text` that is no item, or one of several: then with the
/// files that define one each, for the reason the model gets.
fn undecided(text: &str, places: &[&Place]) -> Type {
    let mut files: Vec<&str> = places.iter().filter_map(|p| p.defined.as_deref()).collect();
    let more = if files.len() > MAX_NAMED_FILES {
        " 등"
    } else {
        ""
    };
    files.truncate(MAX_NAMED_FILES);
    Type::Other {
        text: if files.is_empty() {
            text.to_string()
        } else {
            let text = format!("{text}(정의가 {}{more}에 따로 있음)", files.join(", "));
            cut(&text, REASON_BYTES)
        },
    }
}

/// The module a file's declarations go to.
pub fn module_of(file: &str, c_files: &[String]) -> String {
    if let Some(stem) = file.strip_suffix(".h") {
        let c = format!("{stem}.c");
        if c_files.contains(&c) {
            return c;
        }
    }
    file.to_string()
}

/// The top-level declarations of the project files, in each unit's order.
/// An enum declared in a struct (`struct token { enum { NUM, OP } kind; }`)
/// is one of the file in C: it comes before the struct.
fn project_decls(units: &[Unit]) -> Vec<Decl<'_>> {
    fn enums_in<'a>(node: &'a Value, file: &str, out: &mut Vec<Decl<'a>>) {
        for child in clang::children(node) {
            match clang::kind(child) {
                "EnumDecl" => out.push(Decl {
                    file: file.to_string(),
                    node: child,
                }),
                "RecordDecl" => enums_in(child, file, out),
                _ => {}
            }
        }
    }
    let mut out = Vec::new();
    for (file, node) in units.iter().flat_map(|unit| unit.decls.iter()) {
        if clang::kind(node) == "RecordDecl" {
            enums_in(node, file, &mut out);
        }
        out.push(Decl {
            file: file.clone(),
            node,
        });
    }
    out
}

/// Whether a typedef names the unnamed enum at `at`: it follows in the same
/// declaration (`typedef enum {...} *list, status;`).
fn has_a_typedef(decls: &[Decl], at: usize) -> bool {
    let id = node_id(decls[at].node);
    decls[at + 1..]
        .iter()
        .take_while(|d| clang::kind(d.node) == "TypedefDecl")
        .any(|d| enum_named_by(d.node) == Some(id.as_str()))
}

/// Builds the program of the units. `sources` holds every `.c` and `.h`
/// file of `src`; `c_files` are the files the units are of.
pub fn program(units: &[Unit], sources: &BTreeMap<String, String>, c_files: &[String]) -> Program {
    let decls = project_decls(units);
    let mut readers: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for unit in units {
        for file in unit.decls.iter().map(|(file, _)| file).chain([&unit.file]) {
            readers.entry(file).or_default().insert(&unit.file);
        }
    }
    let project_functions: BTreeSet<String> = decls
        .iter()
        .filter(|d| {
            let inner = clang::children(d.node);
            clang::kind(d.node) == "FunctionDecl"
                && inner.iter().any(|c| clang::kind(c) == "CompoundStmt")
        })
        .filter_map(|d| clang::name(d.node).map(str::to_string))
        .collect();
    let reached = reached_from_main(&decls, sources);
    let runs_at_exit = decls.iter().any(|d| {
        let own = clang::children(d.node);
        let reached = |name| reached.as_ref().is_none_or(|all| all.contains(name));
        clang::kind(d.node) == "FunctionDecl"
            && (own.iter().any(|c| clang::kind(c) == "DestructorAttr")
                || !project_functions.contains("atexit")
                    && clang::name(d.node).is_some_and(reached)
                    && calls(d.node, "atexit"))
    });
    let mut b = Builder {
        sources,
        c_files,
        module: String::new(),
        readers,
        structs: Places::default(),
        enums: Places::default(),
        typedefs: Places::default(),
        enum_values: BTreeMap::new(),
        enum_types: BTreeMap::new(),
        bit_fields: BTreeMap::new(),
        unnamed_enum_type: "int",
        combined: combined_enums(units),
        changed: changed_globals(units),
        initialized: decls
            .iter()
            .filter(|d| clang::kind(d.node) == "VarDecl" && d.node.get("init").is_some())
            .filter_map(|d| {
                let name = clang::name(d.node)?.to_string();
                Some((module_of(&d.file, c_files), name))
            })
            .collect(),
        tables: BTreeSet::new(),
        table_cells: 0,
        unsupported: Vec::new(),
        uses_qsort: false,
        comparisons: BTreeSet::new(),
        enum_notes: BTreeSet::new(),
        uses_srand: !project_functions.contains("srand")
            && decls.iter().any(|d| calls(d.node, "srand")),
        scanf_no_width: false,
        runs_at_exit,
        reached,
        unreached_calls: BTreeSet::new(),
        library_calls: BTreeSet::new(),
        project_functions,
        indexed: BTreeSet::new(),
        deref_only: BTreeSet::new(),
        null_checked: BTreeSet::new(),
    };
    b.register(&decls);
    b.parameter_uses(&decls);
    let mut items: BTreeMap<String, Vec<Item>> = BTreeMap::new();
    let mut taken: BTreeSet<(String, String)> = BTreeSet::new();
    for file in c_files {
        items.entry(file.clone()).or_default();
    }
    // The unnamed struct a `typedef struct { ... } name;` defines comes
    // just before the typedef.
    let mut pending: Option<&Value> = None;
    // The last unnamed enum: `typedef enum { ... } *list, name;` has
    // another typedef between it and its name.
    let mut unnamed_enum: Option<&Value> = None;
    for (at, decl) in decls.iter().enumerate() {
        let module = module_of(&decl.file, c_files);
        b.module = module.clone();
        let unnamed = clang::name(decl.node).is_none();
        let found = if clang::kind(decl.node) == "EnumDecl" {
            // An unnamed enum is named by its typedef, whose declaration
            // builds it.
            let name = clang::name(decl.node);
            if unnamed && has_a_typedef(&decls, at) {
                Vec::new()
            } else {
                b.enum_items(&decl.file, decl.node, name)
            }
        } else {
            b.items(decl, pending, unnamed_enum)
        };
        for item in found {
            if taken.insert((module.clone(), item.name().to_string())) {
                items.entry(module.clone()).or_default().push(item);
            }
        }
        let unnamed_struct =
            unnamed && clang::kind(decl.node) == "RecordDecl" && record_is_complete(decl.node);
        pending = unnamed_struct.then_some(decl.node);
        if unnamed && clang::kind(decl.node) == "EnumDecl" {
            unnamed_enum = Some(decl.node);
        }
    }
    // Files the program reads: the units and the project headers they
    // include, directly or not.
    let mut read: Vec<String> = c_files.to_vec();
    let mut at = 0;
    while at < read.len() {
        let file = read[at].clone();
        at += 1;
        for header in quoted_includes(sources.get(&file).map_or("", String::as_str)) {
            if let Some(found) = resolve_include(&file, &header, sources)
                && !read.contains(&found)
            {
                read.push(found);
            }
        }
    }
    let mut macros: BTreeMap<String, Vec<Snippet>> = BTreeMap::new();
    for file in &read {
        let text = &sources[file];
        b.scan_includes(file, text);
        let found = defines(text);
        if !found.is_empty() {
            macros
                .entry(module_of(file, c_files))
                .or_default()
                .extend(found);
        }
    }
    let before_main = b.run_by_itself(&decls, "constructor");
    let mut at_exit = b.run_by_itself(&decls, "destructor");
    // "The opposite relationship holds for destructors" (gcc).
    at_exit.reverse();
    let mut modules = Vec::new();
    let exported: BTreeMap<String, Vec<(String, bool)>> = items
        .iter()
        .map(|(file, list)| {
            let names = list
                .iter()
                .filter_map(|item| match item {
                    // A header's static function too: every file that
                    // includes the header calls it.
                    Item::Function(f)
                        if f.exported || f.decorators.iter().any(|d| d == "static") =>
                    {
                        Some((f.name.clone(), false))
                    }
                    Item::Const(c) if c.exported => Some((c.name.clone(), false)),
                    Item::Interface(i) if i.exported => Some((i.name.clone(), true)),
                    Item::Enum(e) if e.exported => Some((e.name.clone(), true)),
                    Item::TypeAlias(t) if t.exported => Some((t.name.clone(), true)),
                    _ => None,
                })
                .collect();
            (file.clone(), names)
        })
        .collect();
    let types = b.types_by_item();
    let mut cut = Vec::new();
    for (file, list) in items {
        let (includes, was_cut) = project_includes(&read, &file, c_files, sources);
        if was_cut {
            cut.push(file.clone());
        }
        let mut imports = Vec::new();
        let mut seen = BTreeSet::new();
        for own in read.iter().filter(|f| module_of(f, c_files) == file) {
            for header in quoted_includes(&sources[own]) {
                let Some(found) = resolve_include(own, &header, sources) else {
                    continue;
                };
                let target = module_of(&found, c_files);
                if target == file || !seen.insert(target.clone()) {
                    continue;
                }
                let names = exported
                    .get(&target)
                    .map(|names| {
                        names
                            .iter()
                            .filter(|(name, type_only)| {
                                !type_only || b.means_item(&types, &file, &target, name)
                            })
                            .map(|(name, type_only)| ImportedName {
                                name: name.clone(),
                                alias: name.clone(),
                                type_only: *type_only,
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                imports.push(Import {
                    from: header,
                    file: exported.contains_key(&target).then_some(target),
                    names,
                });
            }
        }
        modules.push(Module {
            macros: macros.remove(&file).unwrap_or_default(),
            includes,
            file,
            imports,
            items: list,
            statements: Vec::new(),
            main_guard: None,
            file_modes: Vec::new(),
            package: None,
        });
    }
    let entry = modules
        .iter()
        .find(|m| {
            m.items
                .iter()
                .any(|i| matches!(i, Item::Function(f) if f.name == "main"))
        })
        .map(|m| m.file.clone());
    let mut notes = Vec::new();
    if b.uses_qsort {
        notes.push(
            "qsort를 씁니다: glibc의 qsort는 같은 값끼리 원래 순서를 지키고 변환한 정렬(sort_by)도 같습니다. 정렬용 임시 버퍼를 얻지 못할 만큼 메모리가 모자라거나, 비교 함수가 출력하거나 입력을 읽으면 결과가 다를 수 있습니다(docs/convert-c.md)"
                .to_string(),
        );
    }
    let left_out = answers_left_out(&b.comparisons, &decls);
    if !left_out.is_empty() {
        notes.push(format!(
            "qsort에 준 비교 함수가 음수, 0, 양수 가운데 하나를 돌려주지 않습니다({}): glibc의 qsort는 앞의 값을 뒤의 값과 비교한 답이 양수일 때만 뒤의 값을 앞에 둡니다. 이 답을 그대로 Ordering으로 바꾼 sort_by는 정렬하지 않거나 같은 값을 다른 순서로 둘 수 있으니, 변환한 비교를 확인하세요(docs/convert-c.md)",
            crate::text::cut(&left_out.join(", "), REASON_BYTES)
        ));
    }
    if b.scanf_no_width {
        notes.push(
            "scanf 계열의 %s나 %[에 폭이 없습니다: 배열보다 긴 값은 C에서 정의되지 않은 동작이고, 변환한 프로그램은 그때 멈춥니다(docs/convert-c.md)"
                .to_string(),
        );
    }
    if !b.unreached_calls.is_empty() {
        let calls: Vec<String> = b.unreached_calls.into_iter().collect();
        notes.push(format!(
            "main에서 닿지 않는 함수가 런타임으로 흉내 낼 수 없는 함수를 부릅니다({}): 이 때문에 멈추지는 않지만, 모델이 그 함수를 옮기지 못할 수 있습니다(docs/convert-c.md)",
            crate::text::cut(&calls.join(", "), REASON_BYTES)
        ));
    }
    notes.extend(b.enum_notes);
    for file in cut {
        notes.push(format!(
            "{file}: include하는 프로젝트 파일이 {MAX_INCLUDED_FILES}개나 합쳐 {}KiB를 넘어 프롬프트에는 그 앞까지만 넣습니다",
            MAX_INCLUDED_BYTES / 1024
        ));
    }
    Program {
        schema_version: SCHEMA_VERSION,
        lang: "c".into(),
        frontend: String::new(),
        modules,
        unsupported: b.unsupported,
        notes,
        entry,
        regex_helper_calls: Vec::new(),
        system_calls: Vec::new(),
        outside_uses: Vec::new(),
        enum_values: Vec::new(),
        json_reads: Vec::new(),
        library_calls: b.library_calls.into_iter().collect(),
        library_uses: Vec::new(),
        before_main,
        at_exit,
        regex_patterns: Vec::new(),
        float_sums: Vec::new(),
        waits: Vec::new(),
        inputs: Vec::new(),
        copy_changes: Vec::new(),
        prints: Vec::new(),
        python: None,
        main_class: None,
    }
}

impl Builder<'_> {
    /// What every function definition does with its pointer parameters
    /// ([`Builder::indexed`], [`Builder::deref_only`]), over the whole
    /// program, since a call passes the question on to the callee.
    fn parameter_uses(&mut self, decls: &[Decl]) {
        let mut fns = Vec::new();
        for decl in decls {
            if clang::kind(decl.node) != "FunctionDecl" {
                continue;
            }
            let Some(body) = clang::children(decl.node)
                .iter()
                .find(|c| clang::kind(c) == "CompoundStmt")
            else {
                continue;
            };
            self.module = module_of(&decl.file, self.c_files);
            let parms: Vec<&Value> = clang::children(decl.node)
                .iter()
                .filter(|c| clang::kind(c) == "ParmVarDecl")
                .collect();
            let params = parms
                .iter()
                .enumerate()
                .map(|(i, p)| {
                    let id = p
                        .get("id")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    let len_follows = parms.get(i + 1).is_some_and(|n| {
                        let text = clang::qual_type(n).map_or("", |(q, _)| q);
                        matches!(self.ty_text(text), Type::CInt { .. })
                            && clang::name(n).is_some_and(crate::ir::is_length_name)
                    });
                    (id, len_follows)
                })
                .collect();
            let mut facts = BodyFacts::default();
            body_facts(body, Use::Other, &mut facts);
            self.null_checked.extend(facts.null_checked.iter().cloned());
            fns.push(FnParams {
                name: clang::name(decl.node).unwrap_or("").to_string(),
                params,
                facts,
            });
        }
        (self.indexed, self.deref_only) = pointer_params(&fns);
    }

    /// First pass: where every struct, enum and typedef goes, so types can
    /// point at them before their item is built.
    fn register(&mut self, decls: &[Decl]) {
        // Ordinary names per module (functions, variables, typedefs, enum
        // constants): a tag with the same name gets `_struct` / `_enum`
        // (item names must be unique in a module).
        let mut ordinary: BTreeSet<(String, String)> = BTreeSet::new();
        for decl in decls {
            let module = module_of(&decl.file, self.c_files);
            if clang::kind(decl.node) == "EnumDecl" {
                let constants = clang::children(decl.node).iter().filter_map(clang::name);
                ordinary.extend(constants.map(|name| (module.clone(), name.to_string())));
            }
            if matches!(
                clang::kind(decl.node),
                "FunctionDecl" | "VarDecl" | "TypedefDecl"
            ) && let Some(name) = clang::name(decl.node)
                && !names_its_struct(decl.node, name)
            {
                ordinary.insert((module, name.to_string()));
            }
        }
        // The declaration before is a struct without a tag.
        let mut unnamed = false;
        // The id of the last unnamed enum, until a typedef names it.
        let mut unnamed_enum: Option<String> = None;
        for decl in decls {
            let module = module_of(&decl.file, self.c_files);
            let node = decl.node;
            let place = |item: String, kind: Kind, complete: bool| Place {
                module: module.clone(),
                item,
                kind,
                headers: Some(decl.file.clone())
                    .filter(|file| file.ends_with(".h"))
                    .into_iter()
                    .collect(),
                defined: complete.then(|| decl.file.clone()),
                means: clang::qual_type(node)
                    .map(|(written, plain)| plain.unwrap_or(written).to_string())
                    .unwrap_or_default(),
            };
            // A tag that is also an ordinary name of the module.
            let tagged = |tag: &str, suffix: &str| {
                if ordinary.contains(&(module.clone(), tag.to_string())) {
                    format!("{tag}{suffix}")
                } else {
                    tag.to_string()
                }
            };
            let was_unnamed = std::mem::take(&mut unnamed);
            match clang::kind(node) {
                "RecordDecl" if tag_used(node) == "struct" => match clang::name(node) {
                    Some(tag) => {
                        let complete = record_is_complete(node);
                        let place = place(tagged(tag, "_struct"), Kind::Struct, complete);
                        self.structs.add(tag, place);
                    }
                    None => unnamed = true,
                },
                "EnumDecl" => match clang::name(node) {
                    Some(tag) => {
                        let place = place(tagged(tag, "_enum"), Kind::Enum, true);
                        self.enums.add(tag, place);
                    }
                    None => unnamed_enum = Some(node_id(node)),
                },
                "TypedefDecl" => {
                    let Some(name) = clang::name(node) else {
                        continue;
                    };
                    let text = clang::qual_type(node).map(|(q, _)| q).unwrap_or("");
                    let anonymous =
                        text.contains("(unnamed struct") || text.contains("(anonymous struct");
                    let kind = if (anonymous || names_its_struct(node, name)) && was_unnamed {
                        // `typedef struct { ... } point;` (clang may print
                        // its type as `struct point`): the struct just
                        // before is the item, named by the typedef.
                        let place = place(name.to_string(), Kind::Struct, true);
                        self.structs.add(name, place);
                        Kind::Struct
                    } else if names_its_struct(node, name) {
                        // `typedef struct point point;`: the struct alone.
                        Kind::Struct
                    } else if anonymous {
                        // An unnamed struct that is not just before.
                        continue;
                    } else if unnamed_enum.is_some()
                        && unnamed_enum.as_deref() == enum_named_by(node)
                    {
                        // `typedef enum { ... } status;`: the enum is the
                        // item. A second name (`status, state;`) is an
                        // alias of it.
                        unnamed_enum = None;
                        Kind::Enum
                    } else {
                        Kind::Alias
                    };
                    self.typedefs.add(name, place(name.to_string(), kind, true));
                }
                _ => {}
            }
        }
    }

    /// The items of a top-level declaration other than an enum; none for a
    /// prototype, a forward declaration, or a struct named by a typedef.
    /// `pending`: the unnamed struct just before it; `unnamed_enum`: the
    /// last unnamed enum before it.
    fn items(
        &mut self,
        decl: &Decl,
        pending: Option<&Value>,
        unnamed_enum: Option<&Value>,
    ) -> Vec<Item> {
        if clang::kind(decl.node) == "TypedefDecl"
            && let Some(name) = clang::name(decl.node)
            && let Some(place) = self.typedefs.own(name, &self.module)
            && place.kind == Kind::Enum
            && let Some(declared) = unnamed_enum
            && enum_named_by(decl.node) == Some(node_id(declared).as_str())
        {
            return self.enum_items(&decl.file, declared, Some(name));
        }
        self.item(decl, pending).into_iter().collect()
    }

    fn item(&mut self, decl: &Decl, pending: Option<&Value>) -> Option<Item> {
        let node = decl.node;
        let file = decl.file.as_str();
        match clang::kind(node) {
            "RecordDecl" => {
                if !record_is_complete(node) {
                    return None;
                }
                if tag_used(node) == "union" {
                    self.mark(file, node, "union".into());
                    return None;
                }
                // An unnamed struct is named by the typedef that follows,
                // whose declaration builds it (see `TypedefDecl` below).
                let tag = clang::name(node)?.to_string();
                let place = self.structs.own(&tag, &self.module)?;
                let item = place.item.clone();
                Some(self.struct_item(file, node, &item, &tag))
            }
            "TypedefDecl" => {
                let name = clang::name(node)?;
                let place = self.typedefs.own(name, &self.module)?;
                if place.kind == Kind::Struct {
                    // `typedef struct {...} point;`: the struct is the
                    // unnamed record just before (or, for `typedef struct
                    // point point;`, the named one, built on its own).
                    let record = pending.or_else(|| find_record(node))?;
                    let place = self.structs.own(name, &self.module)?;
                    if place.item != name || !record_is_complete(record) {
                        return None;
                    }
                    return Some(self.struct_item(file, record, name, name));
                }
                let text = clang::qual_type(node).map(|(q, _)| q)?;
                let ty = self.ty_text(text);
                Some(Item::TypeAlias(TypeAlias {
                    name: name.to_string(),
                    exported: self.typedefs.is_exported(name, &self.module),
                    type_params: Vec::new(),
                    ty,
                    snippet: self.snippet(file, node),
                    defined: false,
                    methods: Vec::new(),
                    by_effect: false,
                    in_place: false,
                }))
            }
            "FunctionDecl" => {
                let body = clang::children(node)
                    .iter()
                    .find(|c| clang::kind(c) == "CompoundStmt")?;
                let name = clang::name(node)?.to_string();
                if node
                    .get("variadic")
                    .and_then(Value::as_bool)
                    .unwrap_or(false)
                {
                    self.mark(file, node, "variadic function definition".into());
                }
                let fn_type = clang::qual_type(node)
                    .and_then(|(q, _)| ctype::parse(q))
                    .and_then(|t| match t {
                        CType::Function { returns, .. } => Some(*returns),
                        _ => None,
                    });
                let returns = fn_type.map_or(Type::Other { text: "?".into() }, |t| self.ty(&t));
                let params = clang::children(node)
                    .iter()
                    .filter(|c| clang::kind(c) == "ParmVarDecl")
                    .enumerate()
                    .map(|(i, p)| {
                        let text = clang::qual_type(p).map(|(q, _)| q).unwrap_or("");
                        let ty = self.ty_text(text);
                        let mutated = matches!(
                            &ty,
                            Type::CPointer {
                                const_target: false,
                                ..
                            }
                        );
                        let mut param = param(
                            clang::name(p).map_or_else(|| format!("arg{i}"), str::to_string),
                            ty,
                            mutated,
                        );
                        let id = p.get("id").and_then(Value::as_str).unwrap_or("");
                        let pointer = matches!(param.ty, Type::CPointer { .. });
                        param.indexed = pointer && self.indexed.contains(id);
                        param.deref_only =
                            pointer && !param.indexed && self.deref_only.contains(id);
                        param.null_checked = pointer && self.null_checked.contains(id);
                        param
                    })
                    .collect();
                self.scan_body(file, Some(&name), body);
                let is_static = node.get("storageClass").and_then(Value::as_str) == Some("static");
                // A static function in a header is a copy in every file that
                // includes it: one item, visible in the crate (issue #28).
                let copied = is_static && file.ends_with(".h");
                let has = |kind: &str| clang::children(node).iter().any(|c| clang::kind(c) == kind);
                let decorators = [
                    (copied, "static"),
                    // `src/main.rs` calls it (issue #316).
                    (has("ConstructorAttr"), "constructor"),
                    (has("DestructorAttr"), "destructor"),
                ];
                let decorators = decorators.into_iter().filter(|(is, _)| *is);
                let decorators = decorators.map(|(_, name)| name.to_string()).collect();
                Some(Item::Function(Function {
                    name,
                    exported: !is_static,
                    type_params: Vec::new(),
                    params,
                    returns,
                    generator: false,
                    is_async: false,
                    arrow: false,
                    throws: false,
                    snippet: self.snippet(file, node),
                    raises: Vec::new(),
                    throws_because: Vec::new(),
                    observed_returns: Vec::new(),
                    decorators,
                    machine_translation: None,
                    file_modes: Vec::new(),
                    returns_fresh: false,
                    returns_kept: false,
                    may_be_nil: false,
                    reentrant: false,
                    jvm: None,
                }))
            }
            "VarDecl" => {
                // Its children may be a comment or an attribute.
                if node.get("storageClass").and_then(Value::as_str) == Some("extern")
                    && node.get("init").is_none()
                {
                    return None;
                }
                let name = clang::name(node)?.to_string();
                let initial = node.get("init").and_then(|_| clang::children(node).first());
                if let Some(value) = initial {
                    self.scan_body(file, None, value);
                }
                if initial.is_none()
                    && self
                        .initialized
                        .contains(&(self.module.clone(), name.clone()))
                {
                    // `static int n;` before or after `static int n = 3;`.
                    return None;
                }
                let text = clang::qual_type(node).map(|(q, _)| q).unwrap_or("");
                let parsed = ctype::parse(text);
                if let Some(t) = &parsed
                    && is_function_table(t)
                {
                    self.mark(file, node, "function pointer table".into());
                }
                let ty = self.ty_text(text);
                let is_const = parsed.as_ref().is_some_and(CType::is_const);
                // C starts a variable without an initializer at zero.
                let literal = match initial {
                    None => Some(Value::from(0)),
                    Some(value) if has_texts(value, &ty) => self.table(value, &ty, &name),
                    Some(value) => self.initial_value(value),
                };
                // Few variables that never change are declared `const`
                // (`const char *NAMES[]`, `static int width = 80;`): what
                // the program does with them decides (issues #160, #181).
                let mutated = !is_const && (literal.is_none() || self.changed.contains(&name));
                Some(Item::Const(crate::ir::Const {
                    name,
                    exported: node.get("storageClass").and_then(Value::as_str) != Some("static"),
                    ty,
                    literal,
                    mutated,
                    snippet: self.snippet(file, node),
                    file_modes: Vec::new(),
                    variable: false,
                    init_order: None,
                    plain: false,
                    error_text: None,
                    flag_target: false,
                    pattern: Vec::new(),
                    in_order: false,
                }))
            }
            _ => None,
        }
    }

    /// The entries of the string table `name` ([`string_table`]), unless it
    /// is over [`MAX_TABLE`] or takes the tables of the program over
    /// [`MAX_TABLES`]. One a header declares is read in every file that
    /// includes it and counts once.
    fn table(&mut self, node: &Value, ty: &Type, name: &str) -> Option<Value> {
        let cells = table_cells(ty)?;
        let key = (self.module.clone(), name.to_string());
        let counted = self.tables.contains(&key);
        if cells > MAX_TABLE || (!counted && self.table_cells + cells > MAX_TABLES) {
            return None;
        }
        let table = string_table(node, ty)?;
        if !counted {
            self.tables.insert(key);
            self.table_cells += cells;
        }
        Some(table)
    }

    /// The items of an enum. `name`: its tag, or the typedef that names it;
    /// without one it is its constants only.
    ///
    /// A Rust enum holds one of its own values and nothing else, so an enum
    /// whose values the program combines (`READ | WRITE`) or repeats, or
    /// that go past an `i64`, is what it is in C: an integer type and its
    /// constants.
    fn enum_items(&mut self, file: &str, node: &Value, name: Option<&str>) -> Vec<Item> {
        let (members, types) = self.enum_members(node);
        if members.is_empty() {
            return Vec::new();
        }
        if let Some(name) = name {
            let tag = clang::name(node).map(|tag| format!("enum {tag}"));
            self.enum_types.insert(
                tag.unwrap_or_else(|| name.to_string()),
                types.and_then(|types| ctype::builtin_int(types.int)),
            );
        }
        // Without its types the enum is the model's, which the notes say
        // with this text.
        let ty = |name: Option<&str>| match name {
            Some(name) => builtin_type(name),
            None => Type::Other {
                text: "값이나 타입을 확인할 수 없는 enum 상수".into(),
            },
        };
        let small = members.iter().find(|(_, value)| fits_int(*value));
        if let (Some((small, _)), Some(EnumIntTypes { constant, .. })) = (small, types)
            && constant != "int"
            && node.get("fixedUnderlyingType").is_none()
        {
            self.enum_notes.insert(format!(
                "{file}: enum 상수 {}의 타입은 {constant}입니다. 값은 int에 들어가지만 같은 enum에 int를 넘는 값이 있고, 이때 C23과 GCC 13, clang 20부터는 상수가 모두 enum의 타입입니다. 더 옛 컴파일러에서는 int라서, 그것으로 빌드한 원본과는 음수가 나오는 계산과 비교가 다를 수 있습니다(docs/convert-c.md)",
                clang::name(small).unwrap_or("")
            ));
        }
        let mut out = Vec::new();
        if let Some(name) = name {
            let places = match clang::name(node) {
                Some(_) => &self.enums,
                None => &self.typedefs,
            };
            let exported = places.is_exported(name, &self.module);
            let item = places
                .own(name, &self.module)
                .map_or(name, |place| place.item.as_str())
                .to_string();
            let distinct: BTreeSet<i128> = members.iter().map(|(_, value)| *value).collect();
            let combined = self.combined.contains(name)
                || members
                    .iter()
                    .filter_map(|(member, _)| clang::name(member))
                    .any(|constant| self.combined.contains(constant));
            if types.is_some()
                && !combined
                && distinct.len() == members.len()
                && distinct.iter().all(|v| i64::try_from(*v).is_ok())
            {
                let members = members
                    .iter()
                    .map(|(member, value)| EnumMember {
                        name: clang::name(member).unwrap_or("").to_string(),
                        value: int_value(*value),
                        source: self.text_of(file, member),
                    })
                    .collect();
                return vec![Item::Enum(EnumDecl {
                    name: item,
                    exported,
                    base: "int".into(),
                    members,
                    snippet: self.snippet(file, node),
                })];
            }
            out.push(Item::TypeAlias(TypeAlias {
                name: item,
                exported,
                type_params: Vec::new(),
                ty: ty(types.map(|types| types.int)),
                snippet: self.snippet(file, node),
                defined: false,
                methods: Vec::new(),
                by_effect: false,
                in_place: false,
            }));
        }
        for (at, (member, value)) in members.into_iter().enumerate() {
            // The model reads the values off the whole enum. It has it once:
            // in every constant it would grow with their square.
            let source = if types.is_none() && at == 0 {
                node
            } else {
                member
            };
            out.push(Item::Const(crate::ir::Const {
                name: clang::name(member).unwrap_or("").to_string(),
                exported: file.ends_with(".h"),
                ty: ty(types.map(|types| types.constant)),
                literal: types.and_then(|_| int_value(value)),
                mutated: false,
                snippet: self.snippet(file, source),
                file_modes: Vec::new(),
                variable: false,
                init_order: None,
                plain: false,
                error_text: None,
                flag_target: false,
                pattern: Vec::new(),
                in_order: false,
            }));
        }
        out
    }

    /// The constants of an enum with their values, and its types.
    ///
    /// The type of the constants is `int` when every value fits one, else the
    /// enum's type for all of them: the rule of C23, which GCC follows since
    /// 13 and clang since 20, whatever `-std` says. The type clang prints is
    /// not used: before 20 it is `int` for each value that fits, also where
    /// the compiler that builds the original is a newer one. No types when a
    /// value is not certain ([`Builder::enum_value`]), which the type of all
    /// of them depends on, or does not fit 64 bits with the others, where gcc
    /// and clang differ.
    ///
    /// Up to the end of its enum a constant has another type, which counts
    /// where the enum uses it (C23 6.7.3.3, and both compilers before): an
    /// `int` if it fits one, else that of what is written, and without a
    /// value that of the constant before it ([`counted_on`]).
    fn enum_members<'a>(
        &mut self,
        node: &'a Value,
    ) -> (Vec<(&'a Value, i128)>, Option<EnumIntTypes>) {
        // `enum level : unsigned char` (C23): the type of all of it.
        let fixed = node
            .get("fixedUnderlyingType")
            .and_then(|ty| ty.get("desugaredQualType").or_else(|| ty.get("qualType")))
            .and_then(Value::as_str)
            .and_then(ctype::parse)
            .and_then(|ty| match ty {
                CType::Base {
                    name: Base::Builtin(name),
                    ..
                } => ctype::builtin_int(name).map(|_| name),
                _ => None,
            });
        let fixed_type = fixed.and_then(ctype::builtin_int);
        let mut members = Vec::new();
        let mut certain = true;
        let mut next = (0, Some(INT));
        for member in clang::children(node) {
            if clang::kind(member) != "EnumConstantDecl" {
                continue;
            }
            let written = clang::children(member)
                .iter()
                .find_map(|written| self.enum_value(written));
            let (value, ty) = written.unwrap_or(next);
            certain &= ty.is_some();
            let ty = ty.map(|ty| match fixed_type {
                Some(fixed) => fixed,
                None if fits_int(value) => INT,
                None => ty,
            });
            next = match value.checked_add(1) {
                Some(next) => (next, ty.and_then(|ty| counted_on(next, ty))),
                None => (value, None),
            };
            if let Some(name) = clang::name(member) {
                self.enum_values.insert(name.to_string(), (value, ty));
            }
            members.push((member, value));
        }
        let values: Vec<i128> = members.iter().map(|(_, value)| *value).collect();
        let small = fixed.is_none() && values.iter().all(|value| fits_int(*value));
        let types = fixed
            .or_else(|| enum_int(&values))
            .filter(|_| certain)
            .map(|int| EnumIntTypes {
                int,
                constant: if small { "int" } else { int },
            });
        let ty = types.and_then(|types| ctype::builtin_int(types.constant));
        for (member, value) in &members {
            if let Some(name) = clang::name(member) {
                self.enum_values.insert(name.to_string(), (*value, ty));
            }
        }
        if clang::name(node).is_none() {
            // `enum` is no type of the rules.
            self.unnamed_enum_type = types.map_or("enum", |types| types.int);
        }
        (members, types)
    }

    /// The value written for an enum constant, with the type C computes with
    /// it in; without a type the value is not certain. Literals and other
    /// constants give both. Where they do not (`sizeof`, `? :`), clang's own
    /// do, if it has each constant in there with the type C gives it: an
    /// older clang has an `int` for some ([`Builder::enum_members`]).
    fn enum_value(&self, node: &Value) -> Option<(i128, Option<IntType>)> {
        match node.get("value").and_then(Value::as_str) {
            Some(value) => {
                if let Some(Number::Int(value, ty)) = self.number(node) {
                    return Some((value, Some(promoted(ty))));
                }
                let value = match value {
                    // A `_Bool`.
                    "true" => 1,
                    "false" => 0,
                    // Past the largest `__int128`: not known, and not left
                    // out (one more than the constant before).
                    value => match value.parse() {
                        Ok(value) => value,
                        Err(_) => return Some((0, None)),
                    },
                };
                let ty = int_type(node).or_else(|| self.enum_type(node));
                let ty = if fits_int(value) { Some(INT) } else { ty };
                Some((value, ty.filter(|_| self.knows_constants(node))))
            }
            None if clang::kind(node) == "ImplicitCastExpr" => clang::children(node)
                .first()
                .and_then(|written| self.enum_value(written)),
            None => None,
        }
    }

    /// Whether clang has every enum constant of an expression with the type C
    /// gives it. One of a system header has no other.
    fn knows_constants(&self, node: &Value) -> bool {
        let known = match node.get("referencedDecl") {
            Some(constant) if clang::kind(constant) == "EnumConstantDecl" => clang::name(constant)
                .and_then(|name| self.enum_values.get(name))
                .is_none_or(|(_, ty)| ty.is_some() && *ty == int_type(node)),
            _ => true,
        };
        known
            && clang::children(node)
                .iter()
                .all(|child| self.knows_constants(child))
    }

    /// `tag`: the name [`Builder::structs`] has it under.
    fn struct_item(&mut self, file: &str, node: &Value, name: &str, tag: &str) -> Item {
        let mut fields = Vec::new();
        let mut widths = Vec::new();
        for field in clang::children(node) {
            if clang::kind(field) == "EnumDecl" {
                // The type of the field after it (`enum { NUM, OP } kind;`).
                self.enum_members(field);
            }
            if clang::kind(field) != "FieldDecl" {
                continue;
            }
            let is_bit_field = field.get("isBitfield").and_then(Value::as_bool) == Some(true);
            if is_bit_field {
                self.mark(file, field, "bitfield".into());
            }
            let text = clang::qual_type(field).map(|(q, _)| q).unwrap_or("");
            let parsed = ctype::parse(text);
            if let Some(t) = &parsed
                && is_function_table(t)
            {
                self.mark(file, field, "function pointer table".into());
            }
            let Some(field_name) = clang::name(field) else {
                self.mark(file, field, "anonymous struct member".into());
                // A list has a value for a struct or union without a name,
                // none for `int : 4;`.
                if !is_bit_field {
                    widths.push(None);
                }
                continue;
            };
            let ty = self.ty_text(text);
            widths.push(is_bit_field.then(|| {
                BitField {
                    bits: clang::children(field)
                        .iter()
                        .find_map(|width| self.enum_value(width))
                        .and_then(|(bits, ty)| ty.and(u8::try_from(bits).ok())),
                    signed: match ty {
                        Type::Boolean => Some(false),
                        _ => int_type(field).map(|(_, signed)| signed),
                    },
                }
            }));
            fields.push(Field {
                name: field_name.to_string(),
                ty,
                optional: false,
                readonly: parsed.as_ref().is_some_and(CType::is_const),
            });
        }
        if widths.iter().any(Option::is_some) {
            self.bit_fields
                .insert((self.module.clone(), name.to_string()), widths);
        }
        Item::Interface(Interface {
            name: name.to_string(),
            exported: self.structs.is_exported(tag, &self.module),
            type_params: Vec::new(),
            fields,
            snippet: self.snippet(file, node),
            methods: Vec::new(),
            objects: None,
            shared: false,
            jvm: None,
        })
    }

    fn ty_text(&self, text: &str) -> Type {
        match ctype::parse(text) {
            Some(t) => self.ty(&t),
            None => Type::Other { text: text.into() },
        }
    }

    /// The IR type of a C type (decision 3: x86_64 Linux widths).
    fn ty(&self, t: &CType) -> Type {
        match t {
            CType::Base { name, .. } => match name {
                Base::Builtin(b) => builtin_type(b),
                Base::Struct(tag) => match self.seen_from(&self.structs, tag, &self.module)[..] {
                    [place] => named(place),
                    ref places => undecided(&format!("struct {tag}"), places),
                },
                Base::Union(tag) => Type::Other {
                    text: format!("union {tag}"),
                },
                // clang calls an unnamed enum by its typedef (`enum
                // status`) where another typedef names it again.
                Base::Enum(tag) => {
                    let mut places = self.seen_from(&self.enums, tag, &self.module);
                    if places.is_empty() {
                        places = self.seen_from(&self.typedefs, tag, &self.module);
                        places.retain(|p| p.kind == Kind::Enum);
                    }
                    match places[..] {
                        [place] => named(place),
                        ref places => undecided(&format!("enum {tag}"), places),
                    }
                }
                Base::Typedef(n) => self.typedef_type(n),
                // The enum of the same declaration.
                Base::Unnamed(text) if text.contains("unnamed enum") => {
                    builtin_type(self.unnamed_enum_type)
                }
                Base::Unnamed(text) => Type::Other { text: text.clone() },
            },
            CType::Pointer { target, .. } => Type::CPointer {
                target: Box::new(self.ty(target)),
                const_target: target.is_const(),
            },
            CType::Array { element, len } => Type::CArray {
                element: Box::new(self.ty(element)),
                len: *len,
            },
            CType::Function { variadic: true, .. } => Type::Other {
                text: "variadic function".into(),
            },
            CType::Function {
                returns, params, ..
            } => Type::Function {
                params: params
                    .iter()
                    .enumerate()
                    .map(|(i, p)| param(format!("arg{i}"), self.ty(p), false))
                    .collect(),
                returns: Box::new(self.ty(returns)),
                throws: false,
            },
        }
    }

    /// Whether `bool` is a type of the program in the files of the module
    /// being read (`typedef int bool;`): not C's own, nor another name for
    /// it (`typedef _Bool bool;`).
    fn has_own_bool(&self) -> bool {
        let read = self.read_with(&self.typedefs, "bool", &self.module);
        read.iter()
            .any(|p| p.kind != Kind::Alias || !matches!(p.means.as_str(), "_Bool" | "bool"))
    }

    fn typedef_type(&self, name: &str) -> Type {
        if let Some((bits, signed)) = ctype::standard_int(name) {
            return Type::CInt {
                bits,
                signed,
                name: name.into(),
            };
        }
        if name == "FILE" {
            return Type::Runtime {
                name: "FILE".into(),
                args: Vec::new(),
            };
        }
        if name == "bool" && !self.has_own_bool() {
            return Type::Boolean;
        }
        // Two headers may name one type twice (`typedef struct node node;`):
        // where a file reads both, C has them the same. A header read next
        // to each may find another type in each.
        let typedefs = self.seen_from(&self.typedefs, name, &self.module);
        let Some((place, others)) = typedefs.split_first() else {
            return Type::Other { text: name.into() };
        };
        let same = |p: &&Place| match p.kind {
            Kind::Struct => place.kind == Kind::Struct,
            Kind::Alias => place.kind == Kind::Alias && p.means == place.means,
            // Each names an enum of its own.
            Kind::Enum => false,
        };
        if !others.iter().all(same) {
            return undecided(name, &typedefs);
        }
        if place.kind != Kind::Struct {
            return named(place);
        }
        // A typedef of a struct is the struct, wherever it is defined.
        match self.seen_from(&self.structs, name, &self.module)[..] {
            [] => named(place),
            [tag] => named(tag),
            ref places => undecided(name, places),
        }
    }

    /// The definitions of `name` in `module` itself, else in the files read
    /// together with it (a header's).
    fn read_with<'p>(&self, places: &'p Places, name: &str, module: &str) -> Vec<&'p Place> {
        if let Some(own) = places.own(name, module) {
            return vec![own];
        }
        let nobody = BTreeSet::new();
        let own = self.readers.get(module).unwrap_or(&nobody);
        self.defined_near(places, name, &[own])
    }

    /// The definitions of `name` in files read together with one of `these`.
    fn defined_near<'p>(
        &self,
        places: &'p Places,
        name: &str,
        these: &[&BTreeSet<&str>],
    ) -> Vec<&'p Place> {
        let together = |p: &&Place| {
            let theirs = p.defined.as_deref().and_then(|file| self.readers.get(file));
            theirs.is_some_and(|theirs| these.iter().any(|t| !t.is_disjoint(theirs)))
        };
        let places = places.0.get(name).into_iter().flatten();
        places.filter(together).collect()
    }

    /// What `name` is in the files of `module`: its own definition, else
    /// the one it reads (a header's), else the one of a file that reads the
    /// same header, which only names the type (`struct node;`), else any of
    /// the program. More than one when two files have such a definition each.
    fn seen_from<'p>(&self, places: &'p Places, name: &str, module: &str) -> Vec<&'p Place> {
        let read = self.read_with(places, name, module);
        if !read.is_empty() {
            return read;
        }
        let Some(declared) = places.0.get(name) else {
            return Vec::new();
        };
        let nobody = BTreeSet::new();
        let own = self.readers.get(module).unwrap_or(&nobody);
        // `list.c` and `main.c` read `list.h`; `tree.c`, with a type of that
        // name to itself, does not.
        let headers = declared.iter().flat_map(|p| &p.headers);
        let shared: Vec<&BTreeSet<&str>> = headers
            .filter_map(|header| self.readers.get(header.as_str()))
            .filter(|readers| !readers.is_disjoint(own))
            .collect();
        let named = self.defined_near(places, name, &shared);
        if !named.is_empty() {
            return named;
        }
        let defined: Vec<&Place> = declared.iter().filter(|p| p.defined.is_some()).collect();
        if !defined.is_empty() {
            defined
        } else {
            declared.iter().take(1).collect()
        }
    }

    /// The C names behind each type item, by module and item. A typedef of
    /// a struct goes by the struct.
    fn types_by_item(&self) -> TypesByItem<'_> {
        let mut out = TypesByItem::new();
        for (places, typedefs) in [
            (&self.structs, false),
            (&self.enums, false),
            (&self.typedefs, true),
        ] {
            for (name, declared) in &places.0 {
                for p in declared {
                    if !(typedefs && p.kind == Kind::Struct) {
                        let key = (p.module.as_str(), p.item.as_str());
                        out.entry(key).or_default().push((places, name, typedefs));
                    }
                }
            }
        }
        out
    }

    /// Whether the type item `name` of the module `target` is what the
    /// files of `module` mean by its C name. They may have a type of their
    /// own under it, or read it from a third file, and two of a name cannot
    /// be imported.
    fn means_item(&self, types: &TypesByItem, module: &str, target: &str, name: &str) -> bool {
        let behind = types.get(&(target, name)).into_iter().flatten();
        behind.into_iter().all(|(places, c_name, typedefs)| {
            let seen = self.seen_from(places, c_name, module);
            (*typedefs || seen.len() == 1) && seen.first().is_some_and(|p| p.module == target)
        })
    }

    /// The functions with the attribute `attribute` (`constructor`,
    /// `destructor`), which C runs without a call, the lowest priority first
    /// (issue #316). One that `src/main.rs` cannot call as C does is marked
    /// instead.
    ///
    /// Only the priority gives an order: gcc keeps the order of a file at
    /// `-O0` alone (`-fno-toplevel-reorder`), LLVM leaves that of equal
    /// priorities open (`llvm.global_ctors`), and between files it is the
    /// linker's.
    fn run_by_itself(&mut self, decls: &[Decl], attribute: &str) -> Vec<FunctionName> {
        let kind = match attribute {
            "constructor" => "ConstructorAttr",
            _ => "DestructorAttr",
        };
        let mut found: Vec<(u16, &Decl, &str)> = Vec::new();
        let mut why: Vec<(&Decl, &str, String)> = Vec::new();
        for decl in decls {
            let Some(name) = clang::name(decl.node) else {
                continue;
            };
            let inner = clang::children(decl.node);
            let has = |kind: &str| inner.iter().any(|c| clang::kind(c) == kind);
            let attributes = inner.iter().filter(|c| clang::kind(c) == kind);
            // A prototype alone runs nothing.
            let defined = has("CompoundStmt") || has("AliasAttr") || has("IFuncAttr");
            if clang::kind(decl.node) != "FunctionDecl"
                || attributes.clone().count() == 0
                || !defined
            {
                continue;
            }
            let text = self.sources.get(&decl.file).map_or("", String::as_str);
            let priorities: BTreeSet<Option<u16>> = attributes
                .flat_map(|a| {
                    let texts = attribute_texts(a, attribute, text, self.sources);
                    let none = texts.is_empty().then_some(None);
                    texts.into_iter().map(priority).chain(none)
                })
                .collect();
            let returns = clang::qual_type(decl.node).and_then(|(q, _)| ctype::parse(q));
            let returns = match returns {
                Some(CType::Function { returns, .. }) => self.ty(&returns),
                _ => Type::Other { text: "?".into() },
            };
            let plain = matches!(
                returns,
                Type::Void | Type::CInt { .. } | Type::CFloat { .. } | Type::Boolean
            );
            let readers = self
                .readers
                .get(decl.file.as_str())
                .map_or(1, BTreeSet::len);
            let problem = if !has("CompoundStmt") {
                Some("another name of a function".to_string())
            } else if name == "main" {
                Some("main runs twice".to_string())
            } else if has("ParmVarDecl") {
                Some("it takes arguments".to_string())
            } else if !plain {
                Some("it returns something other than a number".to_string())
            } else if readers > 1 {
                Some(format!(
                    "it runs once for each of the {readers} files that include it"
                ))
            } else {
                None
            };
            match (problem, priorities.first(), priorities.len()) {
                (Some(problem), ..) => why.push((decl, name, problem)),
                (None, Some(Some(priority)), 1) => found.push((*priority, decl, name)),
                _ => why.push((
                    decl,
                    name,
                    "a priority that is not one plain number".to_string(),
                )),
            }
        }
        found.sort_by_key(|(priority, ..)| *priority);
        let mut alone = Vec::new();
        for same in found.chunk_by(|a, b| a.0 == b.0) {
            let names: Vec<&str> = same.iter().map(|(.., name)| *name).collect();
            match same {
                [(_, decl, name)] => alone.push(FunctionName {
                    file: module_of(&decl.file, self.c_files),
                    name: name.to_string(),
                }),
                _ => why.extend(same.iter().map(|(_, decl, name)| {
                    let order = format!("C leaves the order of {} open", names.join(", "));
                    (*decl, *name, order)
                })),
            }
        }
        for (decl, name, why) in why {
            let construct = format!("{RUN_BY_ITSELF_OUTSIDE_V1} ({attribute} {name}: {why})");
            self.mark(&decl.file, decl.node, construct);
        }
        alone
    }

    /// Marks a use of the library function `name` that the runtime cannot
    /// imitate: a call, or its name handed on (`set = signal`). `function` is
    /// the one whose body has it, `None` for a global variable's first value.
    fn stop_at(&mut self, file: &str, function: Option<&str>, node: &Value, name: &str) {
        if self.project_functions.contains(name) {
            return;
        }
        let process = PROCESS_OUTSIDE_V1.contains(&name);
        let seed = self.uses_srand && SEED_SOURCES.contains(&name);
        let ends = self.runs_at_exit && ENDS_WITHOUT_ATEXIT.contains(&name);
        if !process && !seed && !ends && !STD_OUTSIDE_V1.contains(&name) {
            return;
        }
        let shown = if process {
            name.trim_start_matches('_')
        } else {
            name
        };
        if (process || ends)
            && let (Some(function), Some(reached)) = (function, &self.reached)
            && !reached.contains(function)
        {
            self.unreached_calls.insert(format!("{function}: {shown}"));
            return;
        }
        let why = if ends {
            ", which skips atexit functions and destructors"
        } else {
            ""
        };
        let construct = format!("{STD_FUNCTION_OUTSIDE_V1} ({shown}{why})");
        self.mark(file, node, construct);
    }

    /// What a function body (or a global variable's first value, `function`
    /// is then `None`) uses that v1 does not convert, and the facts the
    /// notes need (`qsort`). `function` is the one the body is of.
    fn scan_body(&mut self, file: &str, function: Option<&str>, node: &Value) {
        match clang::kind(node) {
            "GCCAsmStmt" | "MSAsmStmt" => self.mark(file, node, "inline assembly".into()),
            "DeclRefExpr" => {
                if let Some(name) = callee_name(node) {
                    self.stop_at(file, function, node, name);
                }
            }
            "CleanupAttr" => {
                let text = self.sources.get(file).map_or("", String::as_str);
                for name in cleanup_names(node, text, self.sources) {
                    self.stop_at(file, function, node, name);
                }
            }
            "VarDecl" => {
                for name in called_in_a_size(node) {
                    self.stop_at(file, function, node, name);
                }
            }
            "CallExpr" => {
                let inner = clang::children(node);
                if let Some(callee) = inner.first().and_then(callee_name) {
                    let library = !self.project_functions.contains(callee);
                    if library
                        && RUNTIME_C_ON_USE
                            .iter()
                            .any(|(_, functions)| functions.contains(&callee))
                    {
                        self.library_calls.insert(callee.to_string());
                    }
                    match callee {
                        "remove" | "rename" | "tmpfile" | "tmpnam" | "freopen" => self.mark(
                            file,
                            node,
                            format!("{FILE_OPERATION_OUTSIDE_V1} ({callee})"),
                        ),
                        "fopen" => match inner.get(2).and_then(string_literal) {
                            Some(mode) => {
                                let mode = String::from_utf8_lossy(&mode).into_owned();
                                if !matches!(mode.as_str(), "r" | "rb" | "w" | "wb" | "a" | "ab") {
                                    self.mark(
                                        file,
                                        node,
                                        format!("{FILE_OPERATION_OUTSIDE_V1} (fopen mode {mode})"),
                                    );
                                }
                            }
                            None => self.mark(
                                file,
                                node,
                                format!(
                                    "{FILE_OPERATION_OUTSIDE_V1} (fopen with a mode that is not a literal)"
                                ),
                            ),
                        },
                        "qsort" => {
                            self.uses_qsort = true;
                            if library && let Some(name) = inner.get(4).and_then(function_given) {
                                let given = (file.to_string(), name.to_string());
                                self.comparisons.insert(given);
                            }
                        }
                        "scanf" | "fscanf" | "sscanf" if library => {
                            let at = if callee == "scanf" { 1 } else { 2 };
                            let format = inner.get(at).and_then(string_literal);
                            let why = match format.as_deref().map(scanf_format) {
                                Some(Ok(no_width)) => {
                                    self.scanf_no_width |= no_width;
                                    None
                                }
                                Some(Err(conversion)) => Some(conversion),
                                None => Some("a format that is not a literal".to_string()),
                            };
                            if let Some(why) = why {
                                self.mark(
                                    file,
                                    node,
                                    format!("{STD_FUNCTION_OUTSIDE_V1} ({callee} with {why})"),
                                );
                            }
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
        for child in clang::children(node) {
            self.scan_body(file, function, child);
        }
    }

    /// `#include <...>` lines of a file outside the C standard library or
    /// outside v1.
    fn scan_includes(&mut self, file: &str, text: &str) {
        for (i, line) in text.lines().enumerate() {
            let Some(name) = include_target(line, '<', '>') else {
                continue;
            };
            let construct =
                if let Some((_, why)) = HEADERS_OUTSIDE_V1.iter().find(|(h, _)| *h == name) {
                    why.to_string()
                } else if !STANDARD_HEADERS.contains(&name.as_str()) {
                    format!("header outside the C standard library (<{name}>)")
                } else {
                    continue;
                };
            self.push_unsupported(file, i as u32 + 1, 1, construct, line);
        }
    }

    fn mark(&mut self, file: &str, node: &Value, construct: String) {
        let offset = node_offset(node).unwrap_or(0);
        let text = self.sources.get(file).map_or("", String::as_str);
        let (line, column) = line_col(text, offset);
        let excerpt = text
            .lines()
            .nth(line as usize - 1)
            .unwrap_or("")
            .to_string();
        self.push_unsupported(file, line, column, construct, &excerpt);
    }

    fn push_unsupported(
        &mut self,
        file: &str,
        line: u32,
        column: u32,
        construct: String,
        excerpt: &str,
    ) {
        let entry = Unsupported {
            file: file.to_string(),
            line,
            column,
            construct: cut(&construct, REASON_BYTES),
            excerpt: excerpt.trim().chars().take(EXCERPT_CHARS).collect(),
        };
        if !self.unsupported.contains(&entry) {
            self.unsupported.push(entry);
        }
    }

    /// The source text of a declaration and where it is.
    fn snippet(&self, file: &str, node: &Value) -> Snippet {
        let text = self.sources.get(file).map_or("", String::as_str);
        let (start, end) = clang::byte_range(node).unwrap_or((0, 0));
        let (start, end) = (start.min(text.len()), end.min(text.len()));
        let source = text.get(start..end).unwrap_or("").to_string();
        let (line, column) = line_col(text, start as u64);
        let (end_line, _) = line_col(text, end as u64);
        Snippet {
            span: Span {
                line,
                column,
                end_line,
            },
            source,
            file: None,
        }
    }

    fn text_of(&self, file: &str, node: &Value) -> String {
        self.snippet(file, node).source
    }
}

fn param(name: String, ty: Type, mutated: bool) -> Param {
    Param {
        name,
        ty,
        optional: false,
        rest: false,
        default: None,
        pattern: None,
        mutated,
        kept: false,
        observed: Vec::new(),
        keywords: false,
        indexed: false,
        deref_only: false,
        null_checked: false,
        owned: false,
    }
}

fn named(place: &Place) -> Type {
    Type::Named {
        name: place.item.clone(),
        file: place.module.clone(),
        args: Vec::new(),
    }
}

fn builtin_type(name: &str) -> Type {
    if let Some((bits, signed)) = ctype::builtin_int(name) {
        return Type::CInt {
            bits,
            signed,
            name: name.into(),
        };
    }
    match name {
        "float" => Type::CFloat { bits: 32 },
        "double" => Type::CFloat { bits: 64 },
        "void" => Type::Void,
        "_Bool" => Type::Boolean,
        other => Type::Other { text: other.into() },
    }
}

/// A typedef whose type is the struct of the same name (`typedef struct
/// point point;`): one item, the struct.
fn names_its_struct(node: &Value, name: &str) -> bool {
    clang::kind(node) == "TypedefDecl"
        && clang::qual_type(node)
            .and_then(|(q, _)| ctype::parse(q))
            .is_some_and(
                |t| matches!(t, CType::Base { name: Base::Struct(tag), .. } if tag == name),
            )
}

fn tag_used(node: &Value) -> &str {
    node.get("tagUsed").and_then(Value::as_str).unwrap_or("")
}

fn node_id(node: &Value) -> String {
    node.get("id")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string()
}

fn record_is_complete(node: &Value) -> bool {
    node.get("completeDefinition")
        .and_then(Value::as_bool)
        .unwrap_or(false)
}

/// The record declaration inside a typedef's type (`ElaboratedType` /
/// `RecordType` with `ownedTagDecl` or `decl`): clang 18 puts the
/// definition of `typedef struct {...} t;` there.
fn find_record(node: &Value) -> Option<&Value> {
    if clang::kind(node) == "RecordDecl" && record_is_complete(node) {
        return Some(node);
    }
    for key in ["ownedTagDecl", "decl"] {
        if let Some(found) = node.get(key).and_then(find_record) {
            return Some(found);
        }
    }
    clang::children(node).iter().find_map(find_record)
}

/// The id of the unnamed enum a typedef names directly (`typedef enum
/// {...} status;`, also `const`), not through a pointer or an array.
fn enum_named_by(typedef: &Value) -> Option<&str> {
    let mut ty = clang::children(typedef).first()?;
    while matches!(clang::kind(ty), "QualType" | "ElaboratedType") {
        ty = clang::children(ty).first()?;
    }
    if clang::kind(ty) != "EnumType" {
        return None;
    }
    let declared = ty.get("decl")?;
    if clang::name(declared).is_some_and(|name| !name.is_empty()) {
        return None;
    }
    declared.get("id")?.as_str()
}

/// An array of function pointers (`int (*ops[])(int)`): dynamic dispatch
/// through a table, outside v1 (decision 5).
fn is_function_table(t: &CType) -> bool {
    match t {
        CType::Array { element, .. } => match element.as_ref() {
            CType::Pointer { target, .. } => matches!(target.as_ref(), CType::Function { .. }),
            other => is_function_table(other),
        },
        _ => false,
    }
}

/// The function a call calls by name (`f(x)`, not through a pointer).
fn callee_name(node: &Value) -> Option<&str> {
    match clang::kind(node) {
        "ImplicitCastExpr" | "ParenExpr" => clang::children(node).first().and_then(callee_name),
        "DeclRefExpr" => {
            let decl = node.get("referencedDecl")?;
            (clang::kind(decl) == "FunctionDecl")
                .then(|| clang::name(decl))
                .flatten()
        }
        _ => None,
    }
}

/// The function an argument hands on: `f`, `&f`, also with a cast.
fn function_given(node: &Value) -> Option<&str> {
    match clang::kind(node) {
        "ImplicitCastExpr" | "ParenExpr" | "CStyleCastExpr" | "UnaryOperator" => {
            clang::children(node).first().and_then(function_given)
        }
        _ => callee_name(node),
    }
}

/// The comparison functions of [`Builder::comparisons`] that never give a
/// negative number, 0 or a positive one, each with what it leaves out
/// (`by_key: 음수`). One that says nothing but 0 leaves the array alone in
/// C and in Rust.
fn answers_left_out(given: &BTreeSet<(String, String)>, decls: &[Decl]) -> Vec<String> {
    let mut found = BTreeSet::new();
    for (file, name) in given {
        let named = || {
            decls.iter().filter(|d| {
                let inner = clang::children(d.node);
                clang::kind(d.node) == "FunctionDecl"
                    && clang::name(d.node) == Some(name)
                    && inner.iter().any(|c| clang::kind(c) == "CompoundStmt")
            })
        };
        // A static function of the name in another file is not the one given.
        let own = named().find(|d| d.file == *file);
        let answers = own.or_else(|| named().next()).map(|d| answers(d.node));
        let left_out = match answers.flatten() {
            Some([false, _, true]) => "음수",
            Some([true, false, true]) => "0",
            Some([true, _, false]) => "양수",
            _ => continue,
        };
        found.insert(format!("{name}: {left_out}"));
    }
    found.into_iter().collect()
}

/// Whether a function may return a negative number, 0 and a positive one, by
/// its `return`s. `None` when one of them does not show it (a call, a
/// subtraction, a variable).
fn answers(function: &Value) -> Option<[bool; 3]> {
    let mut found = [false; 3];
    let mut stack = vec![function];
    while let Some(node) = stack.pop() {
        let inner = clang::children(node);
        if clang::kind(node) == "ReturnStmt" {
            let signs = signs(inner.first()?)?;
            found = std::array::from_fn(|i| found[i] || signs[i]);
        } else {
            stack.extend(inner);
        }
    }
    Some(found)
}

/// [`answers`] of one returned value.
fn signs(node: &Value) -> Option<[bool; 3]> {
    const TRUTH: [bool; 3] = [false, true, true];
    let inner = clang::children(node);
    let of = |at: usize| inner.get(at).and_then(signs);
    let operator = node.get("opcode").and_then(Value::as_str);
    match (clang::kind(node), operator) {
        ("ImplicitCastExpr" | "ParenExpr" | "CStyleCastExpr", _) => of(0),
        ("IntegerLiteral", _) => {
            let value: i32 = node.get("value")?.as_str()?.parse().ok()?;
            Some([false, value == 0, value > 0])
        }
        ("UnaryOperator", Some("!")) => Some(TRUTH),
        ("UnaryOperator", Some("-")) => of(0).map(|[less, same, more]| [more, same, less]),
        ("BinaryOperator", Some("<" | ">" | "<=" | ">=" | "==" | "!=" | "&&" | "||")) => {
            Some(TRUTH)
        }
        ("ConditionalOperator", _) => {
            let (yes, no) = (of(1)?, of(2)?);
            Some(std::array::from_fn(|i| yes[i] || no[i]))
        }
        _ => None,
    }
}

/// The bytes of a string literal argument (through casts).
fn string_literal(node: &Value) -> Option<Vec<u8>> {
    match clang::kind(node) {
        "ImplicitCastExpr" | "ParenExpr" => clang::children(node).first().and_then(string_literal),
        "StringLiteral" => c_string(node.get("value")?.as_str()?),
        _ => None,
    }
}

/// Most entries of a table of `char *`, or bytes of a `char` table, the
/// rules write out: `const char *T[1000000] = {"a"}` is one line of C.
const MAX_TABLE: u64 = 16 * 1024;

/// The same for all string tables of a program: a table is one line of C
/// each, and rustport holds what the rules write in its own memory
/// (PR #174 review).
const MAX_TABLES: u64 = 4 * MAX_TABLE;

/// Whether a type is C's `char` or as wide.
fn is_char(ty: &Type) -> bool {
    matches!(ty, Type::CInt { bits: 8, .. })
}

/// The entries of an array of texts (`char *T[n]`), or the bytes of its
/// rows (`char T[n][m]`), a row without any as one: it is written out too.
/// `None` for any other type.
fn table_cells(ty: &Type) -> Option<u64> {
    let Type::CArray {
        element,
        len: Some(len),
    } = ty
    else {
        return None;
    };
    match element.as_ref() {
        Type::CPointer { target, .. } if is_char(target) => Some(*len),
        Type::CArray {
            element,
            len: Some(width),
        } if is_char(element) => len.checked_mul((*width).max(1)),
        _ => None,
    }
}

/// The elements of an initializer list up to the last one given, in the
/// array's or the struct's order. With elements left out clang gives the
/// value of the rest first ([`clang::children`]), which must be zero.
fn list_elements(node: &Value) -> Option<&[Value]> {
    let children = clang::children(node);
    if node.get("array_filler").is_none() {
        return Some(children);
    }
    let (rest, given) = children.split_first()?;
    (clang::kind(rest) == "ImplicitValueInitExpr").then_some(given)
}

/// Whether an initializer is the texts of an array of them (`char *T[]`,
/// `char T[n][m]`), which [`string_table`] reads. `{{'x', 'o'}}` is numbers.
fn has_texts(node: &Value, ty: &Type) -> bool {
    let texts = matches!(ty, Type::CArray { element, .. } if match element.as_ref() {
        Type::CPointer { target, .. } => is_char(target),
        Type::CArray { element, .. } => is_char(element),
        _ => false,
    });
    let entries = clang::children(node);
    texts && entries.iter().any(|entry| string_literal(entry).is_some())
}

/// The entries of a table of string literals, one for each element of the
/// array: for `char *T[]` its texts, `null` for `NULL` or an entry left
/// out; for `char T[n][m]` the text of each row, `""` for a row left out.
/// `None` for any other initializer (also one with no text in it, `{0}`),
/// a text with a NUL inside a `char *` table (C code reads up to it), one
/// longer than its row, and one that is no UTF-8 (JSON has no other text).
/// The sizes are [`Builder::table`]'s to check.
fn string_table(node: &Value, ty: &Type) -> Option<Value> {
    let Type::CArray {
        element,
        len: Some(len),
    } = ty
    else {
        return None;
    };
    let row = match element.as_ref() {
        Type::CPointer { target, .. } if is_char(target) => None,
        Type::CArray {
            element,
            len: Some(width),
        } if is_char(element) => Some(*width),
        _ => return None,
    };
    if clang::kind(node) != "InitListExpr" {
        return None;
    }
    let left_out = |n: &Value| clang::kind(n) == "ImplicitValueInitExpr";
    let given = list_elements(node)?;
    let absent = || row.map_or(Value::Null, |_| Value::from(""));
    let mut has_text = false;
    let mut entries = Vec::new();
    for entry in given {
        if left_out(entry) || (row.is_none() && is_null_constant(entry)) {
            entries.push(absent());
            continue;
        }
        let text = string_literal(entry)?;
        let fits = match row {
            Some(width) => text.len() as u64 <= width,
            None => !text.contains(&0),
        };
        if !fits {
            return None;
        }
        has_text = true;
        entries.push(Value::String(String::from_utf8(text).ok()?));
    }
    entries.resize_with(usize::try_from(*len).ok()?, absent);
    has_text.then_some(Value::Array(entries))
}

/// Whether a value fits a C `int`.
fn fits_int(value: i128) -> bool {
    i32::try_from(value).is_ok()
}

/// The type of an enum constant without a value of its own after one of type
/// `ty`: the same, or the 64-bit one of its sign where `value`, one more than
/// the one before, does not fit. `None` past that.
fn counted_on(value: i128, ty: IntType) -> Option<IntType> {
    [ty, (64, ty.1)]
        .into_iter()
        .find(|ty| wrapped(value, *ty) == value)
}

/// The integer type clang and gcc keep an enum of these values in; `None`
/// when no 64-bit one holds them all (a negative one and one past `long`).
fn enum_int(values: &[i128]) -> Option<&'static str> {
    let negative = values.iter().any(|value| *value < 0);
    let fits = |fit: fn(i128) -> bool| values.iter().all(|value| fit(*value));
    match negative {
        true if fits(fits_int) => Some("int"),
        true if fits(|value| i64::try_from(value).is_ok()) => Some("long"),
        false if fits(|value| u32::try_from(value).is_ok()) => Some("unsigned int"),
        false if fits(|value| u64::try_from(value).is_ok()) => Some("unsigned long"),
        _ => None,
    }
}

/// A whole number of C as JSON; `None` past 64 bits.
fn int_value(value: i128) -> Option<Value> {
    i64::try_from(value)
        .map(Value::from)
        .or_else(|_| u64::try_from(value).map(Value::from))
        .ok()
}

/// The types of an enum, by their C names.
#[derive(Debug, Clone, Copy)]
struct EnumIntTypes {
    /// The integer type C keeps the enum in, which is clang's and gcc's
    /// choice.
    int: &'static str,
    /// The type of its constants.
    constant: &'static str,
}

/// The bits and sign of an integer type.
type IntType = (u8, bool);

/// `int`.
const INT: IntType = (32, true);

/// `_Bool`, which C computes with as an `int`.
const BOOL: IntType = (8, false);

/// A bit field (`unsigned mode : 3;`).
#[derive(Debug, Clone, Copy)]
struct BitField {
    bits: Option<u8>,
    /// Of its integer type; `None` for an enum's.
    signed: Option<bool>,
}

impl BitField {
    /// `value` as the field keeps it: its low bits (`9` in three bits is 1,
    /// `1` in a signed one is -1). `None` when that is not known.
    fn kept(self, value: Value) -> Option<Value> {
        let Some(number) = value
            .as_i64()
            .map(i128::from)
            .or(value.as_u64().map(i128::from))
        else {
            // Left out: zero.
            return value.is_null().then_some(value);
        };
        let bits = self.bits.filter(|bits| (1..=64).contains(bits))?;
        match self.signed {
            Some(signed) => int_value(wrapped(number, (bits, signed))),
            // An enum's sign is the compiler's choice: a value that is the
            // same with both.
            None => (0..1 << (bits - 1)).contains(&number).then_some(value),
        }
    }
}

/// A number the program's own literals give.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Number {
    /// With its C type.
    Int(i128, IntType),
    Float(f64),
}

/// The type C computes in for an operand: at least an `int`.
fn promoted(ty: IntType) -> IntType {
    if ty.0 < INT.0 { INT } else { ty }
}

/// The type C computes in for two promoted operands: the wider one, the
/// unsigned one of the same width.
fn common(a: IntType, b: IntType) -> IntType {
    match a.0.cmp(&b.0) {
        Ordering::Less => b,
        Ordering::Equal => (a.0, a.1 && b.1),
        Ordering::Greater => a,
    }
}

/// The result of arithmetic in `ty`: unsigned arithmetic wraps, signed
/// overflow has no value.
fn computed(value: i128, ty: IntType) -> Option<Number> {
    let low = wrapped(value, ty);
    (!ty.1 || low == value).then_some(Number::Int(low, ty))
}

/// The bits and sign of an expression's integer type; `char` is signed on
/// x86_64. `None` for any other type, an enum too.
fn int_type(node: &Value) -> Option<IntType> {
    let (written, plain) = clang::qual_type(node)?;
    match ctype::parse(plain.unwrap_or(written))? {
        CType::Base { name, .. } => match name {
            Base::Builtin("char") => Some((8, true)),
            Base::Builtin(name) => ctype::builtin_int(name),
            Base::Typedef(name) => ctype::standard_int(&name),
            _ => None,
        },
        _ => None,
    }
}

/// `value` converted to an integer type as C on x86_64 does: the low bits.
fn wrapped(value: i128, (bits, signed): IntType) -> i128 {
    let low = value & ((1 << bits) - 1);
    if signed && low >> (bits - 1) == 1 {
        low - (1 << bits)
    } else {
        low
    }
}

/// Whether an expression is a `float` (`false`: a `double`); `None` for any
/// other type.
fn is_float(node: &Value) -> Option<bool> {
    let (written, plain) = clang::qual_type(node)?;
    match ctype::parse(plain.unwrap_or(written))? {
        CType::Base { name, .. } => match name {
            Base::Builtin("float") => Some(true),
            Base::Builtin("double") => Some(false),
            _ => None,
        },
        _ => None,
    }
}

/// `value` in the `float` or `double` type of the expression.
fn rounded(node: &Value, value: f64) -> Option<Number> {
    let value = if is_float(node)? {
        f64::from(value as f32)
    } else {
        value
    };
    Some(Number::Float(value))
}

impl Builder<'_> {
    /// The value of an initializer when literals give it exactly: a text
    /// (valid UTF-8), a number, or for an array or a struct the list of its
    /// elements, `null` for one left out (C makes it zero).
    fn initial_value(&self, node: &Value) -> Option<Value> {
        match clang::kind(node) {
            "ImplicitValueInitExpr" => Some(Value::Null),
            "InitListExpr" => {
                let widths = self.widths_in(node).unwrap_or_default();
                let elements = list_elements(node)?;
                // A list with another number of values does not say which
                // field each is for.
                if !widths.is_empty() && widths.len() != elements.len() {
                    return None;
                }
                elements
                    .iter()
                    .enumerate()
                    .map(|(at, element)| {
                        let value = self.initial_value(element)?;
                        match widths.get(at) {
                            Some(Some(field)) => field.kept(value),
                            _ => Some(value),
                        }
                    })
                    .collect::<Option<Vec<Value>>>()
                    .map(Value::Array)
            }
            "StringLiteral" => {
                let bytes = c_string(node.get("value")?.as_str()?)?;
                String::from_utf8(bytes).ok().map(Value::String)
            }
            "ImplicitCastExpr" | "ParenExpr"
                if string_literal(node).is_some() && clang::children(node).len() == 1 =>
            {
                self.initial_value(&clang::children(node)[0])
            }
            _ => match self.number(node)? {
                // Converted to the type of what it initializes.
                Number::Int(value, _) => {
                    int_value(int_type(node).map_or(value, |ty| wrapped(value, ty)))
                }
                Number::Float(value) => serde_json::Number::from_f64(value).map(Value::Number),
            },
        }
    }

    /// The widths of the fields a list gives values to, of a struct with bit
    /// fields.
    fn widths_in(&self, list: &Value) -> Option<&[Option<BitField>]> {
        if self.bit_fields.is_empty() {
            return None;
        }
        let (written, plain) = clang::qual_type(list)?;
        match self.ty_text(plain.unwrap_or(written)) {
            Type::Named { name, file, .. } => self.bit_fields.get(&(file, name)).map(Vec::as_slice),
            _ => None,
        }
    }

    /// The value of an arithmetic constant expression as C computes it;
    /// `None` for one that overflows or that is not made of literals and
    /// enum constants (`sizeof`, another variable).
    ///
    /// The type an operator computes in comes from its operands, not from
    /// clang's text: an older clang gives some enum constants, and so what is
    /// computed with them, another type than C does
    /// ([`Builder::enum_members`]).
    fn number(&self, node: &Value) -> Option<Number> {
        use Number::{Float, Int};
        let child = |at: usize| clang::children(node).get(at).and_then(|n| self.number(n));
        let operand = |at: usize| clang::children(node).get(at).and_then(|n| self.operand(n));
        let opcode = node.get("opcode").and_then(Value::as_str).unwrap_or("");
        let text = || node.get("value").and_then(Value::as_str);
        match clang::kind(node) {
            "ParenExpr" | "ConstantExpr" => child(0),
            "IntegerLiteral" => Some(Int(text()?.parse().ok()?, int_type(node)?)),
            "FloatingLiteral" => rounded(node, text()?.parse().ok()?),
            "CharacterLiteral" => {
                let value = node.get("value")?.as_i64()?;
                let ty = int_type(node)?;
                // clang prints an `int` character constant as unsigned 32
                // bits (`'\xe9'` is 4294967273); its C value is -23, x86_64
                // `char` being signed. Other character types keep theirs.
                let value = match ty {
                    INT => wrapped(value.into(), INT),
                    _ => value.into(),
                };
                Some(Int(value, ty))
            }
            "DeclRefExpr" => {
                let constant = node.get("referencedDecl")?;
                if clang::kind(constant) != "EnumConstantDecl" {
                    return None;
                }
                let (value, ty) = self.enum_values.get(clang::name(constant)?)?;
                Some(Int(*value, (*ty)?))
            }
            "ImplicitCastExpr" | "CStyleCastExpr" => {
                match (node.get("castKind")?.as_str()?, child(0)?) {
                    // `(int)ONE` is no conversion for a clang that has `ONE`
                    // as an `int`. An enum of a system header has no type
                    // here, so no value.
                    ("IntegralCast" | "NoOp", Int(value, _)) => {
                        let ty = int_type(node).or_else(|| self.enum_type(node))?;
                        Some(Int(wrapped(value, ty), ty))
                    }
                    ("NoOp", value) => Some(value),
                    ("IntegralToBoolean", Int(value, _)) => Some(Int(i128::from(value != 0), BOOL)),
                    // From the whole number: rounded once, as C does.
                    ("IntegralToFloating", Int(value, _)) => Some(Float(if is_float(node)? {
                        f64::from(value as f32)
                    } else {
                        value as f64
                    })),
                    ("FloatingCast", Float(value)) => rounded(node, value),
                    _ => None,
                }
            }
            "UnaryOperator" => match (opcode, operand(0)?) {
                ("+", Float(value)) => Some(Float(value)),
                ("-", Float(value)) => Some(Float(-value)),
                ("+", Int(value, ty)) => computed(value, promoted(ty)),
                ("-", Int(value, ty)) => computed(-value, promoted(ty)),
                ("~", Int(value, ty)) => computed(!value, promoted(ty)),
                _ => None,
            },
            "BinaryOperator" => match (operand(0)?, operand(1)?) {
                (Int(a, left), Int(b, right)) => {
                    let (left, right) = (promoted(left), promoted(right));
                    if matches!(opcode, "<<" | ">>") {
                        // In the type of what is shifted.
                        if a < 0 || !(0..i128::from(left.0)).contains(&b) {
                            return None;
                        }
                        return computed(if opcode == "<<" { a << b } else { a >> b }, left);
                    }
                    let ty = common(left, right);
                    let (a, b) = (wrapped(a, ty), wrapped(b, ty));
                    let value = match opcode {
                        "+" => a + b,
                        "-" => a - b,
                        "*" => a.checked_mul(b)?,
                        "/" => a.checked_div(b)?,
                        "%" => a.checked_rem(b)?,
                        "|" => a | b,
                        "&" => a & b,
                        "^" => a ^ b,
                        _ => return None,
                    };
                    computed(value, ty)
                }
                (Float(a), Float(b)) => match opcode {
                    "+" => rounded(node, a + b),
                    "-" => rounded(node, a - b),
                    "*" => rounded(node, a * b),
                    "/" => rounded(node, a / b),
                    _ => None,
                },
                _ => None,
            },
            _ => None,
        }
    }

    /// An operand with its own type: without the conversion clang writes
    /// around it for the operator, which follows from the types clang has.
    fn operand(&self, node: &Value) -> Option<Number> {
        let converted = clang::kind(node) == "ImplicitCastExpr"
            && node.get("castKind").and_then(Value::as_str) == Some("IntegralCast");
        self.number(if converted {
            clang::children(node).first()?
        } else {
            node
        })
    }

    /// The integer type C keeps the enum an expression is of in: that of
    /// its values ([`Builder::enum_members`]), which clang's text of a cast
    /// (`(level)-1`) does not say.
    fn enum_type(&self, node: &Value) -> Option<IntType> {
        let (written, plain) = clang::qual_type(node)?;
        [Some(written), plain]
            .into_iter()
            .flatten()
            .find_map(|text| {
                let CType::Base { name, .. } = ctype::parse(text)? else {
                    return None;
                };
                match name {
                    // clang writes `enum level` for a typedef of the typedef too.
                    Base::Enum(tag) => *self
                        .enum_types
                        .get(&format!("enum {tag}"))
                        .or_else(|| self.enum_types.get(&tag))?,
                    Base::Typedef(name) => *self.enum_types.get(&name)?,
                    // The enum of the same declaration.
                    Base::Unnamed(text) if text.contains("unnamed enum") => {
                        ctype::builtin_int(self.unnamed_enum_type)
                    }
                    _ => None,
                }
            })
    }
}

/// A C string literal as clang prints it (`"a\n"`, with the quotes) to
/// its bytes; `None` for wide and other prefixed literals.
pub fn c_string(text: &str) -> Option<Vec<u8>> {
    let inner = text.strip_prefix('"')?.strip_suffix('"')?;
    let bytes = inner.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        i += 1;
        if b != b'\\' {
            out.push(b);
            continue;
        }
        let e = *bytes.get(i)?;
        i += 1;
        match e {
            b'n' => out.push(b'\n'),
            b't' => out.push(b'\t'),
            b'r' => out.push(b'\r'),
            b'a' => out.push(7),
            b'b' => out.push(8),
            b'f' => out.push(12),
            b'v' => out.push(11),
            b'e' => out.push(27),
            b'\\' | b'"' | b'\'' | b'?' => out.push(e),
            b'x' => {
                let start = i;
                while i < bytes.len() && bytes[i].is_ascii_hexdigit() {
                    i += 1;
                }
                let v =
                    u32::from_str_radix(std::str::from_utf8(&bytes[start..i]).ok()?, 16).ok()?;
                out.push(u8::try_from(v).ok()?);
            }
            b'0'..=b'7' => {
                let start = i - 1;
                while i < bytes.len() && i < start + 3 && (b'0'..=b'7').contains(&bytes[i]) {
                    i += 1;
                }
                let v = u32::from_str_radix(std::str::from_utf8(&bytes[start..i]).ok()?, 8).ok()?;
                out.push(u8::try_from(v).ok()?);
            }
            _ => return None,
        }
    }
    Some(out)
}

/// Where a node starts in its file (the expansion place inside a macro).
fn node_offset(node: &Value) -> Option<u64> {
    let loc = node
        .get("range")
        .and_then(|r| r.get("begin"))
        .or_else(|| node.get("loc"))?;
    let loc = loc.get("expansionLoc").unwrap_or(loc);
    loc.get("offset")?.as_u64()
}

/// 1-based line and column (in characters) of a byte offset.
fn line_col(text: &str, offset: u64) -> (u32, u32) {
    let offset = (offset as usize).min(text.len());
    let offset = (0..=offset)
        .rev()
        .find(|&o| text.is_char_boundary(o))
        .unwrap_or(0);
    let before = &text[..offset];
    let line = before.matches('\n').count() as u32 + 1;
    let line_start = before.rfind('\n').map_or(0, |i| i + 1);
    let column = text[line_start..offset].chars().count() as u32 + 1;
    (line, column)
}

/// `#include "x.h"` and `#include <x.h>` targets.
fn include_target(line: &str, open: char, close: char) -> Option<String> {
    let rest = line.trim_start().strip_prefix('#')?.trim_start();
    let rest = rest.strip_prefix("include")?.trim_start();
    let rest = rest.strip_prefix(open)?;
    let end = rest.find(close)?;
    Some(rest[..end].to_string())
}

fn quoted_includes(text: &str) -> Vec<String> {
    text.lines()
        .filter_map(|line| include_target(line, '"', '"'))
        .collect()
}

/// The project file `#include "header"` in `from` names: next to `from`,
/// else from the top of `src`.
fn resolve_include(from: &str, header: &str, sources: &BTreeMap<String, String>) -> Option<String> {
    let dir = from.rsplit_once('/').map_or("", |(d, _)| d);
    let near = if dir.is_empty() {
        header.to_string()
    } else {
        format!("{dir}/{header}")
    };
    project_file(&near, sources).or_else(|| project_file(header, sources))
}

/// The `#define`s of a file, with their continuation lines, except include
/// guards (`#ifndef X` then `#define X` with nothing after it).
fn defines(text: &str) -> Vec<Snippet> {
    let lines: Vec<&str> = text.lines().collect();
    let mut guards = BTreeSet::new();
    let mut out = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i];
        let directive = line.trim_start().strip_prefix('#').map(str::trim_start);
        if let Some(rest) = directive.and_then(|d| d.strip_prefix("ifndef")) {
            guards.insert(rest.trim().to_string());
        }
        let Some(rest) = directive.and_then(|d| d.strip_prefix("define")) else {
            i += 1;
            continue;
        };
        let first = i;
        let mut source = line.to_string();
        while source.ends_with('\\') && i + 1 < lines.len() {
            i += 1;
            source.push('\n');
            source.push_str(lines[i]);
        }
        let body = rest.trim();
        let guard = guards.contains(body) && !body.contains(char::is_whitespace);
        if !guard {
            out.push(Snippet {
                span: Span {
                    line: first as u32 + 1,
                    column: 1,
                    end_line: i as u32 + 1,
                },
                source,
                file: None,
            });
        }
        i += 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn c_strings_decode_their_escapes() {
        assert_eq!(
            c_string(r#""a\n\t\\\"\x41\101\0z""#).unwrap(),
            b"a\n\t\\\"AA\0z"
        );
        assert!(c_string(r#"L"wide""#).is_none());
    }

    /// Issue #37: headers reached through other headers count, each once;
    /// a cycle ends; the module's own files are left out; the list stops
    /// at [`MAX_INCLUDED_FILES`] and says so.
    #[test]
    fn project_includes_follow_headers_once_up_to_the_cap() {
        fn add(sources: &mut BTreeMap<String, String>, file: &str, text: &str) {
            sources.insert(file.to_string(), text.to_string());
        }
        let mut sources = BTreeMap::new();
        add(
            &mut sources,
            "main.c",
            "#include \"main.h\"\n#include \"a.h\"\n",
        );
        add(
            &mut sources,
            "main.h",
            "#include <stdio.h>\n#include \"b.h\"\n",
        );
        add(
            &mut sources,
            "a.h",
            "#include \"b.h\"\n#include \"missing.h\"\n",
        );
        add(
            &mut sources,
            "b.h",
            "#include \"a.h\"\n#include \"main.h\"\n#include \"../b.h\"\n",
        );
        let c_files = vec!["main.c".to_string()];
        let read: Vec<String> = ["main.c", "main.h", "a.h", "b.h"]
            .map(String::from)
            .to_vec();
        assert_eq!(
            project_includes(&read, "main.c", &c_files, &sources),
            (vec!["a.h".to_string(), "b.h".to_string()], false)
        );
        // A chain longer than the cap.
        for i in 0..70 {
            add(
                &mut sources,
                &format!("h{i}.h"),
                &format!("#include \"h{}.h\"\n", i + 1),
            );
        }
        add(&mut sources, "main.c", "#include \"h0.h\"\n");
        let (found, cut) = project_includes(&["main.c".to_string()], "main.c", &c_files, &sources);
        assert!(cut);
        assert_eq!(found.len(), MAX_INCLUDED_FILES);
        assert_eq!(
            found[MAX_INCLUDED_FILES - 1],
            format!("h{}.h", MAX_INCLUDED_FILES - 1)
        );
        // Bytes: three headers of 400 KiB, the third past the cap.
        let big = "x".repeat(400 * 1024);
        add(
            &mut sources,
            "main.c",
            "#include \"b1.h\"\n#include \"b2.h\"\n#include \"b3.h\"\n",
        );
        for name in ["b1.h", "b2.h", "b3.h"] {
            add(&mut sources, name, &big);
        }
        let (found, cut) = project_includes(&["main.c".to_string()], "main.c", &c_files, &sources);
        assert!(cut);
        assert_eq!(found, ["b1.h", "b2.h"]);
    }

    #[test]
    fn include_guards_are_not_macros() {
        let found = defines(
            "#ifndef T_H\n#define T_H\n#define INIT { NULL, 0 }\n#define SQ(x) \\\n  ((x) * (x))\n#endif\n",
        );
        let texts: Vec<&str> = found.iter().map(|s| s.source.as_str()).collect();
        assert_eq!(
            texts,
            [
                "#define INIT { NULL, 0 }",
                "#define SQ(x) \\\n  ((x) * (x))"
            ]
        );
        assert_eq!((found[1].span.line, found[1].span.end_line), (4, 5));
    }

    #[test]
    fn lines_and_columns_count_characters() {
        let text = "ab\n한c\nd";
        assert_eq!(line_col(text, 0), (1, 1));
        assert_eq!(line_col(text, 6), (2, 2));
        assert_eq!(line_col(text, 8), (3, 1));
    }
}
