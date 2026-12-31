//! What `suggest` reads about the functions of a C project (docs/partial.md
//! "C"): from the same clang syntax trees the C frontend reads, one walk
//! over each definition's body with an explicit stack. Per function: where
//! it is (file, byte range, the name's offset) for the linking code, the
//! project functions it calls or names, the other functions it calls by
//! name, the mutable global and `static` state it names, whether a `FILE`
//! appears, whether a string literal in it prints `errno` (`%m`), and what
//! the safety score counts (pointer arithmetic, reads and writes through
//! pointers, buffer copies, memory management).

use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;
use serde_json::Value;

use crate::frontend_c::build::{Unit, module_of};
use crate::frontend_c::clang;
use crate::partial::c::places::{self, Defined, Hands, Project, Unions};
use crate::partial::c::uses::{self, OwnBool, Uses};
use crate::partial::suggest::SafetyCounts;

/// What [`facts`] found.
#[derive(Debug, Clone, Default, Serialize)]
pub struct CFacts {
    pub functions: Vec<CFunction>,
    /// Per `.c` file of the build, the function definitions its unit holds
    /// (its own and those of project headers it includes), by id: the
    /// profile build registers each of them in that unit.
    pub units: Vec<UnitFunctions>,
    /// The files with a string literal outside any function (a variable's
    /// initializer) that holds a `%m` conversion printing `errno`
    /// ([`prints_errno`]).
    pub errno_formats: BTreeSet<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct UnitFunctions {
    pub file: String,
    /// (id, C name).
    pub defined: Vec<(String, String)>,
}

/// One function definition.
#[derive(Debug, Clone, Serialize)]
pub struct CFunction {
    /// `pack.c:rle_encode`: the module (the `.c` file a header's items go
    /// to) and the C name, as the rules' slots name it.
    pub id: String,
    pub module: String,
    /// The file the definition is in.
    pub file: String,
    pub name: String,
    pub line: u32,
    pub end_line: u32,
    pub lines: u32,
    /// The definition's bytes in `file`, and the name's offset; None when
    /// a macro writes them (the linking code cannot rewrite it).
    pub span: Option<(usize, usize)>,
    pub name_at: Option<usize>,
    pub storage: Option<String>,
    pub is_inline: bool,
    pub variadic: bool,
    /// The return type as clang spells it (`size_t`, `struct stats`).
    pub returns: String,
    pub params: Vec<CParamFacts>,
    /// Project functions it calls or names (a pointer to one), by id.
    pub calls: Vec<String>,
    /// Other functions it calls or names, by name.
    pub std_calls: BTreeSet<String>,
    /// Mutable file-scope variables it names: (name, `project` or
    /// `system`).
    pub globals: BTreeSet<(String, String)>,
    /// The project's `const` file-scope variables it names.
    #[serde(skip)]
    pub constants: BTreeSet<String>,
    /// Its mutable `static` (or `extern`) locals.
    pub statics: BTreeSet<String>,
    /// A `FILE` type appears in it.
    pub file_type: bool,
    /// A string literal in it holds a `%m` conversion that prints `errno`
    /// ([`prints_errno`]), other than one handed straight to a function
    /// that reads `%m` another way ([`OTHER_FORMATS`]) or prints the text
    /// as it is ([`PLAIN_TEXT`]); one handed straight to what may print
    /// formats ([`Taker::Printf`]) is no date format.
    pub errno_format: bool,
    pub safety: SafetyCounts,
    pub loop_depth: u32,
    /// A pointer parameter's next is its length when a project function
    /// has one there; [`facts`] follows them.
    #[serde(skip)]
    pub length_if: Vec<LengthIf>,
}

/// A pointer parameter handed on with the parameter after it.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct LengthIf {
    /// The pointer's evidence that waits for the callee's.
    pub waits: Evidence,
    /// The callee's id, and the evidence that settles it.
    pub callee: String,
    pub on: Evidence,
}

/// Evidence that a pointer parameter's next is its length.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Evidence {
    /// The pointer's index.
    pub param: usize,
    /// It holds when two pointers the function came with lead to one place
    /// too ([`uses::ParamUse::together`]).
    pub together: bool,
}

/// One parameter, and how the body uses it ([`crate::partial::c::uses`]).
#[derive(Debug, Clone, Default, Serialize)]
pub struct CParamFacts {
    pub name: String,
    /// As clang spells it (`const unsigned char *`).
    pub c_type: String,
    /// A pointer the function may write through (its items are not
    /// `const`).
    pub writable: bool,
    /// The body reads it as a NUL-terminated string.
    pub string: bool,
    /// The next parameter is its length (the body uses it as one, or hands
    /// both to a project function that does).
    pub length: bool,
    /// The body's own evidence shows the length (which fixes its unit:
    /// items, or bytes of a byte pointer); not one learned only from a
    /// project function the pair is handed to.
    #[serde(skip)]
    pub length_in_items: bool,
    /// `length` holds when two pointers the function came with lead to one
    /// place too.
    #[serde(skip)]
    pub length_together: bool,
    /// The body reads what it points to (a value read, a compound
    /// assignment, `++`/`--`).
    pub reads_through: bool,
}

/// Functions that copy or fill buffers.
pub const BUFFER_COPIES: &[&str] = &[
    "memcpy",
    "memmove",
    "memset",
    "memccpy",
    "strcpy",
    "strncpy",
    "stpcpy",
    "stpncpy",
    "strcat",
    "strncat",
    "sprintf",
    "snprintf",
    "vsprintf",
    "vsnprintf",
    "strdup",
    "strndup",
    "bcopy",
];

