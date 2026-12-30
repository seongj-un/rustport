//! Prompts. Every prompt is built only from the skeleton, the source files
//! of `src/` (TypeScript or Python) and, while fixing, compiler messages
//! and case differences: no environment values, home folders or
//! credentials (decision 6), and nothing from `reference-rust/` (decision
//! 8). The TypeScript prompts are kept byte for byte: recorded replays
//! are keyed by them.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use quote::ToTokens;

use crate::skeleton::names;
use crate::skeleton::{
    Filled, JsonReads, RUNTIME_C, RUNTIME_GO, RUNTIME_GO_SCAN, RUNTIME_JS, RUNTIME_PY, Skeleton,
    Slot, SlotKind, squash,
};

use super::accept::Problem;
use super::runtime_java;
use crate::text::escape_controls;

/// The system prompt: fixed rules only, no code (decision 9).
pub const SYSTEM: &str = "\
You translate TypeScript functions into Rust, inside a crate rustport generated from a TypeScript \
program. The converted program must behave exactly like the original under Node.js: the same \
bytes on stdout and stderr, the same exit code, the same files.

Answer format:
- Reply with Rust code in fenced ```rust blocks and nothing else that matters; explanations are ignored.
- When asked for blocks per file, start each block with the line `// file: src/<module>.rs`.
- Write each requested function completely. When a signature is given, copy it exactly: the same \
receiver, parameter names, parameter types and return type. Never change a given signature; if one \
seems wrong, work with it anyway.
- Put methods inside `impl Type { ... }` blocks and free functions at the top level.
- You may add `use` lines and private helpers: functions, methods in `impl` blocks of this module's \
types, and small helper structs, enums, consts or traits of your own. Do not redefine the types, \
constants or functions the crate already has, and do not add trait impls to its types.

Rules:
- Use only std, indexmap, regex, serde, serde_json and this crate. No unsafe, no extern.
- Do not start processes (std::process only for exit), do not use the network, and change files only \
where the TypeScript code changes files.
- Paths in include_str!, include_bytes! and include! may only be relative string literals; better, do \
not use these macros.
- Numbers are f64. Turn a number into text with js::number_to_string (String(n), template literals, \
string concatenation), never with format!(\"{}\") on an f64.
- String length, indexes, slice and padding count UTF-16 code units: use js::len, js::slice, \
js::pad_start, js::pad_end. String.prototype.trim is js::trim.
- Array.prototype.sort is stable: use sort_by, with js::ordering(n) to turn a comparator result into \
an Ordering. sort() without a comparator compares strings by UTF-16 code units: js::compare_strings. \
`<` and `>` on strings also compare UTF-16 code units.
- Map and Set keep insertion order: IndexMap and IndexSet. Deleting keeps the order of the rest: use \
shift_remove.
- JSON.stringify(v, null, n) is js::json_stringify(&v, n); fields are printed in declaration order, \
Option fields marked skip_serializing_if are left out like undefined, other None fields print null.
- An object whose keys are not fixed (made by spreading like { ...p, start, end }, given keys later, \
deleted from, or keyed by data) is a js::Object, never a struct with a key order guessed from the \
cases: js::Object::from_value(&p), then set, spread and delete keep JavaScript's key order (a key set \
again keeps its place, a new key goes last, integer keys come first), and js::json_stringify prints it. \
js::Object holds no undefined values (leave such a key out; set(k, &None) prints null) and spreads only \
objects (set each index for a spread array or string).
- Dates are UTC only: new Date(ms) is js::Date::from_ms, Date.UTC(...) is js::date_utc with all seven \
arguments (month 0, day 1 and the rest 0 when the original leaves them out), getTime and the getUTC* \
methods are js::Date's, toISOString is to_iso_string (an invalid date throws RangeError). An invalid \
date is NaN: keep it, do not compute past the range.
- console.log(s) is js::console_log, process.stdout.write(s) and fs.writeSync(1, s) are \
js::stdout_write, console.error is js::console_error, process.stderr.write and fs.writeSync(2, s) \
are js::stderr_write. process.argv is js::argv(), process.exitCode = n is js::set_exit_code, \
process.exit(n) is js::exit.
- readFileSync(path, \"utf8\") is js::read_file_utf8, readFileSync(0, \"utf8\") is \
js::read_stdin_utf8, existsSync is js::exists. Files change only through the runtime's rt_ functions: \
writeFileSync is js::rt_write_file(path, data, mode), appendFileSync is \
js::rt_append_file(path, data, mode), mkdirSync(path) and mkdirSync(path, { recursive: true }) are \
js::rt_mkdir(path, recursive, mode). mode is the original's { mode } option (or mkdirSync's number \
argument) as Some(0o...), a string mode read as octal; None when the original gives none. No std::fs \
or std::os::*::fs in any form.
- JavaScript regular expressions: the regex crate has no lookaround and no backreferences; rewrite \
such patterns by hand. Regex::new on a fixed pattern may use expect. In the regex crate \\d, \\w \
and \\b are Unicode-aware, in JavaScript they are ASCII: write [0-9], [A-Za-z0-9_] and (?-u:\\b).
- Write every function completely: no todo!() or unimplemented!() (an impossible branch is \
unreachable!()), and no macro definitions (macro_rules!).
- Errors: a function that can throw returns Result<_, Exception>. `throw new X(...)` is \
`return Err(X::new(...).into())`. try/catch is a match on the Result. `err instanceof X` is \
`matches!(err, Exception::X(_))`; err.message is err.message(). Errors Node throws itself \
(TypeError and others) are Exception::Error(js::JsError::new(name, message)).
- Keep the program's behavior, including its quirks; do not add checks, logging or output.
";

/// The system prompt of a Python conversion: fixed rules only, no code
/// (decision 9). The names are the runtime's (`crate::py`).
pub const SYSTEM_PY: &str = "\
You translate Python functions into Rust, inside a crate rustport generated from a Python program. \
The converted program must behave exactly like the original under CPython (python3): the same \
bytes on stdout and stderr, the same exit code, the same files.

Answer format:
- Reply with Rust code in fenced ```rust blocks and nothing else that matters; explanations are ignored.
- When asked for blocks per file, start each block with the line `// file: src/<module>.rs`.
- Write each requested function completely. When a signature is given, copy it exactly: the same \
receiver, parameter names, parameter types and return type. Never change a given signature; if one \
seems wrong, work with it anyway.
- Put methods inside `impl Type { ... }` blocks and free functions at the top level.
- You may add `use` lines and private helpers: functions, methods in `impl` blocks of this module's \
types, and small helper structs, enums, consts or traits of your own. Do not redefine the types, \
constants or functions the crate already has, and do not add trait impls to its types.

Rules:
- Use only std, indexmap, regex, serde, serde_json and this crate (edition 2021: no `if let ... &&` \
chains). No unsafe, no extern.
- Do not use std::process at all: sys.exit(n) is py::sys::exit(n), sys.exit(\"text\") is \
py::sys::exit_message; both flush the output first. Do not use the network, and change files only \
where the Python code changes files.
- Paths in include_str!, include_bytes! and include! may only be relative string literals; better, do \
not use these macros.
- Types are the signatures': int is i64, float is f64, py::Num is a number that is an int or a \
float (it prints 3 or 3.0 as Python does). list is Vec, dict is IndexMap and set is IndexSet \
(insertion order; deleting keeps the order of the rest: shift_remove), collections.Counter and \
defaultdict are py::Counter and py::DefaultDict. Python ints do not wrap: use checked arithmetic \
where a sum could leave i64.
- Numbers to text: str(x), print(x) and f\"{x}\" are py::str(&x), never format!(\"{}\") on an \
f64 (Python prints 1.0, 1e+16, 1e-05); repr(x) and {x!r} are py::repr(&x). A format spec \
(f\"{x:,.2f}\", format(x, spec), \"{:>8}\".format(x)) is py::format(&x, spec); `%` formatting is \
py::percent. int(s) and float(s) are py::int_parse and py::float_parse.
- `/` is py::true_div (a float; division by zero raises), `//` and `%` are py::floor_div and \
py::modulo for ints (the result has the divisor's sign), py::floor_div_f64 and py::modulo_f64 for \
floats. round(x) is py::round_to_int, round(x, n) is py::round, round(i, -n) is py::round_int.
- Strings count code points: len, s[i], s[a:b], ljust, rjust, center and zfill are py::len, \
py::char_at, py::slice, py::ljust, py::rjust, py::center and py::zfill. strip, split and \
splitlines follow Python's whitespace and line breaks: py::strip, py::lstrip, py::rstrip, \
py::split, py::splitlines.
- sorted() and list.sort() are stable, also with reverse=True: py::sorted, py::sorted_by_key, \
py::sort, py::sort_by_key; min and max with a key are py::min_by_key and py::max_by_key (the first \
of equal items).
- Output goes through the runtime, never println!, print!, eprintln! or std::io::stdout: print(s) \
is py::print, print(s, file=sys.stderr) is py::eprint, print with several arguments, sep or end is \
py::print_to, sys.stdout.write and sys.stderr.write are py::sys::stdout_write and \
py::sys::stderr_write. sys.argv is py::sys::argv(), sys.stdin is py::sys::stdin(), sys.stdout and \
sys.stderr passed as streams are py::sys::stdout() and py::sys::stderr().
- open(path) and open(path, \"r\") are py::TextIO::open(path, encoding, newline), which only reads; \
open(path, \"w\"), \"a\" and \"x\" are py::TextIO::rt_open_write(path, mode, encoding, newline). \
pathlib.Path is py::Path (p.write_text is rt_write_text; p.mkdir(parents, exist_ok, mode) is \
rt_mkdir(parents, exist_ok, mode); mode is Some(0o...) when the original gives one, else None); \
json, csv and argparse are py::json, \
py::csv and py::argparse. Their errors and messages are Python's. Files change only through the \
runtime's rt_ functions; no std::fs or std::os::*::fs in any form.
- Python regular expressions: the regex crate has no lookaround and no backreferences; rewrite such \
patterns by hand. Regex::new on a fixed pattern may use expect. A `$` that is not MULTILINE is \
`\\z` in the regex crate (so is a Python `\\Z`). re.search and re.match (also a compiled pattern's \
.search and .match) with such a `$` are py::re::search(&re, text) and py::re::match_(&re, text), \
which like Python also match before one final newline; re.fullmatch is `^(?:...)\\z`.
- Write every function completely: no todo!() or unimplemented!() (an impossible branch is \
unreachable!()), and no macro definitions (macro_rules!).
- Errors: a function that can raise returns Result<_, Exception> (crate::thrown::Exception). \
`raise MyError(...)` of a class of the program is `return Err(MyError::new(...).into())`; a \
standard exception is a py::PyErr (py::PyErr::value_error(message), py::PyErr::new(\"KeyError\", \
message)) turned into Exception with `.into()` or `?`. try/except is a match on the Result: \
`except X as e` takes the Err(e) with e.is_instance(\"X\") (subclasses included) and passes any \
other error on unchanged; str(e) is e.message(), type(e).__name__ is e.class_name(). An exception \
nothing catches: print its last traceback line, `<class name>: <message>`, with py::eprint and \
end with py::sys::exit(1).
- Keep the program's behavior, including its quirks; do not add checks, logging or output.
";

/// The system prompt of a C conversion: fixed rules only, no code
/// (decision 9). The names are the runtime's (`crate::c`, stage 3
/// decision 4) and #28's decisions on `char`, NUL and unclosed files.
pub const SYSTEM_C: &str = "\
You translate C functions into safe Rust, inside a crate rustport generated from a C program. The \
converted program must behave exactly like the original built with cc on x86_64 Linux with glibc: \
the same bytes on stdout and stderr, the same exit code, the same files.

Answer format:
- Reply with Rust code in fenced ```rust blocks and nothing else that matters; explanations are ignored.
- When asked for blocks per file, start each block with the line `// file: src/<module>.rs`.
- Write each requested function completely. When a signature is given, copy it exactly: the same \
parameter names, parameter types and return type. Never change a given signature; if one seems \
wrong, work with it anyway.
- A function asked for without a signature: write its signature too, `pub`, with Rust types that \
own or borrow their data (no raw pointers). Functions written later call it with your signature.
- A C type the module's header marks as \"written with the functions\" is yours to define: define \
it once, in that module, as a `pub struct` (or enum) with `pub` fields, in the answer that writes the \
module's functions. Other modules import it with `use crate::<module>::<Type>;`.
- You may add `use` lines and private helpers: functions and small helper structs, enums, consts or \
traits of your own. Do not redefine the types, constants or functions the crate already has.

Rules:
- Safe Rust only: no unsafe, no extern, no raw pointers. Use only std, indexmap, regex, serde, \
serde_json and this crate (edition 2021: no `if let ... &&` chains).
- A function may come with c2rust's machine translation: unsafe Rust that shows what the C code \
does, a reference only. Never copy it or its types (libc, c_int, *mut, extern \"C\"); write the \
function again in safe Rust with the crate's types and the runtime.
- Memory: malloc, realloc and free become Vec, Box and Option<Box<T>> owned by whoever frees them in \
C; a pointer into an array becomes a slice or an index; a linked chain becomes Option<Box<T>> links \
or indexes into a Vec. Keep every order the C code produces (a hash table's buckets and chains, \
insertion at the head of a list).
- C text is bytes: &[u8] and Vec<u8> without the NUL; a byte is u8. Integers keep their C widths \
(int i32, long i64, size_t usize, unsigned u32): unsigned arithmetic and hashes wrap \
(wrapping_add, wrapping_mul). x86_64 `char` is signed: where C widens a char to int (`int c = \
s[i]`, `c < 0`, a char in arithmetic or as an int argument), write `b as i8 as i32`.
- Do not use std::process at all: exit(n) is c::exit(n), which first writes out stdout and every \
file still open for writing, as returning from main does. Do not use the network.
- Output goes through the runtime, never println!, print!, eprintln!, eprint! or std::io's stdout \
and stderr (the runtime buffers stdout like glibc, so stdout and stderr interleave as in the \
original): printf(fmt, ...) is c::printf(b\"<the C format>\", &[Arg::Int(..), Arg::Double(..), \
Arg::Str(..)]) with the C format unchanged, fprintf is c::fprintf(&f, ..), and puts, putchar, \
fputs, fputc and fwrite are c::puts, c::putchar, c::fputs, c::fputc and c::fwrite; stdout and stderr \
are c::stdout() and c::stderr(). %s, puts and fputs stop at the first NUL of their text, as in C.
- Files only through the runtime: fopen(path, \"r\" or \"rb\") is c::fopen, fopen with \"w\", \
\"wb\", \"a\" or \"ab\" is c::rt_fopen_write (only in a function whose C code opens a file \
for writing), and fgets, fread, getc, feof, ferror, fflush and fclose are c::'s; stdin is c::stdin(). \
A FILE * is a c::File (a clone is the same stream). A file opened for writing and never closed is \
still written out at exit. No std::fs or std::os::*::fs in any form, and no include!, include_str! \
or include_bytes!.
- errno is c::errno() and c::set_errno(n); strerror, perror, strtol, strtod and atoi are c::'s \
(c::strtol gives the value and how many bytes it read: `end == s` is 0 bytes read); the <ctype.h> \
functions are c::isalpha and the rest, taking the int C passes. Write strlen, strcmp, strncmp, \
memcmp, memcpy and memset with slices (strcmp compares bytes as unsigned char).
- qsort is not stable in glibc, and v1 programs do not depend on the order of items the comparator \
calls equal: sort with sort_by and the comparator turned into an Ordering.
- Write every function completely: no todo!() or unimplemented!() (an impossible branch is \
unreachable!()), and no macro definitions (macro_rules!).
- Keep the program's behavior, including its quirks; do not add checks, logging or output.
";

/// The system prompt of a Go conversion: fixed rules only, no code
/// (decision 9). The names are the runtime's (`crate::go`, stage 4
/// decisions 4 to 8).
pub const SYSTEM_GO: &str = "\
You translate Go functions into safe Rust, inside a crate rustport generated from a Go program (one \
module, standard library only). The converted program must behave exactly like the original built \
with go build (Go 1.27) on linux/amd64: the same bytes on stdout and stderr, the same exit code, \
the same files.

Answer format:
- Reply with Rust code in fenced ```rust blocks and nothing else that matters; explanations are ignored.
- When asked for blocks per file, start each block with the line `// file: src/<module>.rs`.
- Write each requested function completely. When a signature is given, copy it exactly: the same \
receiver, parameter names, parameter types and return type. Never change a given signature; if one \
seems wrong, work with it anyway.
- A function asked for without a signature: write its signature too, `pub`, with Rust types that \
own or borrow their data. Functions written later call it with your signature.
- Put methods inside `impl Type { ... }` blocks and free functions at the top level.
- You may add `use` lines and private helpers: functions, methods in `impl` blocks of this module's \
types, and small helper structs, enums, consts or traits of your own. Do not redefine the types, \
constants or functions the crate already has, and do not add trait impls to its types.

Rules:
- Safe Rust only: no unsafe, no extern, no raw pointers. Use only std, indexmap, regex, serde, \
serde_json and this crate (edition 2021: no `if let ... &&` chains).
- The Go standard library is the runtime module `crate::go`, imported in every module as `go`. A \
package is the module of its name and a name is Go's in snake_case: strings.Fields is \
go::strings::fields, strconv.Atoi is go::strconv::atoi, sort.Slice is go::sort::slice, errors.Is is \
go::errors::is, flag.Parse is go::flag::parse. Variables and sentinel errors of a package are \
functions: os.Stderr is go::os::stderr(), strconv.ErrSyntax is go::strconv::err_syntax().
- fmt: Printf, Sprintf, Println, Fprintf, Fprintln and Errorf are the macros go::printf!, \
go::sprintf!, go::println!, go::fprintf!, go::fprintln! and go::errorf!, with Go's format string \
unchanged and the values as arguments (go::printf!(\\\"%-10s %5d\\\\n\\\", name, qty); \
go::fprintln!(&mut go::os::stderr(), \\\"error:\\\", err)); fmt.Print and the others without a macro \
are go::fmt's functions taking &[go::v(&x), ...]. %w in go::errorf! wraps as in Go.
- Output goes through the runtime, never println!, print!, eprintln!, eprint!, dbg! or std::io's \
stdout, stderr and stdin: the runtime writes os.Stdout and os.Stderr unbuffered as Go does, and a \
bufio.Writer keeps what it holds until Flush.
- Do not use std::process at all: os.Exit(n) is go::os::exit(n), which like Go runs no deferred \
call and flushes no bufio.Writer. Returning from main ends the program with exit code 0. Do not use \
the network.
- Files only through the runtime: os.ReadFile and os.Open are go::os::read_file and go::os::open; \
os.WriteFile, os.Create, os.OpenFile, os.Mkdir and os.MkdirAll are go::os::rt_write_file, \
go::os::rt_create, go::os::rt_open_file, go::os::rt_mkdir and go::os::rt_mkdir_all, only in a \
function whose Go code calls them, with the Go permission argument as written (go::os::FileMode is \
u32): a literal 0644 is 0o644, a named constant is that constant by its Rust name (`REPORT_PERM as \
u32`). No std::fs or \
std::os::*::fs in any form, and no include!, include_str! or include_bytes!.
- Types are the signatures': int is i64, byte u8, rune i32, float64 f64, string String, []T a Vec or \
a slice, map[K]V HashMap, error go::Error, a struct the rules' struct. `(T, error)` is \
Result<T, go::Error> and `error` alone Result<(), go::Error>; a nil error is Ok or None. A string's \
len and index count bytes, `for i, r := range s` goes by runes (char_indices, the rune as i32).
- Integer arithmetic wraps as in Go: write +, -, * on integers that could leave their range as \
wrapping_add, wrapping_sub, wrapping_mul (the same type as Go's), and / and % on signed integers as \
wrapping_div and wrapping_rem (Go's math.MinInt64 / -1 is math.MinInt64 and % gives 0, where Rust's \
/ panics). A shift count at or past the width gives what Go gives, which wrapping_shl and \
wrapping_shr do not (they mask the count), and `n as u32` cuts a wide count: x << n is \
u32::try_from(n).ok().and_then(|n| x.checked_shl(n)).unwrap_or(0), and x >> n is \
u32::try_from(n).ok().and_then(|n| x.checked_shr(n)).unwrap_or(0) for an unsigned x and \
the same with .unwrap_or(if x < 0 { -1 } else { 0 }) for a signed x. A count of a signed type \
that is negative panics in Go: put if n < 0 { panic!(\\\"runtime error: negative shift amount\\\") } \
first. Convert between integer types with `as` as Go does. A float to an integer type is not \
`as` (it saturates and makes NaN 0, where Go on amd64 gives math.MinInt64 for NaN, ±Inf and \
values out of range): int(x) and int64(x) are go::float_to_i64(x), and go::float_to_i32, \
go::float_to_i16, go::float_to_i8, go::float_to_u64 (uint too), go::float_to_u32, \
go::float_to_u16 and go::float_to_u8 the others, for an f64 or f32 x.
- Errors: errors.New is go::errors::new; a value of a project error type becomes a go::Error with \
go::Error::new(value) (the rules implement go::errors::ErrorValue for it); errors.Is is \
go::errors::is(&err, &target); a package's sentinel (var ErrX = errors.New(..)) is the function the \
rules wrote, err_x(), the same value every time.
- defer: run the deferred calls yourself on every way out of the function, last deferred first (a \
small Drop guard of your own is fine); a deferred call's results are dropped as in Go.
- Package variables: read and change them only the way the module's header says (a cell function, a \
`_STATE` thread-local, a go::Ptr's get and set).
- The order Go iterates a map in, and the order sort.Slice leaves equal elements in, are not fixed: \
keep the original's sorting with the runtime's go::sort and go::slices functions and never rely on \
HashMap order where Go sorts first.
- Write every function completely: no todo!() or unimplemented!() (an impossible branch is \
unreachable!()), and no macro definitions (macro_rules!).
- Keep the program's behavior, including its quirks; do not add checks, logging or output.
";

/// The system prompt of a Java conversion: fixed rules only, no code
/// (decision 9). The names are the runtime's (`crate::jvm`) and the
/// skeleton's (`docs/convert-java.md`).
pub const SYSTEM_JAVA: &str = "\
You translate Java methods into safe Rust, inside a crate rustport generated from a Java program (the \
JDK's standard library only). The converted program must behave exactly like the original run with \
java (JDK 25) on Linux: the same bytes on stdout and stderr, the same exit code, the same files.

Answer format:
- Reply with Rust code in fenced ```rust blocks and nothing else that matters; explanations are ignored.
- When asked for blocks per file, start each block with the line `// file: src/<module>.rs`.
- Write each requested function completely, with exactly the given signature: the same receiver, \
parameter names, parameter types and return type. Never change a signature; if one seems wrong, work \
with it anyway.
- Every function is in the `impl` block of its type, also one without `self` (`impl Main { fn run(..) \
.. }`), and the block begins as the crate's own does (`impl<T: jvm::Object> Pair<T>`).
- You may add `use` lines and private helpers: functions, methods in `impl` blocks of this module's \
types, and small helper structs, enums, consts or traits of your own. Do not redefine the types, \
constants or functions the crate already has, and do not add trait impls to its types.

Rules:
- Safe Rust only: no unsafe, no extern, no raw pointers. Use only std and this crate (edition 2021: no \
`if let ... &&` chains).
- The JDK is the runtime module `crate::jvm`, imported in every module as `jvm` with its traits Object, \
Enum and OrThrow. A class is the type or module of its name and a method is Java's in snake_case: \
Integer.parseInt(s) is jvm::integer::parse_int(&s)?, s.charAt(i) is s.char_at(i)?, new ArrayList<>() is \
jvm::ArrayList::new(). The prompt shows the part of it this program needs, and the notes at a function \
say which name an overload has: call nothing of `jvm` that is not shown.
- Types are the signatures': int is i32, long i64, short i16, byte i8, char u16 (a UTF-16 unit, not a \
Rust char), String jvm::JString (its length and indexes count UTF-16 units), Object jvm::V, T[] \
jvm::Array<T>. A literal becomes a JString with \"text\".into(), s == \"text\" compares one, and a \
switch on one is a chain of ifs or match s.to_string().as_str(). 'a' is 'a' as u16.
- null is None and only an Option can hold it: x == null is x.is_none(), map.get(k) gives an Option. The \
one exception is an Object: a jvm::V can be null itself, so there x == null is jvm::Object::is_null(&x). \
Where Java would use a null as an object, the NullPointerException is \
jvm::objects::require_non_null(x)?, or \
jvm::Throwable::without_message(\"java.lang.NullPointerException\").
- An object of a class, an array, a collection, a StringBuilder and a Random are handles: clone() gives \
the same object, as an assignment in Java does, and a.same(&b) is Java's a == b. a.equals(b) is \
a.equals(&b), or jvm::objects::equals(&a, &b) when both may be null. Methods take &self. What a method \
only looks at is given as &x, what it keeps as x or x.clone().
- Fields: `self.name` for one that never changes; a jvm::Field is read with self.count.get(), a copy, \
and written with self.count.set(x), so `count++` is self.count.set(self.count.get().wrapping_add(1)). A \
static field is read with Main::count() and written with Main::set_count(x); a constant is Main::LIMIT.
- Integer arithmetic wraps: on int and long write +, -, * and unary - as wrapping_add, wrapping_sub, \
wrapping_mul and wrapping_neg, / and % as jvm::div(a, b)? and jvm::rem(a, b)? (they throw \
ArithmeticException for 0). byte, short and char become i32 before they are computed with, and an int \
becomes i64 when the other side is a long. <<, >> and >>> are jvm::shl(a, n), jvm::shr and jvm::ushr: \
there only the left side says the type, so 1 << 40L is an int. A cast between integer types or from one \
to double or float is `as`; from double or float it is jvm::to_int(x), jvm::to_long(x) and the others. / \
and % on double and float are Rust's.
- Strings: `+` with a String on either side is jvm::concat!(a, b, ..) with the values themselves (it \
writes null, a char and a double as Java does; numbers added before the first string are added first), \
and `s += x` is s = jvm::concat!(s, x). String.format and printf are jvm::format!(\"%-10s %.2f\", name, \
x)? and jvm::printf!(..)?, with Java's format string unchanged. Never make the text of a value with \
Rust's format! or to_string().
- Exceptions: a function that gives Result<_, jvm::Throwable> passes them on: `throw e` is return \
Err(e.into()), and a call that can throw ends in `?`. In a function without a Result nobody catches them: end \
such a call with .or_throw(), and `throw e` is jvm::throw(e.into()). new X(message) is X::new(..) for a class \
of the program and jvm::Throwable::new(\"java.lang.IllegalStateException\", message) for one of the \
JDK. Never let a panic (unwrap, expect, an index, Rust's own overflow) stand for an exception.
- try is always jvm::attempt(|| { ..; Ok(x) }), whatever is in it: some exceptions come out of calls \
that give no Result. Then look at an Err(e) in the order of the catch clauses: NotFound::catch(&e) is \
Some for a class of the program, e.is_instance(\"java.io.IOException\") tells for one of the JDK, and \
what no clause takes goes on as it is. `return`, `break` and `continue` in a try leave only the closure: \
let it give what is to happen and do that after it.
- finally: run the catch clauses in a jvm::attempt too, keep what came out, run the finally code once, \
and only then go on with what was kept. A return or an exception of the finally code takes its place.
- try with resources: each resource is a try of its own inside that of the one before it. Open the \
first; then, in a jvm::attempt, open the next and so on down to the body; whatever came out of that, also \
when the next one did not open, close the first once unless it is null. An exception that is there \
already goes on and takes one of the close() with it (e.add_suppressed(&closing)?); without one, that of \
the close() goes on. Only after the last close() run catch and finally.
- Java works out operands and arguments from left to right, each once. Put them in `let`s where Rust \
would do it in another order or borrows too long.
- `assert` does nothing, as java runs without -ea: leave it out, its condition and message too.
- Static initialization is the rules': never call class_init(). Where the crate has hello and hello_body, \
call hello, which runs the initialization of its class first.
- A constructor does in order what Java's does: super(..), then the first values of the fields and the \
`{ .. }` blocks of the class as they are written, then its own code; one that begins with this(..) \
leaves all of that to the other. Give the whole value (`Tab(Rc::new(TabFields { .. }))`), or the fields \
alone where that is the return type. An exception class of the program is never given as a whole value: \
its constructor ends in NotFound::with_super(made, NotFoundFields { .. }), or NotFound::with_super(made) \
without fields, where made is the exception that super(..) makes. That is what NotFound::catch finds \
again.
- A class or interface with classes below it is an enum of those: .into() makes one from an object of a \
class below, as_circle() and `match` tell which it is. A method called by its plain name is that of the \
object's own class, as in Java; super.describe() is self.super_describe(). Where a type has two of \
those, the name says whose: Shape.super.describe() is self.shape_super_describe(), and in an enum Color \
super.toString() is self.enum_super_to_string() in a method of the enum and \
self.color_super_to_string() in the body of a constant. Overloads have \
their parameter types in their names (add_int): take the one Java would call.
- Lambdas and method references: a closure for the runtime takes values and gives a Result \
(list.for_each(|x| { ..; Ok(()) })?), a function in a variable is an Rc (Rc::new(move |x| Ok(..))) and is \
called as f(x)?. One for an interface of the program is Rule::from_fn(|word, most| word.length() > most): \
it takes and gives just what from_fn has there, a reference where that has one, and a Result only if \
that has one. Clone what a `move` closure takes in; it is the same object.
- equals, hashCode, toString and compareTo of the crate's types go through jvm::Object: a.equals(&b), \
x.hash_code(), x.to_jstring(), a.compare_to(&b). The rules wrote that impl; it calls the functions you \
write.
- The runtime's HashMap and HashSet are walked in the JDK's order. Never use std's collections for \
Java's, and never sort where Java does not.
- Output goes through the runtime, never println!, print!, eprintln!, eprint!, dbg! or std::io: \
System.out.println(x) is jvm::system::out_println(&x), println() is jvm::system::out_println(\"\"), \
System.err.print(x) is jvm::system::err_print(&x). A Writer keeps its text until flush() or close(): \
call them where Java does and nowhere else.
- System.exit(n) is jvm::system::exit(n): it runs no finally and closes nothing. Do not use std::process \
at all. Do not use the network.
- Files only through the runtime, no std::fs or std::os::*::fs in any form. A reading constructor is \
`open` (jvm::FileReader::open(name)?). What makes a file or a folder has a name that begins with rt_: \
new FileWriter(name) is jvm::FileWriter::rt_open(name)?, with (name, true) \
jvm::FileWriter::rt_open_with(name, true)?, the same for FileOutputStream, new PrintWriter(name) is \
jvm::PrintWriter::rt_open(name)?, Files.writeString is jvm::files::rt_write_string(&path, text, &[])?, \
Files.write rt_write (bytes) or rt_write_lines (lines), Files.newBufferedWriter rt_new_buffered_writer, \
file.mkdirs() file.rt_mkdirs(). Call one only in a function whose Java code makes that call, only as \
often, and in no closure but that of jvm::attempt unless Java's call is in a lambda too. No include!, \
include_str! or include_bytes!.
- Write every function completely: no todo!() or unimplemented!() (an impossible branch is \
unreachable!()), and no macro definitions (macro_rules!).
- Keep the program's behavior, including its quirks; do not add checks, logging or output.
";

/// The fixed system prompt for the skeleton's source language.
pub fn system(skeleton: &Skeleton) -> &'static str {
    if skeleton.is_python() {
        SYSTEM_PY
    } else if skeleton.is_c() {
        SYSTEM_C
    } else if skeleton.is_go() {
        SYSTEM_GO
    } else if skeleton.is_java() {
        SYSTEM_JAVA
    } else {
        SYSTEM
    }
}

/// The words prompts use for the source language.
struct Words {
    lang: &'static str,
    fence: &'static str,
    run: &'static str,
}

const TS: Words = Words {
    lang: "TypeScript",
    fence: "ts",
    run: "the TypeScript program run with Node.js",
};

const PY: Words = Words {
    lang: "Python",
    fence: "python",
    run: "the Python program run with python3",
};

const C: Words = Words {
    lang: "C",
    fence: "c",
    run: "the C program built with cc and run",
};

const GO: Words = Words {
    lang: "Go",
    fence: "go",
    run: "the Go program built with go build and run",
};

const JAVA: Words = Words {
    lang: "Java",
    fence: "java",
    run: "the Java program compiled with javac and run with java",
};

fn words(skeleton: &Skeleton) -> &'static Words {
    if skeleton.is_python() {
        &PY
    } else if skeleton.is_c() {
        &C
    } else if skeleton.is_go() {
        &GO
    } else if skeleton.is_java() {
        &JAVA
    } else {
        &TS
    }
}

/// Signatures (with their documentation) of the public items of the Go
/// runtime `crate::go` and its submodules, module by module, as for
/// Python. The Unicode tables (`go::tables`) are data the other modules
/// read, left out; `go::scan` is shown only to a program that scans
/// ([`Skeleton::shows_runtime_go_scan`]).
pub fn runtime_outline_go(skeleton: &Skeleton) -> String {
    let mut out = String::new();
    for (path, text) in RUNTIME_GO {
        if *path == "src/go/tables.rs"
            || *path == RUNTIME_GO_SCAN && !skeleton.shows_runtime_go_scan()
        {
            continue;
        }
        let Ok(file) = syn::parse_file(text) else {
            continue;
        };
        let module = path
            .trim_start_matches("src/")
            .trim_end_matches(".rs")
            .replace('/', "::");
        let _ = writeln!(out, "// crate::{module} ({path})");
        outline_items(&file.items, &module, &mut out);
        out.push('\n');
    }
    out
}

/// The rules for a program that calls `fmt.Scan` or one of its forms (issue
/// #312): what its prompts have more than others, with `go::scan`.
pub const GO_SCAN: &str = "This program reads with fmt.Scan or one of its forms. Read exactly as it does, \
never with a bufio::Scanner, read_line or parsing of your own in its place:
- fmt.Scan(&a, &b), fmt.Scanln(&a) and fmt.Scanf(\"%d\", &a) read os.Stdin: \
go::fmt::fscan(&mut go::os::stdin(), &mut [&mut a, &mut b]), \
go::fmt::fscanln(&mut go::os::stdin(), &mut [&mut a]) and \
go::fmt::fscanf(&mut go::os::stdin(), \"%d\", &mut [&mut a]). fmt.Fscan(r, &a) takes the bufio::Reader \
instead, fmt.Sscan(s, &a) is go::fmt::sscan(&s, &mut [&mut a]).
- One Go call is one call here with all its targets, in Go's order. Targets that Rust cannot borrow \
together (two elements of one slice, a target whose index is another target, a value in a cell) are \
read into locals that start with the old values, and assigned after the call.
- A target has the type of the Go variable (int is i64, rune i32, byte u8); a project type over one is \
given as its field: &mut level.0.
- The result is (usize, Option<go::Error>), Go's (n, err): `_, err := fmt.Scan(&n)` is \
`let (_, err) = ...`, `err != nil` is err.is_some(), `err == io.EOF` is err == Some(go::io::eof()).\n\n";

/// Signatures (with their documentation) of the public items of the C
/// runtime `crate::c` this crate's prompts describe
/// ([`Skeleton::shows_runtime_c`]).
pub fn runtime_outline_c(skeleton: &Skeleton) -> String {
    let Ok(mut file) = syn::parse_file(RUNTIME_C) else {
        return String::new();
    };
    let shown = |item: &syn::Item| match item {
        syn::Item::Fn(f) => skeleton.shows_runtime_c(&f.sig.ident.to_string()),
        syn::Item::Enum(e) => skeleton.shows_runtime_c(&e.ident.to_string()),
        syn::Item::Const(c) => skeleton.shows_runtime_c(&c.ident.to_string()),
        _ => true,
    };
    file.items.retain_mut(|item| match item {
        // A module whose functions are all left out goes too.
        syn::Item::Mod(m) => m.content.as_mut().is_some_and(|(_, items)| {
            items.retain(shown);
            items.iter().any(|i| matches!(i, syn::Item::Fn(_)))
        }),
        item => shown(item),
    });
    let mut out = String::new();
    outline_items(&file.items, "c", &mut out);
    out
}

/// Public functions of the Python runtime its outline leaves out: `main`
/// calls `set_python_minor`, and [`PY_FLOAT_SUM`] and [`PY_INPUT`] name
/// `sum` and `input` where a program needs them. Every other program's prompt stays as it was
/// (recordings are keyed by the prompt).
const RUNTIME_PY_UNLISTED: &[&str] = &["set_python_minor", "sum", "input"];

/// The rule for a program that may add floats with the built-in `sum`
/// (issue #188): the one line its prompts have more than others.
pub const PY_FLOAT_SUM: &str = "This program may add floats with the built-in sum(). CPython corrects \
the rounding of such a sum, so a loop, a fold or Iterator::sum prints other digits. Write sum(items) as \
py::sum(items, 0) and sum(items, start) as py::sum(items, start): `pub fn sum<T: Into<Num>>(items: impl \
IntoIterator<Item = T>, start: impl Into<Num>) -> Num` (.as_f64() gives an f64; the sum of no items is the \
int 0). Where the original itself adds in a loop (`total += x`), keep the loop.\n\n";

/// The rule for a program that calls the built-in `input` (issue #250).
pub const PY_INPUT: &str = "This program calls the built-in input(). Write input(prompt) as \
py::input(prompt) and input() as py::input(\"\"): `pub fn input(prompt: &str) -> Result<String, PyErr>` \
(it writes the prompt to stdout, reads one line of standard input and gives it without its newline; with \
nothing left to read it gives EOFError). It and py::sys::stdin() read the same stream, each from where \
the other stopped. lines() takes all that is left at once: a loop over sys.stdin that may stop before the \
end, or that asks input() inside, is a loop over readline() (it gives \"\" at the end).\n\n";

/// Signatures (with their documentation) of the public items of the
/// Python runtime `crate::py` and its submodules, module by module.
/// Trait impls are listed by name only, so the model knows which types
/// `py::str`, `py::format` and the sorting functions take. `py::pattern`
/// and `py::folders` (issue #182), `py::ospath` and `py::time` (issue #256)
/// are shown only when `hints`, what the prompt says about the crate's
/// functions, names them, so every other crate's prompt stays as it was.
pub fn runtime_outline_py(hints: &[&str]) -> String {
    let named = |module: &str| hints.iter().any(|hint| hint.contains(module));
    let mut out = String::new();
    for (path, text) in RUNTIME_PY {
        if *path == "src/py/pattern.rs" && !named("py::pattern")
            || *path == "src/py/folders.rs" && !named("py::folders")
            || *path == "src/py/ospath.rs" && !named("py::ospath")
            || *path == "src/py/time.rs" && !named("py::time")
        {
            continue;
        }
        let Ok(mut file) = syn::parse_file(text) else {
            continue;
        };
        let module = path
            .trim_start_matches("src/")
            .trim_end_matches(".rs")
            .replace('/', "::");
        let _ = writeln!(out, "// crate::{module} ({path})");
        file.items.retain(|item| {
            !matches!(item, syn::Item::Fn(f)
                if RUNTIME_PY_UNLISTED.contains(&f.sig.ident.to_string().as_str()))
        });
        outline_items(&file.items, &module, &mut out);
        out.push('\n');
    }
    out
}

/// Signatures (with their documentation) of what a Java program's bodies may
/// use of the JVM runtime `crate::jvm`: the files with what the program and
/// the crate's own code name, and what those need ([`runtime_java`]). It is
/// the same in every prompt of a conversion.
pub fn runtime_outline_java(skeleton: &Skeleton) -> String {
    let Some(used) = skeleton.java_used() else {
        return String::new();
    };
    let mut said = skeleton.outline(&Filled::default());
    said.extend(skeleton.slots.iter().flat_map(|slot| slot.hints.clone()));
    runtime_java::outline(used, &said)
}

pub(super) fn is_public(vis: &syn::Visibility) -> bool {
    matches!(vis, syn::Visibility::Public(_))
}

pub(super) fn test_only(attrs: &[syn::Attribute]) -> bool {
    attrs
        .iter()
        .any(|a| a.path().is_ident("cfg") && a.meta.to_token_stream().to_string().contains("test"))
}

/// `#[derive(...)]` lines: which types are Clone, Debug or PartialEq
/// matters to code that uses them.
pub(super) fn derives(attrs: &[syn::Attribute]) -> Vec<syn::Attribute> {
    attrs
        .iter()
        .filter(|a| a.path().is_ident("derive"))
        .cloned()
        .collect()
}

fn push_docs(out: &mut String, attrs: &[syn::Attribute], indent: &str) {
    for line in doc_lines(attrs) {
        let _ = writeln!(out, "{indent}///{line}");
    }
}

fn outline_items(items: &[syn::Item], module: &str, out: &mut String) {
    for item in items {
        match item {
            syn::Item::Fn(f) if is_public(&f.vis) && !test_only(&f.attrs) => {
                push_docs(out, &f.attrs, "");
                let _ = writeln!(out, "pub {};", squash(&f.sig.to_token_stream().to_string()));
            }
            syn::Item::Struct(s) if is_public(&s.vis) && !test_only(&s.attrs) => {
                push_docs(out, &s.attrs, "");
                let mut bare = s.clone();
                bare.attrs = derives(&s.attrs);
                for field in &mut bare.fields {
                    field.attrs.clear();
                }
                let _ = writeln!(out, "{}", squash(&bare.to_token_stream().to_string()));
            }
            syn::Item::Enum(e) if is_public(&e.vis) && !test_only(&e.attrs) => {
                push_docs(out, &e.attrs, "");
                let mut bare = e.clone();
                bare.attrs = derives(&e.attrs);
                for variant in &mut bare.variants {
                    variant.attrs.clear();
                }
                let _ = writeln!(out, "{}", squash(&bare.to_token_stream().to_string()));
            }
            syn::Item::Trait(t) if is_public(&t.vis) => {
                push_docs(out, &t.attrs, "");
                let mut bare = t.clone();
                bare.attrs.clear();
                for item in &mut bare.items {
                    if let syn::TraitItem::Fn(f) = item {
                        f.attrs.clear();
                        f.default = None;
                        f.semi_token = Some(Default::default());
                    }
                }
                let _ = writeln!(out, "{}", squash(&bare.to_token_stream().to_string()));
            }
            syn::Item::Const(c) if is_public(&c.vis) => {
                push_docs(out, &c.attrs, "");
                let _ = writeln!(
                    out,
                    "pub const {}: {};",
                    c.ident,
                    squash(&c.ty.to_token_stream().to_string())
                );
            }
            syn::Item::Type(t) if is_public(&t.vis) => {
                push_docs(out, &t.attrs, "");
                let mut bare = t.clone();
                bare.attrs.clear();
                let _ = writeln!(out, "{}", squash(&bare.to_token_stream().to_string()));
            }
            syn::Item::Impl(imp) if !test_only(&imp.attrs) => {
                let generics = squash(&imp.generics.to_token_stream().to_string());
                let ty = squash(&imp.self_ty.to_token_stream().to_string());
                if let Some((_, path, _)) = &imp.trait_ {
                    let name = squash(&path.to_token_stream().to_string());
                    let _ = writeln!(out, "impl{generics} {name} for {ty} {{}}");
                    continue;
                }
                let methods: Vec<&syn::ImplItemFn> = imp
                    .items
                    .iter()
                    .filter_map(|i| match i {
                        syn::ImplItem::Fn(f) if is_public(&f.vis) && !test_only(&f.attrs) => {
                            Some(f)
                        }
                        _ => None,
                    })
                    .collect();
                if methods.is_empty() {
                    continue;
                }
                let _ = writeln!(out, "impl{generics} {ty} {{");
                for f in methods {
                    push_docs(out, &f.attrs, "    ");
                    let _ = writeln!(
                        out,
                        "    pub {};",
                        squash(&f.sig.to_token_stream().to_string())
                    );
                }
                out.push_str("}\n");
            }
            syn::Item::Mod(m) if is_public(&m.vis) => {
                if let Some((_, inner)) = &m.content {
                    let inner_module = format!("{module}::{}", m.ident);
                    let _ = writeln!(out, "// crate::{inner_module}");
                    push_docs(out, &m.attrs, "");
                    outline_items(inner, &inner_module, out);
                    let _ = writeln!(out, "// end of crate::{inner_module}");
                }
            }
            _ => {}
        }
    }
}

/// Runtime types shown only in the prompts of a crate whose outline
/// (`crate_outline`) names them, or whose TypeScript the prompt shows uses
/// the type they stand for: every other crate's prompt stays as it was, and
/// recordings are keyed by the prompt.
const RUNTIME_JS_ON_USE: &[&str] = &["NumKey"];

/// The runtime functions only a program that reads JSON into its own types
/// needs: [`json_rule`] names the two a body may call there, the outline
/// never does.
const RUNTIME_JS_UNLISTED: &[&str] = &["json_as", "json_as_declared", "json_given"];

/// The rule for a program where a `JSON.parse` result becomes one of its
/// object types (issue #189): the one line its prompts have more than
/// others. It names the function that applies; when both do, which types
/// take which.
fn json_rule(reads: &JsonReads) -> String {
    let types = |names: &BTreeSet<String>| {
        let quoted: Vec<String> = names.iter().map(|n| format!("`{n}`")).collect();
        quoted.join(", ")
    };
    let (call, choice) = match (reads.whole.is_empty(), reads.declared.is_empty()) {
        (false, true) => ("json_as", String::new()),
        (true, false) => ("json_as_declared", String::new()),
        (true, true) => return String::new(),
        (false, false) => (
            "json_as",
            format!(
                " For {} write js::json_as_declared::<T>(value) instead, with the same signature; js::json_as is \
for {} and any type not named here.",
                types(&reads.declared),
                types(&reads.whole)
            ),
        ),
    };
    let mut rule = format!(
        "Where the original gives a JSON.parse result (or a part of one) one of the \
crate's types that derive serde::Deserialize (`JSON.parse(text) as T`, a declared variable, result or \
parameter), write js::{call}::<T>(value), so `JSON.parse(text) as T` is js::{call}::<T>(js::json_parse(&text)?): \
`pub fn {call}<T: serde::de::DeserializeOwned + serde::Serialize>(value: serde_json::Value) -> T`.{choice} \
JavaScript keeps keys T does not declare, their order and values of other types, and a struct cannot: "
    );
    if !reads.whole.is_empty() {
        rule.push_str(
            "json_as ends the program with a message when writing the value back would not give what was read. ",
        );
    }
    if !reads.declared.is_empty() {
        rule.push_str(
            "json_as_declared, for a value whose undeclared keys the program never shows, leaves those keys out \
and ends the program with a message when a field is missing or has a value of another type. ",
        );
    }
    rule.push_str(
        "So never convert the fields of such a value by hand, and never write a default the original does not have.\n\n",
    );
    rule
}

/// A `Map` (or `ReadonlyMap`) with `number` keys written in TypeScript
/// (`new Map<number, T>()`, `let m: Map<number, T>`): a function that keeps
/// one only in its body has no `js::NumKey` in the crate's outline, yet its
/// Rust needs the key (issue #99, Momus's note 3 on PR #98).
/// One pass: the white space after each `Map` is its own.
fn names_number_map(ts: &str) -> bool {
    let ident = |c: char| c.is_alphanumeric() || c == '_' || c == '$';
    ts.match_indices("Map").any(|(at, _)| {
        let before = &ts[..at];
        let head = before.strip_suffix("Readonly").unwrap_or(before);
        if head.chars().next_back().is_some_and(ident) {
            return false;
        }
        let Some(rest) = ts[at + 3..].trim_start().strip_prefix('<') else {
            return false;
        };
        rest.trim_start()
            .strip_prefix("number")
            .is_some_and(|after| !after.chars().next().is_some_and(ident))
    })
}

/// Whether the runtime function `name` is one that only programs using what
/// it stands for see (`a.localeCompare(b)`, `n.toLocaleString()`,
/// `new Date(text)`, issue #183), and `ts` does not: every other prompt,
/// and the recordings keyed by it, stay as they were. `new Date()` and
/// `new Date(0)` read no text.
fn hidden_without_use(name: &str, ts: &str, node: NodeUse) -> bool {
    match name {
        "cwd" => !node.cwd,
        "homedir" => !node.homedir,
        "format_log" => !node.prints,
        _ if name.starts_with("path_") => !node.path,
        "locale_compare" | "locale_compare_with" => !ts.contains("localeCompare"),
        "to_locale_string" | "to_locale_string_with" => {
            !ts.contains("toLocaleString") && !ts.contains("NumberFormat")
        }
        "date_parse" => {
            !ts.contains("Date.parse")
                && !ts.match_indices("new Date").any(|(at, word)| {
                    let argument = ts[at + word.len()..].trim_start().strip_prefix('(');
                    argument.is_some_and(|a| {
                        !a.trim_start()
                            .starts_with(|c: char| c == ')' || c.is_ascii_digit())
                    })
                })
        }
        _ => false,
    }
}

/// What a TypeScript program uses of Node whose runtime functions only its
/// prompts show (`node:path`, `process.cwd()`, `os.homedir()`, issue #266;
/// `console.log` of more than one text, issue #268).
/// Asked of the whole program: a function that calls `join(dir, name)` does
/// not show where `join` is from.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct NodeUse {
    path: bool,
    cwd: bool,
    homedir: bool,
    /// Set from the notes on the slots ([`Slot::hints`]).
    pub prints: bool,
}

impl NodeUse {
    pub fn of<'a>(sources: impl Iterator<Item = &'a str>) -> NodeUse {
        sources.fold(NodeUse::default(), |found, ts| NodeUse {
            path: found.path || names_path_module(ts),
            cwd: found.cwd || ts.contains("cwd"),
            homedir: found.homedir || ts.contains("homedir"),
            prints: false,
        })
    }
}

/// Whether `ts` loads `path`, with or without `node:` and `/posix`
/// (`from "path"`, `require("node:path")`).
fn names_path_module(ts: &str) -> bool {
    ["path", "path/posix"].iter().any(|name| {
        ts.match_indices(name).any(|(at, _)| {
            let before = &ts[..at];
            let before = before.strip_suffix("node:").unwrap_or(before);
            let after = &ts[at + name.len()..];
            ['"', '\'', '`'].iter().any(|&quote| {
                let loads = |b: &str| b.ends_with("from") || b.ends_with('(');
                after.starts_with(quote)
                    && before
                        .strip_suffix(quote)
                        .is_some_and(|b| loads(b.trim_end()))
            })
        })
    })
}

/// Signatures (with their documentation) of the public items of the
/// runtime `crate::js`, for a crate whose outline is `crate_outline`, in a
/// prompt that shows the TypeScript `ts_shown` (the functions to write or
/// the modules shown), of a program that uses `node`.
pub fn runtime_outline(crate_outline: &str, ts_shown: &str, node: NodeUse) -> String {
    let Ok(file) = syn::parse_file(RUNTIME_JS) else {
        return String::new();
    };
    let number_map = names_number_map(ts_shown);
    let hidden = |name: &str| match name {
        "PathParts" => !node.path,
        "Shown" => !node.prints,
        _ => {
            RUNTIME_JS_ON_USE.contains(&name)
                && !crate_outline.contains(&format!("js::{name}"))
                && !(name == "NumKey" && number_map)
        }
    };
    let mut out = String::new();
    for item in &file.items {
        match item {
            syn::Item::Fn(f) if RUNTIME_JS_UNLISTED.contains(&f.sig.ident.to_string().as_str()) => {
                continue;
            }
            syn::Item::Struct(s) if hidden(&s.ident.to_string()) => continue,
            syn::Item::Fn(f) if hidden_without_use(&f.sig.ident.to_string(), ts_shown, node) => {
                continue;
            }
            syn::Item::Impl(imp) if hidden(&squash(&imp.self_ty.to_token_stream().to_string())) => {
                continue;
            }
            _ => {}
        }
        let (attrs, text) = match item {
            syn::Item::Fn(f) if matches!(f.vis, syn::Visibility::Public(_)) => (
                f.attrs.clone(),
                format!("{};", squash(&f.sig.to_token_stream().to_string())),
            ),
            syn::Item::Struct(s) if matches!(s.vis, syn::Visibility::Public(_)) => {
                let mut bare = s.clone();
                bare.attrs.clear();
                for field in &mut bare.fields {
                    field.attrs.clear();
                }
                (s.attrs.clone(), squash(&bare.to_token_stream().to_string()))
            }
            syn::Item::Impl(imp) if imp.trait_.is_none() => {
                let ty = squash(&imp.self_ty.to_token_stream().to_string());
                for f in &imp.items {
                    if let syn::ImplItem::Fn(f) = f
                        && matches!(f.vis, syn::Visibility::Public(_))
                    {
                        let _ = writeln!(
                            out,
                            "impl {ty} {{ pub {}; }}",
                            squash(&f.sig.to_token_stream().to_string())
                        );
                    }
                }
                continue;
            }
            _ => continue,
        };
        for line in doc_lines(&attrs) {
            let _ = writeln!(out, "///{line}");
        }
        let _ = writeln!(out, "pub {}", text.trim_start_matches("pub ").trim());
    }
    out
}

pub(super) fn doc_lines(attrs: &[syn::Attribute]) -> Vec<String> {
    attrs
        .iter()
        .filter(|a| a.path().is_ident("doc"))
        .filter_map(|a| match &a.meta {
            syn::Meta::NameValue(nv) => match &nv.value {
                syn::Expr::Lit(syn::ExprLit {
                    lit: syn::Lit::Str(s),
                    ..
                }) => Some(s.value()),
                _ => None,
            },
            _ => None,
        })
        .collect()
}

/// What the model is asked to write for one slot of a TypeScript crate.
pub fn describe_slot(slot: &Slot) -> String {
    describe(slot, &TS)
}

/// The rule for the names in `source` that the checks refuse wherever they
/// stand ([`names::REFUSED_NAMES`], issue #169), or `None` without one. The
/// skeleton's own names have the `_` already; a local is the model's to
/// name, and one called `include` stopped the whole crate.
pub(super) fn refused_names(source: &str, lang: &str) -> Option<String> {
    let used: Vec<&str> = names::REFUSED_NAMES
        .iter()
        .copied()
        .filter(|name| {
            // C: `extern` is the keyword there, `#include` no name.
            (lang != C.lang || *name != "extern")
                && source.match_indices(name).any(|(at, _)| {
                    let part = |c: char| c.is_alphanumeric() || c == '_' || c == '$';
                    let (before, after) = (&source[..at], &source[at + name.len()..]);
                    !before.trim_end_matches([' ', '\t']).ends_with('#')
                        && !before.ends_with(part)
                        && !after.starts_with(part)
                })
        })
        .collect();
    if used.is_empty() {
        return None;
    }
    let list = |suffix: &str| {
        let quoted: Vec<String> = used.iter().map(|n| format!("`{n}{suffix}`")).collect();
        quoted.join(", ")
    };
    Some(format!(
        "No variable, parameter, field or function may be named {} in the Rust code: write {}, as the crate's own names do.",
        list(""),
        list("_")
    ))
}

/// What the model is asked to write for one slot, in the words of the
/// source language (the TypeScript text is unchanged from 1B).
fn describe(slot: &Slot, words: &Words) -> String {
    let lang = words.lang;
    // On the line of the list, whatever the source's name holds: a method
    // whose string name goes on in the next line (a backslash ends the
    // first) is one entry (issue #146).
    let ts_name = escape_controls(&slot.ts_name);
    let place = match &slot.owner {
        Some(owner) => format!("method of `{owner}`"),
        None => "free function".to_string(),
    };
    let what = match slot.kind {
        // Java: one step of a class's initialization. Its first hint says
        // which (`jvm_rules::statics`).
        SlotKind::Constant if words.lang == JAVA.lang => String::new(),
        // Go: a package variable's cell (`init_value_of_x`), its value read
        // on every use, or its state's first value (`go_rules`).
        SlotKind::Constant if words.lang == GO.lang => match slot.name.strip_prefix("init_value_of_") {
            Some(cell) => {
                let cell = crate::skeleton::names::escape(cell.to_string());
                format!(
                    " It returns the initial value of the Go package variable `{}`: src/main.rs calls it once, before `init` and `main`, in Go's initialization order, and the cell function `{cell}()` the rules wrote keeps it; code reads the variable through `{cell}()`.",
                    ts_name
                )
            }
            None => format!(
                " It returns the value of the Go package variable `{}`; it is called wherever the variable is read.",
                ts_name
            ),
        },
        SlotKind::SharedConstant if words.lang == GO.lang => {
            let state = crate::skeleton::shared_state_name(&slot.ts_name);
            format!(
                " It returns the initial value of the Go package variable `{}`, which functions change. The value lives in the thread-local `{state}` the module declares: everywhere the variable is read or changed, use `{state}.with_borrow(|v| ...)` or `{state}.with_borrow_mut(|v| ...)`, never this function.",
                ts_name
            )
        }
        // TypeScript: a cell's value (issue #155).
        SlotKind::Constant if slot.name.starts_with("init_values_of_") => format!(
            " It returns the values the top-level destructuring gives the names {}, as a tuple in that order, defaults applied and None where the original has undefined. src/main.rs or the first read runs it once; code reads each name through the function of that name the rules wrote.",
            slot.ts_name
        ),
        // One that a call makes (issue #239): an alias of a function type is
        // read as a value.
        SlotKind::Constant
            if slot.name.starts_with("init_value_of_")
                && slot.signature.as_ref().is_some_and(|s| s.contains("() -> Rc<dyn Fn(")) =>
        {
            format!(
                " It makes the function the {lang} constant `{}` holds: src/main.rs runs it once, at its place among the top-level statements, and what the function keeps between its calls (a cache, a counter) lives in the value it returns; code calls the function of that name the rules wrote.",
                slot.ts_name
            )
        }
        SlotKind::Constant if slot.name.starts_with("init_value_of_") => format!(
            " It returns the value of the {lang} constant `{}`: src/main.rs runs it once, at its place among the top-level statements, and the function the rules wrote for that constant keeps it; code reads the constant through that function.",
            slot.ts_name
        ),
        SlotKind::Constant => format!(
            " It returns the value of the {lang} constant; it is called wherever the constant is read."
        ),
        SlotKind::SharedConstant => {
            let state = slot.state_name();
            let declared = if slot.signature.is_some() {
                "the module declares".to_string()
            } else {
                format!(
                    "the rules declare right after this function, typed by its return type (`thread_local! {{ pub static {state}: std::cell::RefCell<R> = std::cell::RefCell::new({}()); }}`, do not write it yourself)",
                    slot.name
                )
            };
            format!(
                " It returns the initial value of a {lang} constant that functions change. The value lives in the thread-local `{state}` {declared}: everywhere the constant is read or changed, use `{state}.with_borrow(|v| ...)` or `{state}.with_borrow_mut(|v| ...)`, never this function."
            )
        }
        // One of several runs of statements, with constants computed
        // between them (issue #155).
        SlotKind::ModuleInit if slot.ts_name != "(top-level statements)" => format!(
            " It runs these top-level statements of the module and no others, in order; main() calls it once at start, between the constants computed before and after them:\n```{}\n{}\n```",
            words.fence, slot.ts_source
        ),
        SlotKind::ModuleInit => {
            " It runs the module's top-level statements, in order; main() calls it once at start."
                .to_string()
        }
        SlotKind::EntryPoint => {
            " It runs the body of the entry file's `if __name__ == \"__main__\":`; main() calls it once, after the modules are loaded."
                .to_string()
        }
        SlotKind::Constructor if words.lang == PY.lang => {
            " It is the class's `__init__` (for a dataclass, the generated one: the fields from the parameters and defaults, then `__post_init__` when the class has one) and returns the new value."
                .to_string()
        }
        SlotKind::Constructor => format!(" It is the {lang} constructor and returns the new value."),
        SlotKind::Function | SlotKind::Method => String::new(),
    };
    // Issue #57: the frontend found a call that needs the runtime's `$`.
    let what = if slot.regex_helper {
        format!(
            "{what} Its re.search/re.match calls with a `$` that is not MULTILINE go through py::re::search or py::re::match_ (that `$` written as `\\z`)."
        )
    } else {
        what
    };
    let what = slot
        .hints
        .iter()
        .fold(what, |what, hint| format!("{what} {hint}"));
    let what = match refused_names(&slot.ts_source, words.lang) {
        Some(names) => format!("{what} {names}"),
        None => what,
    };
    match &slot.signature {
        Some(sig) => format!("- `{sig}` ({place}, {lang} `{ts_name}`).{what}"),
        None => format!(
            "- {place} `{}` ({lang} `{}`): write the signature too; the rules could not map its types ({}). Make it `pub` and usable by its callers.{what}",
            slot.name,
            ts_name,
            escape_controls(slot.unmapped.as_deref().unwrap_or(""))
        ),
    }
}

/// `ts_shown`: the TypeScript the prompt shows, of the program `sources`
/// (see `runtime_outline`).
fn push_context(
    out: &mut String,
    skeleton: &Skeleton,
    filled: &Filled,
    ts_shown: &str,
    sources: &BTreeMap<String, String>,
) {
    if skeleton.is_c() {
        // The runtime first: the same in every prompt of a conversion.
        out.push_str("The runtime module `crate::c` (src/c.rs), imported in every module as `c` (and its `Arg` as `Arg`):\n\n```rust\n");
        out.push_str(&runtime_outline_c(skeleton));
        out.push_str("```\n\nThe crate: every module with its types, constants and function signatures (bodies left out).\n\n```rust\n");
        out.push_str(&skeleton.outline(filled));
        out.push_str("```\n\n");
        return;
    }
    if skeleton.is_go() {
        // The runtime first, as for Python.
        out.push_str("The runtime module `crate::go` (src/go.rs and src/go/), imported in every module as `go`; its fmt macros are go::printf!, go::sprintf!, go::println!, go::fprintf!, go::fprintln! and go::errorf!:\n\n```rust\n");
        out.push_str(&runtime_outline_go(skeleton));
        out.push_str("```\n\n");
        if skeleton.shows_runtime_go_scan() {
            out.push_str(GO_SCAN);
        }
        out.push_str("The crate: every module with its types, constants and function signatures (bodies left out).\n\n```rust\n");
        out.push_str(&skeleton.outline(filled));
        out.push_str("```\n\n");
        return;
    }
    if skeleton.is_java() {
        // The runtime first, as for Go.
        out.push_str("The part of the runtime module `crate::jvm` (src/jvm.rs and src/jvm/) this program needs, imported in every module as `jvm`:\n\n```rust\n");
        out.push_str(&runtime_outline_java(skeleton));
        out.push_str("```\n\nThe crate: every module with its types, constants and function signatures (bodies left out).\n\n```rust\n");
        out.push_str(&skeleton.outline(filled));
        out.push_str("```\n\n");
        return;
    }
    if skeleton.is_python() {
        // The runtime first: it is the same in every prompt of a
        // conversion, so a prompt cache can keep it.
        out.push_str("The runtime module `crate::py` (src/py.rs and src/py/), imported in every module as `py`:\n\n```rust\n");
        let hints: Vec<&str> = skeleton
            .slots
            .iter()
            .flat_map(|slot| slot.hints.iter().map(String::as_str))
            .collect();
        out.push_str(&runtime_outline_py(&hints));
        out.push_str("```\n\n");
        if skeleton.sums_floats() {
            out.push_str(PY_FLOAT_SUM);
        }
        if skeleton.asks_input() {
            out.push_str(PY_INPUT);
        }
        out.push_str("The crate: every module with its types, constants and function signatures (bodies left out).\n\n```rust\n");
        out.push_str(&skeleton.outline(filled));
        out.push_str("```\n\n");
        return;
    }
    out.push_str("The crate: every module with its types, constants and function signatures (bodies left out).\n\n```rust\n");
    let outline = skeleton.outline(filled);
    out.push_str(&outline);
    out.push_str("```\n\nThe runtime module `crate::js` (src/js.rs), imported in every module as `js`:\n\n```rust\n");
    let mut hints = skeleton.slots.iter().flat_map(|slot| &slot.hints);
    let node = NodeUse {
        prints: hints.any(|hint| hint.contains("js::format_log")),
        ..NodeUse::of(sources.values().map(String::as_str))
    };
    out.push_str(&runtime_outline(&outline, ts_shown, node));
    out.push_str("```\n\n");
    out.push_str(&json_rule(&skeleton.json_reads));
}

fn push_source(out: &mut String, words: &Words, file: &str, source: &str) {
    let file = escape_controls(file);
    let _ = write!(
        out,
        "{} `{file}`:\n\n```{}\n{source}",
        words.lang, words.fence
    );
    if !source.ends_with('\n') {
        out.push('\n');
    }
    out.push_str("```\n\n");
}

/// The source file of a module; for C also its own header (`table.h` of
/// `table.c`), where its structs' fields are, and every project header it
/// includes (`types.h`: the fields of the types it uses, macros,
/// prototypes).
fn push_module_source(
    out: &mut String,
    skeleton: &Skeleton,
    sources: &BTreeMap<String, String>,
    module: &str,
    file: &str,
) {
    if let Some(source) = sources.get(file) {
        push_source(out, words(skeleton), file, source);
    }
    // Go: a module is a package, and every file of it is shown.
    if skeleton.is_go() {
        for other in skeleton.includes.get(module).into_iter().flatten() {
            if other != file
                && let Some(source) = sources.get(other)
            {
                push_source(out, words(skeleton), other, source);
            }
        }
        return;
    }
    if !skeleton.is_c() {
        return;
    }
    let own = file.strip_suffix(".c").map(|stem| format!("{stem}.h"));
    let included = skeleton.includes.get(module).into_iter().flatten();
    for header in own.iter().chain(included) {
        if header != file
            && let Some(source) = sources.get(header)
        {
            push_source(out, words(skeleton), header, source);
        }
    }
}

/// What stands before the classes a prompt shows because classes of its
/// functions extend them ([`crate::skeleton::ClassesAbove`]). `more`: how
/// many it has no place for.
pub fn above_title(more: usize) -> String {
    let left = match more {
        0 => String::new(),
        more => format!(" ({more} more are too long to show)"),
    };
    format!("The classes that classes of these functions extend{left}:\n\n")
}

/// C: c2rust's machine translation of the asked functions, marked as a
/// reference that must not be copied (stage 3 decision 2). Nothing for
/// TypeScript and Python, or when c2rust did not run.
fn push_references(out: &mut String, skeleton: &Skeleton, slots: &[&Slot]) {
    let found: Vec<(&Slot, &String)> = slots
        .iter()
        .filter_map(|s| skeleton.references.get(&s.id).map(|code| (*s, code)))
        .collect();
    if found.is_empty() {
        return;
    }
    out.push_str("c2rust's machine translation of these functions, for reference only: it is unsafe Rust that must not be copied, used as a signature or imitated in its types. It shows what the C code does.\n\n");
    for (slot, code) in found {
        let _ = write!(
            out,
            "`{}` (C `{}`):\n\n```rust\n{code}",
            slot.name,
            escape_controls(&slot.ts_name)
        );
        if !code.ends_with('\n') {
            out.push('\n');
        }
        out.push_str("```\n\n");
    }
}

fn push_problems(out: &mut String, problems: &[Problem]) {
    if problems.is_empty() {
        return;
    }
    out.push_str("Your previous answer was not accepted for these reasons:\n");
    for problem in problems {
        match &problem.id {
            Some(id) => {
                let _ = writeln!(out, "- {id}: {}", problem.message);
            }
            None => {
                let _ = writeln!(out, "- {}", problem.message);
            }
        }
    }
    out.push('\n');
}

/// Asks for the functions of one module.
pub fn fill(
    skeleton: &Skeleton,
    filled: &Filled,
    module: &str,
    sources: &BTreeMap<String, String>,
    slots: &[&Slot],
    problems: &[Problem],
) -> String {
    let mut out = String::new();
    // The functions to write, and what they inherit.
    let mut shown: String = slots.iter().map(|s| s.ts_source.as_str()).collect();
    let ts_file = skeleton
        .modules
        .iter()
        .find(|m| m.name == module)
        .map(|m| m.ts_file.as_str())
        .unwrap_or_default();
    let whole = sources.contains_key(ts_file);
    let (above, more) = (skeleton.above).of(slots, |class| whole && class.file == ts_file);
    shown.extend(above.iter().map(|class| class.source.as_str()));
    push_context(&mut out, skeleton, filled, &shown, sources);
    push_module_source(&mut out, skeleton, sources, module, ts_file);
    if !above.is_empty() || more > 0 {
        out.push_str(&above_title(more));
        for class in above {
            push_source(&mut out, words(skeleton), &class.file, &class.source);
        }
    }
    push_references(&mut out, skeleton, slots);
    push_problems(&mut out, problems);
    // A C header with no functions (`types.h`): only its types are asked.
    let what = if slots.is_empty() {
        "types"
    } else {
        "functions"
    };
    let _ = writeln!(
        out,
        "Write these {what} of src/{module}.rs, converted from `{}`:",
        escape_controls(ts_file)
    );
    for slot in slots {
        out.push_str(&describe(slot, words(skeleton)));
        out.push('\n');
    }
    // C: the module's types the rules left to the model, until written.
    for (c_name, rust) in missing_model_types(skeleton, filled, module) {
        let _ = writeln!(
            out,
            "- type `{rust}` (C `{c_name}`): define it in this answer, `pub` with `pub` fields; the functions of other modules use it through `use crate::{module}::{rust};`."
        );
    }
    if slots.is_empty() {
        out.push_str("\nReply with one ```rust block holding these types, plus any `impl` blocks and helpers they need.\n");
    } else {
        out.push_str("\nReply with one ```rust block holding these functions (methods inside `impl` blocks), plus any helpers they need.\n");
    }
    out
}

/// C: the types the rules left to the model in `module` (a struct with a
/// pointer field) that no accepted answer has defined yet: (C name with
/// its kind, Rust name). Empty for TypeScript and Python.
pub fn missing_model_types(
    skeleton: &Skeleton,
    filled: &Filled,
    module: &str,
) -> Vec<(String, String)> {
    let Some(m) = skeleton
        .modules
        .iter()
        .find(|m| m.name == module)
        .filter(|_| skeleton.is_c())
    else {
        return Vec::new();
    };
    let written = filled.items.get(module);
    model_types(&m.header)
        .into_iter()
        .filter(|(_, rust)| {
            !written.is_some_and(|items| {
                items.iter().any(|(key, _)| {
                    key.split_once(' ')
                        .is_some_and(|(kind, name)| kind != "impl" && name == rust)
                })
            })
        })
        .collect()
}

/// C: the types a module's header leaves to the model, from the line the
/// C rules write for each: (C name with its kind, Rust name).
fn model_types(header: &str) -> Vec<(String, String)> {
    header
        .lines()
        .filter_map(|line| {
            let rest = line.strip_prefix("// C `")?;
            let (c_name, rest) = rest.split_once("` (Rust `")?;
            let (rust, rest) = rest.split_once("`)")?;
            rest.starts_with(" is written with the functions")
                .then(|| (c_name.to_string(), rust.to_string()))
        })
        .collect()
}

/// Asks to fix the functions of one module that do not compile.
/// `problems`: the parts of the previous compile-fix answer for this
/// module that the answer check refused, with the reasons (issue #82): the
/// refused code is left out, so without them the prompt would be the one
/// just asked. Empty, the prompt is what it was before #82, byte for byte
/// (the recordings replay).
pub fn compile_fix(
    skeleton: &Skeleton,
    filled: &Filled,
    module: &str,
    module_code: &str,
    sources: &BTreeMap<String, String>,
    errors: &[(String, Vec<String>)],
    problems: &[Problem],
) -> String {
    let mut out = String::new();
    let ts_file = skeleton
        .modules
        .iter()
        .find(|m| m.name == module)
        .map(|m| m.ts_file.as_str())
        .unwrap_or_default();
    // The module's source, which the prompt shows.
    let shown = sources.get(ts_file).map_or("", String::as_str);
    push_context(&mut out, skeleton, filled, shown, sources);
    push_module_source(&mut out, skeleton, sources, module, ts_file);
    let _ = write!(
        out,
        "The current src/{module}.rs, with line numbers:\n\n```rust\n{}```\n\n",
        numbered(module_code)
    );
    out.push_str("`cargo build` reports these errors:\n\n");
    for (id, messages) in errors {
        let _ = writeln!(out, "In `{id}`:");
        for message in messages {
            out.push_str(message);
            if !message.ends_with('\n') {
                out.push('\n');
            }
        }
        out.push('\n');
    }
    push_problems(&mut out, problems);
    out.push_str("Reply with one ```rust block holding corrected versions of these functions and helpers (methods inside `impl` blocks), each written completely. Keep the signatures the rules gave.\n");
    out
}

/// A case whose Rust run differs from the expected result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CaseFeedback {
    pub name: String,
    pub args: Vec<String>,
    pub stdin: Option<String>,
    pub env: BTreeMap<String, String>,
    pub input_files: Vec<String>,
    /// Each difference, ready to show.
    pub differences: Vec<String>,
}

/// Asks to fix whichever functions make cases fail. `problems`: the parts
/// of the previous case-fix answer the answer check refused (issue #82);
/// empty, the prompt is what it was before, byte for byte.
pub fn case_fix(
    skeleton: &Skeleton,
    filled: &Filled,
    sources: &BTreeMap<String, String>,
    modules: &BTreeMap<String, String>,
    cases: &[CaseFeedback],
    problems: &[Problem],
) -> String {
    let mut out = String::new();
    // Every source, which the prompt shows.
    let shown: String = sources.values().map(String::as_str).collect();
    push_context(&mut out, skeleton, filled, &shown, sources);
    for (file, source) in sources {
        push_source(&mut out, words(skeleton), file, source);
    }
    out.push_str("The current Rust modules:\n\n");
    for (name, code) in modules {
        let _ = write!(out, "```rust\n// file: src/{name}.rs\n{code}");
        if !code.ends_with('\n') {
            out.push('\n');
        }
        out.push_str("```\n\n");
    }
    let _ = write!(
        out,
        "The crate builds, but these cases behave differently from {}:\n\n",
        words(skeleton).run
    );
    for case in cases {
        let _ = writeln!(out, "Case `{}`", case.name);
        let _ = writeln!(out, "- arguments: {:?}", case.args);
        match &case.stdin {
            Some(stdin) => {
                let _ = writeln!(out, "- stdin:\n```\n{stdin}\n```");
            }
            None => out.push_str("- stdin: empty\n"),
        }
        if !case.env.is_empty() {
            let _ = writeln!(out, "- environment: {:?}", case.env);
        }
        if !case.input_files.is_empty() {
            let _ = writeln!(out, "- files in the working folder: {:?}", case.input_files);
        }
        for difference in &case.differences {
            let difference = without_thread_ids(difference);
            out.push_str(&difference);
            if !difference.ends_with('\n') {
                out.push('\n');
            }
        }
        out.push('\n');
    }
    push_problems(&mut out, problems);
    out.push_str("Find the functions that cause these differences and reply with corrected versions only of the functions you change, each written completely, with the same signatures. Put the code of each module in its own ```rust block whose first line is `// file: src/<module>.rs`.\n");
    out
}

/// `text` with the thread id taken out of each Rust panic line (issue
/// #75): the panic message names the thread and its id, `thread 'main'
/// (505005) panicked at src/main_go.rs:20:5:`, and the id changes on every
/// run, so a prompt quoting it would never replay from its recording. The
/// line becomes `thread 'main' panicked at src/main_go.rs:20:5:`, as Rust
/// wrote it before the id. Anything else is left as it is. One pass over
/// the text: each search starts where the previous one stopped.
pub fn without_thread_ids(text: &str) -> String {
    const START: &str = "thread '";
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(i) = rest.find(START) {
        let name = i + START.len();
        out.push_str(&rest[..name]);
        rest = &rest[name..];
        // The name ends at the next quote, on the same line.
        let Some(end) = rest.find(['\'', '\n']) else {
            break;
        };
        if rest.as_bytes()[end] != b'\'' {
            continue;
        }
        let Some(after) = rest[end + 1..].strip_prefix(" (") else {
            continue;
        };
        let digits = after.bytes().take_while(u8::is_ascii_digit).count();
        if digits > 0 && after[digits..].starts_with(") panicked") {
            out.push_str(&rest[..=end]);
            rest = &after[digits + 1..];
        }
    }
    out.push_str(rest);
    out
}

fn numbered(code: &str) -> String {
    let mut out = String::new();
    for (i, line) in code.lines().enumerate() {
        let _ = writeln!(out, "{:>4} | {line}", i + 1);
    }
    out
}