/// Functions that manage memory.
pub const MEMORY: &[&str] = &[
    "malloc",
    "calloc",
    "realloc",
    "reallocarray",
    "free",
    "aligned_alloc",
    "posix_memalign",
];

/// The facts of every function definition in `units`. `sources` holds the
/// project's `.c` and `.h` files; `c_files` are the build's `.c` files.
pub fn facts(units: &[Unit], sources: &BTreeMap<String, String>, c_files: &[String]) -> CFacts {
    // Project function names with a definition: a call of one is a call
    // edge; any other name is a library function.
    let mut defined: Defined = BTreeMap::new();
    for unit in units {
        for (file, node) in &unit.decls {
            if is_definition(node)
                && let Some(name) = clang::name(node)
            {
                let entry = defined.entry(name.to_string()).or_default();
                let is_static = storage(node).as_deref() == Some("static");
                if !entry.iter().any(|(f, _)| f == file) {
                    entry.push((file.clone(), is_static));
                }
            }
        }
    }
    let mut hands: BTreeMap<String, Hands> = BTreeMap::new();
    // Per unit, whether `bool` is the program's own name in it (clang writes
    // it as it does C's in places of the bodies).
    let mut own_bool: Vec<OwnBool> = Vec::new();
    for unit in units {
        let made = unit.decls.iter().map(|(_, node)| node);
        let made = made.filter(|node| clang::kind(node) == "TypedefDecl");
        own_bool.push(made.map(uses::own_bool).max().unwrap_or_default());
        let mut unions = Unions::new();
        for (_, node) in &unit.decls {
            places::unions(node, &mut unions);
        }
        for (_, node) in unit.decls.iter().filter(|(_, node)| is_definition(node)) {
            if let Some(name) = clang::name(node) {
                hands
                    .entry(name.to_string())
                    .or_default()
                    .read(node, &defined, &unions);
            }
        }
    }
    let project = Project::new(defined, &hands);
    let mut lines: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
    let mut out = CFacts::default();
    // Where each definition is in `out`. One in a header stands in every unit
    // that includes it, and may be another function in each (`#if`, a macro,
    // a typedef, a `bool` of the file's own): what is said of it holds in all.
    let mut seen: BTreeMap<(String, String), usize> = BTreeMap::new();
    for (unit, own) in units.iter().zip(own_bool) {
        // File-scope variables of the project: clang node id to (name,
        // mutable). Ids are per unit.
        let mut globals: BTreeMap<&str, (&str, bool)> = BTreeMap::new();
        for (_, node) in &unit.decls {
            if clang::kind(node) == "VarDecl"
                && let (Some(id), Some(name)) = (node_id(node), clang::name(node))
            {
                globals.insert(id, (name, !const_object(type_text(node))));
            }
        }
        // A format kept outside the functions (`static const char *const
        // MESSAGES[] = {.., "%s: %m\n"}`): each variable's initializer is
        // walked once per unit that holds it, until its file is known.
        for (file, node) in &unit.decls {
            if clang::kind(node) == "VarDecl"
                && !out.errno_formats.contains(file)
                && holds_errno_format(node)
            {
                out.errno_formats.insert(file.clone());
            }
        }
        let mut here = UnitFunctions {
            file: unit.file.clone(),
            defined: Vec::new(),
        };
        for (file, node) in &unit.decls {
            if !is_definition(node) {
                continue;
            }
            let Some(name) = clang::name(node) else {
                continue;
            };
            let module = module_of(file, c_files);
            let id = format!("{module}:{name}");
            here.defined.push((id.clone(), name.to_string()));
            let text = sources.get(file).map_or("", String::as_str);
            let starts = lines
                .entry(file.as_str())
                .or_insert_with(|| line_starts(text));
            let f = function(
                node,
                Place {
                    id,
                    module: module.clone(),
                    file: file.clone(),
                    name: name.to_string(),
                },
                text,
                starts,
                &globals,
                &project,
                own,
                c_files,
            );
            match seen.get(&(file.clone(), name.to_string())) {
                Some(&first) => out.functions[first].also(f),
                None => {
                    seen.insert((file.clone(), name.to_string()), out.functions.len());
                    out.functions.push(f);
                }
            }
        }
        out.units.push(here);
    }
    follow_lengths(&mut out.functions);
    out
}

impl CFunction {
    /// Adds what another file that includes its header makes of it: it may do
    /// what it does in either, and its pointers are what both show.
    fn also(&mut self, other: CFunction) {
        self.calls.extend(other.calls);
        self.calls.sort();
        self.calls.dedup();
        self.std_calls.extend(other.std_calls);
        self.globals.extend(other.globals);
        self.constants.extend(other.constants);
        self.statics.extend(other.statics);
        self.file_type |= other.file_type;
        self.errno_format |= other.errno_format;
        // Where one shows a length and the other hands it on, the callee says.
        let shown = |params: &[CParamFacts], by: Evidence| {
            params.get(by.param).is_some_and(|p| match by.together {
                true => p.length_together,
                false => p.length,
            })
        };
        let both: BTreeSet<&LengthIf> = other.length_if.iter().collect();
        self.length_if
            .retain(|l| shown(&other.params, l.waits) || both.contains(l));
        let waits = other.length_if.into_iter();
        self.length_if
            .extend(waits.filter(|l| shown(&self.params, l.waits)));
        for (p, o) in self.params.iter_mut().zip(other.params) {
            p.writable |= o.writable;
            p.reads_through |= o.reads_through;
            p.string &= o.string;
            p.length &= o.length;
            p.length_in_items &= o.length_in_items;
            p.length_together &= o.length_together;
        }
    }
}

/// A pointer's next parameter is its length when the function hands both
/// to a project function's pointer and length (`rle_encode(src, src_len,
/// ..)`): from the lengths each body shows, one walk along the waiting
/// callers, so a chain of n functions is n steps. A call that may hand one
/// place to two parameters takes the callee's evidence that holds then.
fn follow_lengths(functions: &mut [CFunction]) {
    let index: BTreeMap<String, usize> = functions
        .iter()
        .enumerate()
        .map(|(i, f)| (f.id.clone(), i))
        .collect();
    let mut waiting: BTreeMap<(usize, Evidence), Vec<(usize, Evidence)>> = BTreeMap::new();
    let mut queue: Vec<(usize, Evidence)> = Vec::new();
    for (fi, f) in functions.iter().enumerate() {
        for (param, p) in f.params.iter().enumerate() {
            for (together, shown) in [(false, p.length), (true, p.length_together)] {
                queue.extend(shown.then_some((fi, Evidence { param, together })));
            }
        }
        for via in &f.length_if {
            if let Some(&ci) = index.get(&via.callee) {
                waiting
                    .entry((ci, via.on))
                    .or_default()
                    .push((fi, via.waits));
            }
        }
    }
    while let Some(done) = queue.pop() {
        for (fi, waits) in waiting.remove(&done).unwrap_or_default() {
            let Some(p) = functions[fi].params.get_mut(waits.param) else {
                continue;
            };
            let shown = if waits.together {
                &mut p.length_together
            } else {
                &mut p.length
            };
            if !*shown {
                *shown = true;
                queue.push((fi, waits));
            }
        }
    }
}

struct Place {
    id: String,
    module: String,
    file: String,
    name: String,
}

fn is_definition(node: &Value) -> bool {
    clang::kind(node) == "FunctionDecl"
        && clang::children(node)
            .iter()
            .any(|c| clang::kind(c) == "CompoundStmt")
}

fn storage(node: &Value) -> Option<String> {
    node.get("storageClass")
        .and_then(Value::as_str)
        .map(str::to_string)
}

fn node_id(node: &Value) -> Option<&str> {
    node.get("id").and_then(Value::as_str)
}

/// The type as written (`qualType`).
fn type_text(node: &Value) -> &str {
    clang::qual_type(node).map_or("", |(q, _)| q)
}

/// The type as written, or its desugared form when there is one (a
/// typedef of a pointer).
fn plain_type(node: &Value) -> &str {
    clang::qual_type(node).map_or("", |(q, d)| d.unwrap_or(q))
}

/// Whether a variable of this type can never change: its base is `const`
/// and every pointer level is `const` too (`const char *const NAMES[]`),
/// so nothing it holds or points to is written through it.
pub fn const_object(ty: &str) -> bool {
    let words: Vec<&str> = ty
        .split(|c: char| c.is_whitespace() || c == '[' || c == ']')
        .filter(|w| !w.is_empty())
        .collect();
    let mut base_const = false;
    let mut stars = 0usize;
    let mut const_stars = 0usize;
    for (i, w) in words.iter().enumerate() {
        let w = w.trim_end_matches(|c: char| c.is_ascii_digit());
        if w.chars().all(|c| c == '*') && !w.is_empty() {
            stars += w.len();
            if words.get(i + 1) == Some(&"const") {
                const_stars += 1;
            }
            continue;
        }
        if w == "const" && stars == 0 {
            base_const = true;
        }
        if let Some(rest) = w.strip_prefix('*') {
            // `*const` written together.
            stars += 1;
            if rest == "const" {
                const_stars += 1;
            }
        }
    }
    base_const && stars == const_stars
}

fn line_starts(text: &str) -> Vec<usize> {
    let mut starts = vec![0];
    for (i, b) in text.bytes().enumerate() {
        if b == b'\n' {
            starts.push(i + 1);
        }
    }
    starts
}

fn line_of(starts: &[usize], offset: usize) -> u32 {
    let i = match starts.binary_search(&offset) {
        Ok(i) => i,
        Err(i) => i.saturating_sub(1),
    };
    u32::try_from(i + 1).unwrap_or(u32::MAX)
}

/// The offset of a plain location (not in a macro), when the text there is
/// `want`.
fn plain_offset(loc: &Value, text: &str, want: &str) -> Option<usize> {
    if loc.get("spellingLoc").is_some() || loc.get("expansionLoc").is_some() {
        return None;
    }
    let at = usize::try_from(loc.get("offset")?.as_u64()?).ok()?;
    (text.get(at..at.checked_add(want.len())?) == Some(want)).then_some(at)
}

/// Functions whose call reads or writes outside the program's memory.
pub const IO_FUNCTIONS: &[&str] = &[
    "printf",
    "fprintf",
    "vprintf",
    "vfprintf",
    "dprintf",
    "puts",
    "fputs",
    "putchar",
    "fputc",
    "putc",
    "fwrite",
    "fread",
    "fgets",
    "fgetc",
    "getc",
    "getchar",
    "gets",
    "ungetc",
    "scanf",
    "fscanf",
    "vscanf",
    "vfscanf",
    "getline",
    "getdelim",
    "fopen",
    "fdopen",
    "freopen",
    "fclose",
    "fflush",
    "fseek",
    "fseeko",
    "ftell",
    "ftello",
    "rewind",
    "fgetpos",
    "fsetpos",
    "feof",
    "ferror",
    "clearerr",
    "perror",
    "remove",
    "rename",
    "tmpfile",
    "tmpnam",
    "setvbuf",
    "setbuf",
    "fileno",
    "popen",
    "pclose",
    "open",
    "openat",
    "creat",
    "close",
    "read",
    "write",
    "pread",
    "pwrite",
    "lseek",
    "stat",
    "fstat",
    "lstat",
    "unlink",
    "mkdir",
    "rmdir",
    "opendir",
    "readdir",
    "closedir",
    "chdir",
    "getcwd",
    "access",
    "socket",
    "connect",
    "bind",
    "listen",
    "accept",
    "send",
    "recv",
    "sendto",
    "recvfrom",
    "select",
    "poll",
    "ioctl",
    "fcntl",
    "dup",
    "dup2",
    "pipe",
    "fork",
    "execv",
    "execve",
    "execvp",
    "execl",
    "execlp",
    "system",
    "wait",
    "waitpid",
    "getpid",
    "getppid",
    "getenv",
    "secure_getenv",
    "setenv",
    "putenv",
    "unsetenv",
    "exit",
    "_exit",
    "_Exit",
    "abort",
    "atexit",
    "at_quick_exit",
    "quick_exit",
    "mmap",
    "munmap",
    "sleep",
    "usleep",
    "nanosleep",
    "__errno_location",
    "__assert_fail",
    "isatty",
];

/// C library functions that set `errno` on an error (a number out of
/// range, a domain error). The core cannot set the program's `errno`, so
/// a function calling one stays in C when the program reads `errno`
/// anywhere ([`ERRNO_READERS`]). `malloc` and the like set it only when
/// memory runs out and are not listed.
pub const ERRNO_SETTING: &[&str] = &[
    "strtol",
    "strtoul",
    "strtoll",
    "strtoull",
    "strtoimax",
    "strtoumax",
    "strtod",
    "strtof",
    "strtold",
    "atoi",
    "atol",
    "atoll",
    "atof",
    "sscanf",
    "wcstol",
    "wcstoul",
    "wcstod",
    "mbstowcs",
    "wcstombs",
    "mbrtowc",
    "mbtowc",
    "wcrtomb",
    "sqrt",
    "sqrtf",
    "sqrtl",
    "pow",
    "powf",
    "powl",
    "exp",
    "expf",
    "expl",
    "exp2",
    "expm1",
    "log",
    "logf",
    "logl",
    "log10",
    "log10f",
    "log2",
    "log2f",
    "log1p",
    "acos",
    "acosf",
    "asin",
    "asinf",
    "acosh",
    "atanh",
    "cosh",
    "sinh",
    "fmod",
    "fmodf",
    "remainder",
    "ldexp",
    "scalbn",
    "hypot",
    "lgamma",
    "tgamma",
    "lround",
    "llround",
    "lrint",
    "llrint",
];

/// What reads `errno`: naming it (the function under its macro:
/// `__errno_location` in glibc, `__error` in BSD and macOS, `_errno` in
/// Windows C runtimes) and the functions that print it. Any of them
/// anywhere counts: a program that learns of a failure from a return
/// value (a NaN, `LONG_MAX`) and then prints `strerror(errno)` reads what
/// that very call left, without storing to `errno` first. A `%m` in a
/// format prints it with none of these names ([`prints_errno`]).
pub const ERRNO_READERS: &[&str] = &[
    "__errno_location",
    "__error",
    "_errno",
    "perror",
    "strerror",
    "strerror_r",
    "err",
    "verr",
    "warn",
    "vwarn",
];

/// Functions whose format gives `%m` another meaning: the month of the
/// time functions, an allocated string (`%ms`) of the scanning ones. A
/// string literal handed straight to one of them does not print `errno`,
/// unless the project defines a function of that name ([`taker`]).
pub const OTHER_FORMATS: &[&str] = &[
    "strftime",
    "strftime_l",
    "wcsftime",
    "wcsftime_l",
    "strptime",
    "strptime_l",
    "scanf",
    "fscanf",
    "sscanf",
    "vscanf",
    "vfscanf",
    "vsscanf",
    "wscanf",
    "fwscanf",
    "swscanf",
    "__isoc99_scanf",
    "__isoc99_fscanf",
    "__isoc99_sscanf",
    "__isoc99_vscanf",
    "__isoc99_vfscanf",
    "__isoc99_vsscanf",
    "__isoc23_scanf",
    "__isoc23_fscanf",
    "__isoc23_sscanf",
    "__isoc23_vscanf",
    "__isoc23_vfscanf",
    "__isoc23_vsscanf",
];

/// Functions that print a string as it is: a string literal handed
/// straight to one of them is no format, unless the project defines a
/// function of that name ([`taker`]). `__assert_fail` is what glibc's and
/// musl's `assert` hands the text of its expression to (`"n % m == 0"`).
pub const PLAIN_TEXT: &[&str] = &["puts", "fputs", "__assert_fail"];

/// Functions that print a `printf` format with a `va_list`: a string
/// literal handed straight to one of them, as to any variadic function
/// (`printf`, `syslog`, `errx`, the program's own `die(fmt, ...)`), is a
/// format that gets printed.
pub const VA_FORMATS: &[&str] = &[
    "vprintf",
    "vfprintf",
    "vdprintf",
    "vsprintf",
    "vsnprintf",
    "vasprintf",
    "vsyslog",
    "verr",
    "verrx",
    "vwarn",
    "vwarnx",
    "vwprintf",
    "vfwprintf",
    "vswprintf",
    "obstack_vprintf",
    "__vprintf_chk",
    "__vfprintf_chk",
    "__vdprintf_chk",
    "__vsprintf_chk",
    "__vsnprintf_chk",
    "__vasprintf_chk",
    "__vsyslog_chk",
    "__vwprintf_chk",
    "__vfwprintf_chk",
    "__vswprintf_chk",
    "__obstack_vprintf_chk",
    "__builtin_vprintf",
    "__builtin_vfprintf",
    "__builtin_vsprintf",
    "__builtin_vsnprintf",
];

/// What a string literal is handed to, for the `%m` in it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Taker {
    /// No call, or one of a function with a fixed list of arguments
    /// ([`fixed_arguments`]): a variable, the program's own wrapper of
    /// `strftime`.
    Unseen,
    /// A function of [`OTHER_FORMATS`] or [`PLAIN_TEXT`]: the literal is
    /// no format of `printf`.
    Other,
    /// A function that may print a format: one of [`VA_FORMATS`], or one
    /// whose type shows no fixed list of arguments. The literal is
    /// printed as a format whatever else is in it.
    Printf,
}

/// The type of what a call calls (`int (*)(const char *, ...)`, of a
/// function's name and of a pointer alike) shows a fixed list of
/// arguments, the one behind its `(*)`. Not so with a `...` or a
/// `va_list` anywhere in it (one of a parameter's own type counts too),
/// without a prototype (`int (*)()`: the function may be variadic), and
/// where clang prints a `typedef`'s name (`printer *`) or a `typeof`
/// (`typeof (printf) *`) for the function type. A `typeof` anywhere in it
/// is enough: a cast in its expression has a `(*)(` of its own.
fn fixed_arguments(ty: &str) -> bool {
    ty.contains("(*)(")
        && !["...", "()", "va_list", "typeof"]
            .iter()
            .any(|open| ty.contains(open))
}

/// What a call hands its arguments to ([`Taker`]): by the callee's name,
/// then by its type. A name a file of the project defines says nothing of
/// what the function does: the project's own `puts` may print a format.
fn taker(call: &[Value], defined: &Defined) -> Taker {
    let name = callee(call);
    if name.is_some_and(|n| {
        (OTHER_FORMATS.contains(&n) || PLAIN_TEXT.contains(&n)) && !defined.contains_key(n)
    }) {
        Taker::Other
    } else if name.is_none_or(|n| !VA_FORMATS.contains(&n))
        && call.first().is_some_and(|c| fixed_arguments(plain_type(c)))
    {
        Taker::Unseen
    } else {
        Taker::Printf
    }
}

/// A format that prints `errno`: a `%m` conversion, which glibc and musl
/// print as `strerror(errno)` in `printf`, `syslog` and their kin, read
/// from a string literal as clang prints it. After the `%`, flags, a
/// width, a precision and length modifiers may come before the `m`
/// (`%-20m`, `%#m`; `%Zm`, `%w8m`: [`glibc_length_m`]); `%%` is a percent
/// sign. Every string literal of a
/// program is read as a format: one kept in a variable or handed to the
/// program's own wrapper reaches `printf` unseen.
///
/// But for a date format, whose `%m` is the month: a literal holding a
/// `%Y`, `%y` or `%M` conversion (the year and the minute of `strftime`)
/// and no `%%`. None of the three is a conversion or a length modifier
/// of `printf`, in C23 or in glibc, so the literal is no format `printf`
/// takes (`%H` is left out: C23 makes `H` a length modifier). Only what
/// `strftime` reads between the two, a flag or a width (`%-y`, `%04Y`),
/// leaves the letter a conversion: a blank, a `.` or a length is a percent
/// sign in a sentence (`"100% yield: %m"`), which `printf` prints. With a
/// `%%` it may be a format of two passes, `strftime` turning `%%m` into
/// the `%m` that `printf` prints. A literal that is `printed`, handed
/// straight to what may print formats ([`Taker::Printf`]), is no date
/// format: `printf("%Y-%m-%d")` is not what the standard defines, and
/// glibc prints the `%Y` back as written and `errno` at the `%m`.
pub fn prints_errno(literal: &str, printed: bool) -> bool {
    let bytes = literal.as_bytes();
    let (mut errno, mut date, mut percent) = (false, false, false);
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] != b'%' {
            i += 1;
            continue;
        }
        i += 1;
        let from = i;
        while bytes
            .get(i)
            .is_some_and(|b| b.is_ascii_digit() || b"-+ #'*.$IhlLqjzt".contains(b))
        {
            i += 1;
        }
        let dated = bytes[from..i]
            .iter()
            .all(|b| b.is_ascii_digit() || b"-+#".contains(b));
        match bytes.get(i) {
            Some(b'm') => errno = true,
            Some(b'Y' | b'y' | b'M') if dated => date = true,
            Some(b'%') => percent = true,
            Some(b'Z' | b'w') if glibc_length_m(&bytes[i..]) => errno = true,
            _ => {}
        }
        i += 1;
    }
    errno && (printed || !date || percent)
}

/// `Zm`, `wNm` or `wfNm`: an `m` behind a length modifier `printf` shares
/// a letter of with `strftime` (`%Z` the time zone, `%w` the weekday), so
/// only the whole of it is read. `Z` is glibc's old name of `z`, `wN` and
/// `wfN` are C23's bit widths (7.23.6.1, `%w32d`); glibc 2.41 prints
/// `errno` at `%Zm`, `%w8m` and `%wf64m`. Any number counts as a width.
fn glibc_length_m(conversion: &[u8]) -> bool {
    match conversion {
        [b'Z', b'm', ..] => true,
        [b'w', rest @ ..] => {
            let rest = rest.strip_prefix(b"f").unwrap_or(rest);
            let width = rest.iter().take_while(|b| b.is_ascii_digit()).count();
            width > 0 && rest.get(width) == Some(&b'm')
        }
        _ => false,
    }
}

/// The text of a string literal as clang prints it (quoted, escapes kept).
fn literal_text(node: &Value) -> Option<&str> {
    (clang::kind(node) == "StringLiteral")
        .then(|| node.get("value").and_then(Value::as_str))
        .flatten()
}

/// A string literal under `root` holds a `%m` conversion: one walk with
/// an explicit stack.
fn holds_errno_format(root: &Value) -> bool {
    let mut stack = vec![root];
    while let Some(n) = stack.pop() {
        if literal_text(n).is_some_and(|text| prints_errno(text, false)) {
            return true;
        }
        stack.extend(clang::children(n));
    }
    false
}

/// The function a call names (`f(..)`, `(f)(..)`).
fn callee(call: &[Value]) -> Option<&str> {
    let mut e = call.first()?;
    for _ in 0..uses::MAX_EXPR_NODES {
        if !matches!(clang::kind(e), "ParenExpr" | "ImplicitCastExpr") {
            break;
        }
        e = clang::children(e).first()?;
    }
    e.get("referencedDecl")
        .filter(|t| clang::kind(t) == "FunctionDecl")
        .and_then(|t| t.get("name"))
        .and_then(Value::as_str)
}

/// Functions whose result changes from run to run or with the locale.
pub const NONDETERMINISTIC_FUNCTIONS: &[&str] = &[
    "time",
    "clock",
    "clock_gettime",
    "gettimeofday",
    "timespec_get",
    "difftime",
    "mktime",
    "localtime",
    "gmtime",
    "localtime_r",
    "gmtime_r",
    "strftime",
    "asctime",
    "ctime",
    "rand",
    "srand",
    "rand_r",
    "random",
    "srandom",
    "drand48",
    "erand48",
    "lrand48",
    "mrand48",
    "srand48",
    "arc4random",
    "getrandom",
    "setlocale",
    "localeconv",
    "nl_langinfo",
];

/// Non-local jumps and signals.
pub const DYNAMIC_FUNCTIONS: &[&str] = &[
    "setjmp",
    "_setjmp",
    "sigsetjmp",
    "__sigsetjmp",
    "longjmp",
    "_longjmp",
    "siglongjmp",
    "signal",
    "raise",
    "sigaction",
    "sigprocmask",
    "alarm",
    "pause",
    "kill",
    "dlopen",
    "dlsym",
];

/// The standard streams, which C code names as variables.
const STREAMS: &[&str] = &["stdin", "stdout", "stderr"];

#[allow(clippy::too_many_arguments)]
fn function(
    node: &Value,
    place: Place,
    text: &str,
    starts: &[usize],
    globals: &BTreeMap<&str, (&str, bool)>,
    project: &Project,
    own_bool: OwnBool,
    c_files: &[String],
) -> CFunction {
    let span = clang::byte_range(node).filter(|&(s, e)| e <= text.len() && s < e);
    // A definition a macro writes has its range in the expansion: the
    // bytes there are the macro's name, not the definition.
    let span = span.filter(|&(s, _)| {
        node.get("range")
            .and_then(|r| r.get("begin"))
            .is_some_and(|b| b.get("expansionLoc").is_none() && b.get("spellingLoc").is_none())
            && text.is_char_boundary(s)
    });
    let name_at = node
        .get("loc")
        .and_then(|loc| plain_offset(loc, text, &place.name));
    let (line, end_line) = match span {
        Some((s, e)) => (line_of(starts, s), line_of(starts, e.saturating_sub(1))),
        None => {
            let at = node
                .get("loc")
                .and_then(|l| l.get("offset"))
                .and_then(Value::as_u64)
                .and_then(|o| usize::try_from(o).ok())
                .unwrap_or(0);
            (line_of(starts, at), line_of(starts, at))
        }
    };
    let returns = type_text(node)
        .split_once('(')
        .map_or("", |(ret, _)| ret)
        .trim()
        .to_string();
    let mut params = Vec::new();
    let mut shapes = Vec::new();
    let mut locals: BTreeSet<&str> = BTreeSet::new();
    for child in clang::children(node) {
        if clang::kind(child) == "ParmVarDecl" {
            let plain = plain_type(child);
            params.push(CParamFacts {
                name: clang::name(child).unwrap_or("").to_string(),
                c_type: type_text(child).to_string(),
                writable: uses::writable(plain),
                ..CParamFacts::default()
            });
            shapes.push(uses::Param {
                id: node_id(child).unwrap_or(""),
                pointer: is_pointer_type(plain),
                pointee: uses::pointee(plain),
            });
            if let Some(id) = node_id(child) {
                locals.insert(id);
            }
        }
    }
    let mut f = CFunction {
        id: place.id,
        module: place.module,
        file: place.file.clone(),
        name: place.name,
        line,
        end_line,
        lines: end_line.saturating_sub(line) + 1,
        span,
        name_at,
        storage: storage(node),
        is_inline: node.get("inline").and_then(Value::as_bool) == Some(true),
        variadic: node.get("variadic").and_then(Value::as_bool) == Some(true),
        returns,
        params,
        calls: Vec::new(),
        std_calls: BTreeSet::new(),
        globals: BTreeSet::new(),
        constants: BTreeSet::new(),
        statics: BTreeSet::new(),
        file_type: mentions_file(plain_type(node)) || mentions_file(type_text(node)),
        errno_format: false,
        safety: SafetyCounts::default(),
        loop_depth: 0,
        length_if: Vec::new(),
    };
    let mut calls: BTreeSet<String> = BTreeSet::new();
    let mut statics: BTreeSet<&str> = BTreeSet::new();
    let mut param_uses = Uses::new(project, own_bool.max(uses::own_bool(node)));
    // (node, loop depth, what a literal here is handed to: the call it is
    // an argument of; for a function of `OTHER_FORMATS` or `PLAIN_TEXT`
    // through parentheses, casts and `?:` only)
    let mut stack: Vec<(&Value, u32, Taker)> = clang::children(node)
        .iter()
        .filter(|c| clang::kind(c) == "CompoundStmt")
        .map(|c| (c, 0, Taker::Unseen))
        .collect();
    while let Some((n, depth, handed)) = stack.pop() {
        param_uses.visit(n);
        let kind = clang::kind(n);
        if mentions_file(plain_type(n)) {
            f.file_type = true;
        }
        let opcode = n.get("opcode").and_then(Value::as_str).unwrap_or("");
        let children = clang::children(n);
        match kind {
            "VarDecl" => {
                let id = node_id(n).unwrap_or("");
                match n.get("storageClass").and_then(Value::as_str) {
                    Some("static") | Some("extern") => {
                        if !const_object(type_text(n)) {
                            f.statics.insert(clang::name(n).unwrap_or("").to_string());
                        }
                        statics.insert(id);
                    }
                    _ => {
                        locals.insert(id);
                    }
                }
            }
            "DeclRefExpr" => {
                if let Some(target) = n.get("referencedDecl") {
                    let target_kind = target.get("kind").and_then(Value::as_str).unwrap_or("");
                    let target_id = target.get("id").and_then(Value::as_str).unwrap_or("");
                    let target_name = target.get("name").and_then(Value::as_str).unwrap_or("");
                    match target_kind {
                        "FunctionDecl" => match resolve(target_name, &place.file, &project.defined)
                        {
                            Some(file) => {
                                calls
                                    .insert(format!("{}:{target_name}", module_of(&file, c_files)));
                            }
                            None => {
                                // Each place a copying or allocating
                                // function is named counts.
                                if BUFFER_COPIES.contains(&target_name)
                                    || target_name.starts_with("__builtin___mem")
                                {
                                    f.safety.buffer_copies += 1;
                                } else if MEMORY.contains(&target_name) {
                                    f.safety.memory += 1;
                                }
                                f.std_calls.insert(target_name.to_string());
                            }
                        },
                        "VarDecl"
                            if !locals.contains(target_id) && !statics.contains(target_id) =>
                        {
                            match globals.get(target_id) {
                                Some((name, true)) => {
                                    f.globals.insert((name.to_string(), "project".into()));
                                }
                                Some((name, false)) => {
                                    f.constants.insert(name.to_string());
                                }
                                None => {
                                    if STREAMS.contains(&target_name) {
                                        f.file_type = true;
                                    }
                                    f.globals.insert((target_name.to_string(), "system".into()));
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }
            "BinaryOperator" if matches!(opcode, "+" | "-") => {
                if children.iter().any(|c| is_pointer_type(plain_type(c))) {
                    f.safety.pointer_arith += 1;
                }
            }
            "CompoundAssignOperator" if matches!(opcode, "+=" | "-=") => {
                if children
                    .first()
                    .is_some_and(|c| is_pointer_type(plain_type(c)))
                {
                    f.safety.pointer_arith += 1;
                }
            }
            "UnaryOperator" => {
                let operand = children.first().map_or("", |c| plain_type(c));
                if matches!(opcode, "++" | "--") && is_pointer_type(plain_type(n)) {
                    f.safety.pointer_arith += 1;
                } else if opcode == "*" && is_pointer_type(operand) {
                    f.safety.pointer_access += 1;
                }
            }
            "ArraySubscriptExpr" => {
                let decayed = children.first().is_some_and(|base| {
                    clang::kind(base) == "ImplicitCastExpr"
                        && base.get("castKind").and_then(Value::as_str)
                            == Some("ArrayToPointerDecay")
                });
                if !decayed {
                    f.safety.pointer_access += 1;
                }
            }
            "MemberExpr" if n.get("isArrow").and_then(Value::as_bool) == Some(true) => {
                f.safety.pointer_access += 1;
            }
            "StringLiteral"
                if handed != Taker::Other
                    && literal_text(n)
                        .is_some_and(|text| prints_errno(text, handed == Taker::Printf)) =>
            {
                f.errno_format = true;
            }
            _ => {}
        }
        let inner = if matches!(kind, "ForStmt" | "WhileStmt" | "DoStmt") {
            depth + 1
        } else {
            depth
        };
        f.loop_depth = f.loop_depth.max(inner);
        let handed = match kind {
            "CallExpr" => taker(children, &project.defined),
            "ParenExpr" | "ImplicitCastExpr" | "CStyleCastExpr" | "ConditionalOperator" => handed,
            // Anywhere else in an argument (`"%Y-%m-%d" + 0`, `f ?: ".."`,
            // a statement expression) it may still be what is printed.
            _ if handed == Taker::Printf => handed,
            _ => Taker::Unseen,
        };
        for child in children.iter().rev() {
            stack.push((child, inner, handed));
        }
    }
    f.calls = calls.into_iter().collect();
    let found = param_uses.finish(&shapes);
    for (i, u) in found.into_iter().enumerate() {
        let Some(p) = f.params.get_mut(i) else {
            break;
        };
        p.string = u.string;
        p.reads_through = u.reads_through;
        p.length = u.length.shown;
        p.length_in_items = u.length.shown;
        p.length_together = u.together.shown;
        for (together, length) in [(false, u.length), (true, u.together)] {
            for via in length.from {
                let Some(file) = resolve(&via.callee, &f.file, &project.defined) else {
                    continue;
                };
                f.length_if.push(LengthIf {
                    waits: Evidence { param: i, together },
                    callee: format!("{}:{}", module_of(&file, c_files), via.callee),
                    on: Evidence {
                        param: via.at,
                        together: via.together,
                    },
                });
            }
        }
    }
    f
}

/// Where a called project function is defined: a `static` one in the
/// caller's file first, then the one with outside linkage, then any.
fn resolve(name: &str, caller_file: &str, defined: &Defined) -> Option<String> {
    let found = defined.get(name)?;
    found
        .iter()
        .find(|(file, is_static)| *is_static && file == caller_file)
        .or_else(|| found.iter().find(|(_, is_static)| !is_static))
        .or_else(|| found.first())
        .map(|(file, _)| file.clone())
}

fn is_pointer_type(ty: &str) -> bool {
    ty.contains('*')
}

/// `FILE`, `FILE *`, `const FILE *` (the word, not `PROFILE`).
fn mentions_file(ty: &str) -> bool {
    ty.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .any(|w| w == "FILE" || w == "_IO_FILE")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn constant_objects_are_const_at_every_level() {
        for ty in [
            "const int",
            "const unsigned char[256]",
            "const char *const[3]",
            "const struct entry",
        ] {
            assert!(const_object(ty), "{ty}");
        }
        for ty in [
            "int",
            "const char *[3]",
            "char *const",
            "struct config",
            "unsigned char[4]",
            "int *",
        ] {
            assert!(!const_object(ty), "{ty}");
        }
    }

    #[test]
    fn a_format_prints_errno_at_a_percent_m() {
        for literal in [
            r#""%m""#,
            r#""root: %m\n""#,
            r#""%s: %m""#,
            r#""%-20m|""#,
            r#""%#m""#,
            r#""%5.3m""#,
            r#""%*m""#,
            r#""%1$m""#,
            r#""%lm""#,
            r#""%Zm""#,
            r#""%w8m""#,
            r#""%-20wf64m|""#,
            r#""%Z%m""#,
            r#""%w8%m""#,
            r#""100%%%m""#,
            r#""100% m""#,
            r#"L"wide: %m""#,
            // No date format: a month beside a day or an hour only, a
            // `Y` after a percent sign or a conversion, two passes.
            r#""%m/%d""#,
            r#""%H: %m""#,
            r#""5%%YoY: %m""#,
            r#""%EY %m""#,
            r#""%Y-%m-%d %%m""#,
            r#""%y%m%d %%s""#,
            // A percent sign in a sentence.
            r#""100% yield: %m\n""#,
            r#""swap at 100% Memory: %m""#,
            r#""5%.Yet: %m""#,
            r#""5%'Y: %m""#,
            r#""%*M %m""#,
            r#""(%ttyle) %m""#,
        ] {
            assert!(prints_errno(literal, false), "{literal}");
            assert!(prints_errno(literal, true), "{literal}");
        }
        for literal in [
            r#""""#,
            r#""m""#,
            r#""%""#,
            r#""%%m""#,
            r#""100%%m\n""#,
            r#""%d%% m""#,
            r#""%d m""#,
            r#""%s: %zu items, %5.1f%% more""#,
            r#""%lu ms""#,
            r#""%\nm""#,
            r#""%Zu m""#,
            r#""%w8d m""#,
            r#""%wm""#,
            r#""%wfm""#,
            r#""%w8 m""#,
            r#""%w""#,
        ] {
            assert!(!prints_errno(literal, false), "{literal}");
            assert!(!prints_errno(literal, true), "{literal}");
        }
        // A month beside a year or a minute: a date format, unless it is
        // handed straight to what prints formats.
        for literal in [
            r#""%Y-%m-%d""#,
            r#""%d/%m/%y""#,
            r#""%m-%d %H:%M""#,
            r#""%m%Y""#,
            r#""%-m/%-d/%Y""#,
            r#""%m %-y""#,
            r#""%m/%04Y""#,
            r#""%m %+4Y""#,
            r#""%m %#M""#,
        ] {
            assert!(!prints_errno(literal, false), "{literal}");
            assert!(prints_errno(literal, true), "{literal}");
        }
        assert!(!prints_errno(r#""%Y""#, true));
    }

    #[test]
    fn only_a_list_behind_the_star_is_a_fixed_one() {
        for ty in [
            "int (*)(const char *)",
            "size_t (*)(char *, size_t, const char *, const struct tm *)",
            "void (*(*)(int, void (*)(int)))(int)",
            "int (*)(void)",
        ] {
            assert!(fixed_arguments(ty), "{ty}");
        }
        for ty in [
            "int (*)(const char *, ...)",
            "int (*)()",
            "void (*)(const char *, va_list)",
            "printer *",
            "typeof (printf) *",
            "typeof (printer) *",
            // The list is that of a cast inside the `typeof`.
            "typeof (*((struct ops *(*)(int))pick)(1)->log) *",
            "int (*)(typeof (printf) *, const char *)",
        ] {
            assert!(!fixed_arguments(ty), "{ty}");
        }
    }

    #[test]
    fn file_is_a_whole_word() {
        assert!(mentions_file("FILE *"));
        assert!(mentions_file("const FILE *"));
        assert!(mentions_file("struct _IO_FILE *"));
        assert!(!mentions_file("PROFILE"));
        assert!(!mentions_file("int"));
    }

    #[test]
    fn points_count_each_kind_up_to_its_cap() {
        use crate::partial::suggest::SAFETY_CAP;
        let s = SafetyCounts {
            pointer_arith: 2,
            pointer_access: 30,
            buffer_copies: 1,
            memory: 2,
        };
        assert_eq!(s.points(), 3 + 6 + 4 + SAFETY_CAP);
    }
}
