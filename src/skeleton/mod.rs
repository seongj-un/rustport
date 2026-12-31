//! The skeleton: a Rust crate made by rules from the intermediate
//! representation, with every function body left as `todo!()`
//! (`docs/convert.md`).
//!
//! - One Rust module per TypeScript file (`report.ts` is `report`; a name
//!   Rust or the skeleton already uses gets `_ts`: `main.ts` is `main_ts`).
//! - Types by [`types::Types`]; constants with a literal value as `const`;
//!   other constants as functions returning the value.
//! - Every function, method, constructor, non-literal constant and the
//!   top-level statements of a module become a [`Slot`]: a signature fixed
//!   by the rules and a body the model writes. A function whose signature
//!   the rules cannot write (generic functions, unmappable types) is a slot
//!   without a signature: the model writes it whole, with the reason kept
//!   for the report.
//! - `src/js.rs` is the fixed runtime of JavaScript behavior
//!   ([`RUNTIME_JS`]); `src/thrown.rs` holds `Exception`, one variant per
//!   error class plus runtime errors; functions that can throw return
//!   `Result<_, Exception>`.

pub mod names;
pub mod types;

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt::Write as _;

use crate::ir::{self, Item, Program, Type};
use crate::text::{cut, escape_controls};

mod c_rules;
mod go_rules;
mod json_reads;
mod jvm_rules;
mod mode_caps;
pub use json_reads::JsonReads;
use json_reads::on_a_line;
#[cfg(test)]
pub(crate) use jvm_rules::of_each_member as of_each_java_member;
pub use jvm_rules::{Function as JavaFunction, Used as JavaUsed};
use types::{ClassField, FirstValue, FunctionForm, RTy, Types};

/// The JavaScript runtime every converted crate gets as `src/js.rs`.
pub const RUNTIME_JS: &str = include_str!("runtime_js.rs");

/// The functions of [`RUNTIME_JS`] that change files. Each has a name of
/// its own starting with `rt_`, apart from the read API and from every
/// project name (`names::value` renames a project `rt_` name), so the
/// answer check refuses these names, wherever they appear, in a function
/// whose original changes no file.
pub const RUNTIME_JS_WRITES: &[&str] = &["rt_write_file", "rt_append_file", "rt_mkdir"];

/// The functions of [`RUNTIME_PY`] that change files (see
/// [`RUNTIME_JS_WRITES`]).
pub const RUNTIME_PY_WRITES: &[&str] =
    &["rt_open_write", "rt_write_text", "rt_mkdir", "rt_makedirs"];

/// Where a converted TypeScript crate gets [`RUNTIME_JS`].
pub const RUNTIME_JS_PATH: &str = "src/js.rs";

/// The Python runtime every converted Python crate gets as `src/py.rs` and
/// its submodules in `src/py/`. Only these files are copied; the tests and
/// `cpython_expected.py` next to them stay in rustport.
pub const RUNTIME_PY: &[(&str, &str)] = &[
    ("src/py.rs", include_str!("runtime_py/mod.rs")),
    ("src/py/argparse.rs", include_str!("runtime_py/argparse.rs")),
    ("src/py/csv.rs", include_str!("runtime_py/csv.rs")),
    ("src/py/folders.rs", include_str!("runtime_py/folders.rs")),
    ("src/py/json.rs", include_str!("runtime_py/json.rs")),
    ("src/py/ospath.rs", include_str!("runtime_py/ospath.rs")),
    ("src/py/pattern.rs", include_str!("runtime_py/pattern.rs")),
    ("src/py/re.rs", include_str!("runtime_py/re.rs")),
    ("src/py/time.rs", include_str!("runtime_py/time.rs")),
];

/// The C runtime every converted C crate gets as `src/c.rs`. Only this
/// file is copied; the tests, `c_expected.c` and its output stay in
/// rustport.
pub const RUNTIME_C: &str = include_str!("runtime_c/mod.rs");

/// Where a converted C crate gets [`RUNTIME_C`].
pub const RUNTIME_C_PATH: &str = "src/c.rs";

/// The functions of [`RUNTIME_C`] that change files: each has a name of
/// its own starting with `rt_` (issue #19), refused by name in a function
/// whose original changes no file.
pub const RUNTIME_C_WRITES: &[&str] = &["rt_fopen_write"];

/// The items of [`RUNTIME_C`] the prompts describe only when the program
/// calls one of the C functions beside them (issue #184): every other
/// program's prompt stays as it was, and recordings are keyed by the
/// prompt. `src/c.rs` itself is one file, the same in every crate.
pub const RUNTIME_C_ON_USE: &[(&str, &[&str])] = &[
    ("In", &["fscanf", "scanf", "sscanf"]),
    ("sscanf", &["sscanf"]),
    ("scanf", &["scanf"]),
    ("fscanf", &["fscanf"]),
    ("getline", &["getline"]),
    ("RAND_MAX", &["rand", "srand"]),
    ("rand", &["rand", "srand"]),
    ("srand", &["rand", "srand"]),
    ("strtoll", &["strtoll", "strtoimax"]),
    ("strtoul", &["strtoul", "strtoull", "strtoumax"]),
    ("strtof", &["strtof"]),
    ("atof", &["atof"]),
    ("atol", &["atol", "atoll"]),
    ("SEEK_SET", &["fseek", "fseeko"]),
    ("SEEK_CUR", &["fseek", "fseeko"]),
    ("SEEK_END", &["fseek", "fseeko"]),
    ("fseek", &["fseek", "fseeko"]),
    ("ftell", &["ftell", "ftello"]),
    ("rewind", &["rewind"]),
    ("ungetc", &["ungetc"]),
    ("bsearch_by", &["bsearch"]),
    ("atexit", &["atexit"]),
];

/// The Go runtime every converted Go crate gets, by the path it gets
/// (stage 4 decision 6): `src/go.rs` and its modules in `src/go/`.
pub const RUNTIME_GO: &[(&str, &str)] = &[
    ("src/go.rs", include_str!("runtime_go/mod.rs")),
    ("src/go/bufio.rs", include_str!("runtime_go/bufio.rs")),
    ("src/go/cmp.rs", include_str!("runtime_go/cmp.rs")),
    ("src/go/errors.rs", include_str!("runtime_go/errors.rs")),
    ("src/go/flag.rs", include_str!("runtime_go/flag.rs")),
    ("src/go/fmt.rs", include_str!("runtime_go/fmt.rs")),
    ("src/go/io.rs", include_str!("runtime_go/io.rs")),
    ("src/go/maps.rs", include_str!("runtime_go/maps.rs")),
    ("src/go/math.rs", include_str!("runtime_go/math.rs")),
    ("src/go/os.rs", include_str!("runtime_go/os.rs")),
    (RUNTIME_GO_SCAN, include_str!("runtime_go/scan.rs")),
    ("src/go/slices.rs", include_str!("runtime_go/slices.rs")),
    ("src/go/sort.rs", include_str!("runtime_go/sort.rs")),
    ("src/go/strconv.rs", include_str!("runtime_go/strconv.rs")),
    ("src/go/strings.rs", include_str!("runtime_go/strings.rs")),
    ("src/go/tables.rs", include_str!("runtime_go/tables.rs")),
    ("src/go/unicode.rs", include_str!("runtime_go/unicode.rs")),
    ("src/go/utf8.rs", include_str!("runtime_go/utf8.rs")),
];

/// The JVM runtime every converted Java or Kotlin crate gets, by the path it
/// gets: `src/jvm.rs` and its modules in `src/jvm/`.
pub const RUNTIME_JVM: &[(&str, &str)] = &[
    ("src/jvm.rs", include_str!("runtime_jvm/mod.rs")),
    ("src/jvm/array.rs", include_str!("runtime_jvm/array.rs")),
    (
        "src/jvm/array_deque.rs",
        include_str!("runtime_jvm/array_deque.rs"),
    ),
    (
        "src/jvm/array_list.rs",
        include_str!("runtime_jvm/array_list.rs"),
    ),
    ("src/jvm/arrays.rs", include_str!("runtime_jvm/arrays.rs")),
    (
        "src/jvm/buffered_reader.rs",
        include_str!("runtime_jvm/buffered_reader.rs"),
    ),
    (
        "src/jvm/buffered_writer.rs",
        include_str!("runtime_jvm/buffered_writer.rs"),
    ),
    ("src/jvm/byte.rs", include_str!("runtime_jvm/byte.rs")),
    (
        "src/jvm/character.rs",
        include_str!("runtime_jvm/character.rs"),
    ),
    (
        "src/jvm/class_init.rs",
        include_str!("runtime_jvm/class_init.rs"),
    ),
    (
        "src/jvm/collection.rs",
        include_str!("runtime_jvm/collection.rs"),
    ),
    (
        "src/jvm/collections.rs",
        include_str!("runtime_jvm/collections.rs"),
    ),
    (
        "src/jvm/collector.rs",
        include_str!("runtime_jvm/collector.rs"),
    ),
    (
        "src/jvm/collectors.rs",
        include_str!("runtime_jvm/collectors.rs"),
    ),
    (
        "src/jvm/comparator.rs",
        include_str!("runtime_jvm/comparator.rs"),
    ),
    ("src/jvm/decimal.rs", include_str!("runtime_jvm/decimal.rs")),
    ("src/jvm/deque.rs", include_str!("runtime_jvm/deque.rs")),
    ("src/jvm/disk.rs", include_str!("runtime_jvm/disk.rs")),
    ("src/jvm/double.rs", include_str!("runtime_jvm/double.rs")),
    (
        "src/jvm/double_stream.rs",
        include_str!("runtime_jvm/double_stream.rs"),
    ),
    (
        "src/jvm/double_summary_statistics.rs",
        include_str!("runtime_jvm/double_summary_statistics.rs"),
    ),
    ("src/jvm/entry.rs", include_str!("runtime_jvm/entry.rs")),
    (
        "src/jvm/enum_map.rs",
        include_str!("runtime_jvm/enum_map.rs"),
    ),
    (
        "src/jvm/enum_set.rs",
        include_str!("runtime_jvm/enum_set.rs"),
    ),
    ("src/jvm/enums.rs", include_str!("runtime_jvm/enums.rs")),
    ("src/jvm/erased.rs", include_str!("runtime_jvm/erased.rs")),
    (
        "src/jvm/exceptions.rs",
        include_str!("runtime_jvm/exceptions.rs"),
    ),
    ("src/jvm/field.rs", include_str!("runtime_jvm/field.rs")),
    ("src/jvm/file.rs", include_str!("runtime_jvm/file.rs")),
    (
        "src/jvm/file_input_stream.rs",
        include_str!("runtime_jvm/file_input_stream.rs"),
    ),
    (
        "src/jvm/file_output_stream.rs",
        include_str!("runtime_jvm/file_output_stream.rs"),
    ),
    (
        "src/jvm/file_reader.rs",
        include_str!("runtime_jvm/file_reader.rs"),
    ),
    (
        "src/jvm/file_writer.rs",
        include_str!("runtime_jvm/file_writer.rs"),
    ),
    ("src/jvm/files.rs", include_str!("runtime_jvm/files.rs")),
    (
        "src/jvm/fixed_list.rs",
        include_str!("runtime_jvm/fixed_list.rs"),
    ),
    (
        "src/jvm/fixed_map.rs",
        include_str!("runtime_jvm/fixed_map.rs"),
    ),
    (
        "src/jvm/fixed_set.rs",
        include_str!("runtime_jvm/fixed_set.rs"),
    ),
    ("src/jvm/float.rs", include_str!("runtime_jvm/float.rs")),
    ("src/jvm/format.rs", include_str!("runtime_jvm/format.rs")),
    (
        "src/jvm/function.rs",
        include_str!("runtime_jvm/function.rs"),
    ),
    ("src/jvm/hash.rs", include_str!("runtime_jvm/hash.rs")),
    (
        "src/jvm/hash_map.rs",
        include_str!("runtime_jvm/hash_map.rs"),
    ),
    (
        "src/jvm/hash_set.rs",
        include_str!("runtime_jvm/hash_set.rs"),
    ),
    (
        "src/jvm/hash_table.rs",
        include_str!("runtime_jvm/hash_table.rs"),
    ),
    (
        "src/jvm/hash_trees.rs",
        include_str!("runtime_jvm/hash_trees.rs"),
    ),
    (
        "src/jvm/input_stream.rs",
        include_str!("runtime_jvm/input_stream.rs"),
    ),
    (
        "src/jvm/input_stream_reader.rs",
        include_str!("runtime_jvm/input_stream_reader.rs"),
    ),
    (
        "src/jvm/int_stream.rs",
        include_str!("runtime_jvm/int_stream.rs"),
    ),
    (
        "src/jvm/int_summary_statistics.rs",
        include_str!("runtime_jvm/int_summary_statistics.rs"),
    ),
    ("src/jvm/integer.rs", include_str!("runtime_jvm/integer.rs")),
    (
        "src/jvm/iterator.rs",
        include_str!("runtime_jvm/iterator.rs"),
    ),
    (
        "src/jvm/linked_list.rs",
        include_str!("runtime_jvm/linked_list.rs"),
    ),
    ("src/jvm/list.rs", include_str!("runtime_jvm/list.rs")),
    (
        "src/jvm/list_iterator.rs",
        include_str!("runtime_jvm/list_iterator.rs"),
    ),
    ("src/jvm/long.rs", include_str!("runtime_jvm/long.rs")),
    (
        "src/jvm/long_stream.rs",
        include_str!("runtime_jvm/long_stream.rs"),
    ),
    (
        "src/jvm/long_summary_statistics.rs",
        include_str!("runtime_jvm/long_summary_statistics.rs"),
    ),
    ("src/jvm/map.rs", include_str!("runtime_jvm/map.rs")),
    ("src/jvm/math.rs", include_str!("runtime_jvm/math.rs")),
    (
        "src/jvm/number_stream.rs",
        include_str!("runtime_jvm/number_stream.rs"),
    ),
    ("src/jvm/object.rs", include_str!("runtime_jvm/object.rs")),
    ("src/jvm/objects.rs", include_str!("runtime_jvm/objects.rs")),
    (
        "src/jvm/optional.rs",
        include_str!("runtime_jvm/optional.rs"),
    ),
    (
        "src/jvm/optional_double.rs",
        include_str!("runtime_jvm/optional_double.rs"),
    ),
    (
        "src/jvm/optional_int.rs",
        include_str!("runtime_jvm/optional_int.rs"),
    ),
    (
        "src/jvm/optional_long.rs",
        include_str!("runtime_jvm/optional_long.rs"),
    ),
    (
        "src/jvm/output_stream.rs",
        include_str!("runtime_jvm/output_stream.rs"),
    ),
    (
        "src/jvm/output_stream_writer.rs",
        include_str!("runtime_jvm/output_stream_writer.rs"),
    ),
    (
        "src/jvm/partition.rs",
        include_str!("runtime_jvm/partition.rs"),
    ),
    (
        "src/jvm/past_arrays.rs",
        include_str!("runtime_jvm/past_arrays.rs"),
    ),
    ("src/jvm/path.rs", include_str!("runtime_jvm/path.rs")),
    (
        "src/jvm/pipeline.rs",
        include_str!("runtime_jvm/pipeline.rs"),
    ),
    (
        "src/jvm/print_stream.rs",
        include_str!("runtime_jvm/print_stream.rs"),
    ),
    (
        "src/jvm/print_writer.rs",
        include_str!("runtime_jvm/print_writer.rs"),
    ),
    (
        "src/jvm/priority_queue.rs",
        include_str!("runtime_jvm/priority_queue.rs"),
    ),
    ("src/jvm/queue.rs", include_str!("runtime_jvm/queue.rs")),
    ("src/jvm/radix.rs", include_str!("runtime_jvm/radix.rs")),
    ("src/jvm/random.rs", include_str!("runtime_jvm/random.rs")),
    ("src/jvm/reader.rs", include_str!("runtime_jvm/reader.rs")),
    (
        "src/jvm/red_black.rs",
        include_str!("runtime_jvm/red_black.rs"),
    ),
    (
        "src/jvm/reversed_list.rs",
        include_str!("runtime_jvm/reversed_list.rs"),
    ),
    ("src/jvm/scanned.rs", include_str!("runtime_jvm/scanned.rs")),
    ("src/jvm/scanner.rs", include_str!("runtime_jvm/scanner.rs")),
    ("src/jvm/set.rs", include_str!("runtime_jvm/set.rs")),
    ("src/jvm/short.rs", include_str!("runtime_jvm/short.rs")),
    (
        "src/jvm/sorted_set.rs",
        include_str!("runtime_jvm/sorted_set.rs"),
    ),
    ("src/jvm/sorting.rs", include_str!("runtime_jvm/sorting.rs")),
    ("src/jvm/stack.rs", include_str!("runtime_jvm/stack.rs")),
    ("src/jvm/stages.rs", include_str!("runtime_jvm/stages.rs")),
    (
        "src/jvm/standard_open_option.rs",
        include_str!("runtime_jvm/standard_open_option.rs"),
    ),
    ("src/jvm/stream.rs", include_str!("runtime_jvm/stream.rs")),
    (
        "src/jvm/stream_sources.rs",
        include_str!("runtime_jvm/stream_sources.rs"),
    ),
    (
        "src/jvm/strict_math.rs",
        include_str!("runtime_jvm/strict_math.rs"),
    ),
    ("src/jvm/string.rs", include_str!("runtime_jvm/string.rs")),
    (
        "src/jvm/string_builder.rs",
        include_str!("runtime_jvm/string_builder.rs"),
    ),
    (
        "src/jvm/string_reader.rs",
        include_str!("runtime_jvm/string_reader.rs"),
    ),
    (
        "src/jvm/string_writer.rs",
        include_str!("runtime_jvm/string_writer.rs"),
    ),
    (
        "src/jvm/sub_list.rs",
        include_str!("runtime_jvm/sub_list.rs"),
    ),
    ("src/jvm/sub_map.rs", include_str!("runtime_jvm/sub_map.rs")),
    ("src/jvm/system.rs", include_str!("runtime_jvm/system.rs")),
    ("src/jvm/tables.rs", include_str!("runtime_jvm/tables.rs")),
    ("src/jvm/throw.rs", include_str!("runtime_jvm/throw.rs")),
    (
        "src/jvm/throwable.rs",
        include_str!("runtime_jvm/throwable.rs"),
    ),
    ("src/jvm/tree.rs", include_str!("runtime_jvm/tree.rs")),
    (
        "src/jvm/tree_map.rs",
        include_str!("runtime_jvm/tree_map.rs"),
    ),
    (
        "src/jvm/tree_set.rs",
        include_str!("runtime_jvm/tree_set.rs"),
    ),
    ("src/jvm/utf8.rs", include_str!("runtime_jvm/utf8.rs")),
    ("src/jvm/views.rs", include_str!("runtime_jvm/views.rs")),
    ("src/jvm/writer.rs", include_str!("runtime_jvm/writer.rs")),
];

/// The functions of [`RUNTIME_JVM`] that change files (see
/// [`RUNTIME_JS_WRITES`]). A name stands for each function that has it:
/// `rt_open` is one of `FileOutputStream`, `FileWriter` and `PrintWriter`.
/// `rt_open_path` is only in `src/jvm/disk.rs`, which is private.
pub const RUNTIME_JVM_WRITES: &[&str] = &[
    "rt_open",
    "rt_open_with",
    "rt_open_path",
    "rt_create_new_file",
    "rt_mkdir",
    "rt_mkdirs",
    "rt_write",
    "rt_write_lines",
    "rt_write_string",
    "rt_new_buffered_writer",
    "rt_create_file",
    "rt_create_directory",
    "rt_create_directories",
];

/// The module of [`RUNTIME_GO`] the prompts describe only when the program
/// calls `fmt.Scan` or one of its forms ([`Program::library_calls`], issue
/// #312): every other program's prompt stays as it was, and recordings are
/// keyed by the prompt.
pub const RUNTIME_GO_SCAN: &str = "src/go/scan.rs";

/// The functions of [`RUNTIME_GO`] that change files (see
/// [`RUNTIME_JS_WRITES`]).
pub const RUNTIME_GO_WRITES: &[&str] = &[
    "rt_write_file",
    "rt_create",
    "rt_open_file",
    "rt_mkdir",
    "rt_mkdir_all",
];

/// Dependencies of every converted crate (all on the allowed list).
const CARGO_DEPENDENCIES: &str = "indexmap = { version = \"2\", features = [\"serde\"] }\n\
regex = \"1\"\n\
serde = { version = \"1\", features = [\"derive\"] }\n\
serde_json = { version = \"1\", features = [\"preserve_order\"] }\n";

/// Module names the skeleton itself uses or Rust reserves.
const RESERVED_MODULES: &[&str] = &[
    "main",
    "thrown",
    "lib",
    "std",
    "core",
    "alloc",
    "crate",
    // The safety checks read `process::` anywhere as `std::process`, so
    // `use crate::process::{..}` would stop the whole conversion; `fs::`
    // anywhere is `std::fs`, which model code may not use.
    "process",
    "fs",
    // Read as the macros wherever they stand (`names::REFUSED_NAMES`; the
    // others there are keywords, no module's name already).
    "include",
    "include_str",
    "include_bytes",
    "macro_rules",
    // Every language's runtime module, in every language's crate (issue
    // #99, Momus on PR #100): the crate check knows a runtime file by its
    // path alone, so a project module `c.ts` written as `src/c.rs` was
    // refused in a partial core as another language's runtime, and in a
    // whole conversion was let use `std::fs` as a runtime file.
    "js",
    "py",
    "c",
    "go",
    "jvm",
];

/// Python files that would name a module the same as a dependency or a
/// module Rust code commonly names (`regex`); the runtimes' names are in
/// [`RESERVED_MODULES`].
const RESERVED_PY_MODULES: &[&str] = &["indexmap", "serde", "serde_json", "regex"];

/// The runtime of a TS or Python crate, whose partial core check refuses
/// some names in a path or a `use` (issue #99). Modules and module-level
/// items take no such name ([`crate::crate_check::CoreRuntime::reserves`]):
/// the `use crate::env::{..}` the rules write for `env.ts` would stop a
/// partial conversion, and the model cannot change it. A whole conversion
/// gets the same names, so one project's names do not depend on the mode.
fn core_runtime(python: bool) -> crate::crate_check::CoreRuntime {
    if python {
        crate::crate_check::CoreRuntime::Py
    } else {
        crate::crate_check::CoreRuntime::Js
    }
}

/// What kind of code a slot holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SlotKind {
    Function,
    Method,
    Constructor,
    /// A constant whose value is not a literal: a function returning it.
    Constant,
    /// A constant some function changes (`seen.add(x)`): the function
    /// returns its initial value, and the value lives in a thread-local
    /// `<NAME>_STATE` (see [`shared_state_name`]).
    SharedConstant,
    /// The module's top-level statements: `module_init()`; with constants
    /// computed between them ([`ir::Const::in_order`]), the statements up
    /// to the next of those (`module_init()`, `module_init_2()` ..).
    ModuleInit,
    /// Python: the body of `if __name__ == "__main__":` in the entry file,
    /// `main_guard()`, which `main` runs after every module is loaded.
    EntryPoint,
}

/// A function the model writes (or the rules wrote).
#[derive(Debug, Clone)]
pub struct Slot {
    /// `ledger::Ledger::add`.
    pub id: String,
    pub module: String,
    pub ts_file: String,
    /// The type of the `impl` block, for methods and constructors.
    pub owner: Option<String>,
    pub name: String,
    /// The TypeScript name (`Ledger.add`, `parseArgs`).
    pub ts_name: String,
    /// The thread-local of a shared constant where the rules of TypeScript
    /// and Python gave it another name than [`shared_state_name`] does. C's
    /// has the number of the function's name.
    pub state: Option<String>,
    pub kind: SlotKind,
    /// `pub fn add(&mut self, tx: &Transaction)`; `None` when the model
    /// writes the signature too.
    pub signature: Option<String>,
    /// Why the rules left the signature to the model.
    pub unmapped: Option<String>,
    /// The TypeScript source of the function (or constant, or statements).
    pub ts_source: String,
    /// The TypeScript code writes files, so the Rust code may.
    pub writes_files: bool,
    /// TypeScript: the file-making calls of the code and where their
    /// permission bits come from, as the frontend recorded them (issue
    /// #41); the answer's `rt_` calls must pass them.
    pub file_modes: Vec<ir::FileMode>,
    /// A body the rules wrote; such slots never go to the model.
    pub rule_body: Option<String>,
    /// Python: the code calls `re.search`/`re.match` with a `$` that is
    /// not MULTILINE, which the answer must make through
    /// `py::re::search`/`py::re::match_` (issue #57, the frontend's
    /// `regex_helper_calls`).
    pub regex_helper: bool,
    /// What the prompt adds about this slot, a sentence each. Python: the
    /// patterns it uses that the rules wrote as statics of the module, and
    /// the runtime's `os.makedirs` (issue #182). TypeScript: the changes it
    /// makes to what a function gave it (issue #156), and how Node shows
    /// the values it prints (issue #268).
    pub hints: Vec<String>,
}

impl Slot {
    /// The stub: the signature with a `todo!()` body.
    pub fn stub(&self) -> Option<String> {
        if let Some(body) = &self.rule_body {
            return self.signature.as_ref().map(|s| format!("{s} {body}"));
        }
        self.signature
            .as_ref()
            .map(|s| format!("{s} {{\n    todo!()\n}}"))
    }
}

/// A Rust module of the skeleton.
#[derive(Debug, Clone)]
pub struct RustModule {
    pub name: String,
    pub ts_file: String,
    /// `use` lines, type declarations and literal constants.
    pub header: String,
    /// TypeScript and Python: what loading the module runs, in source
    /// order.
    pub inits: Vec<Init>,
}

/// A step of loading a module, which `main` runs.
#[derive(Debug, Clone)]
pub struct Init {
    /// `module_init()`, `lines()` for a constant's cell, or
    /// `SEEN_STATE.with(|_| ())`.
    pub code: String,
    /// The slot whose function must be written before `code` compiles: the
    /// thread-local after a function whose type the model decides.
    pub after: Option<String>,
}

/// The rules' output for one program.
#[derive(Debug, Clone)]
pub struct Skeleton {
    pub package: String,
    /// In fill order: a module comes after the modules it imports.
    pub modules: Vec<RustModule>,
    pub slots: Vec<Slot>,
    /// Constructs the rules could not convert, and why. Each one also
    /// shows up as an unmapped slot or a missing type.
    pub notes: Vec<String>,
    thrown: String,
    /// Type parameters of generic classes, by (module, Rust name), and
    /// whether each is a key in its class.
    impl_generics: BTreeMap<(String, String), Vec<(String, bool)>>,
    /// Python: the entry module, the file name `sys.argv[0]` ends with
    /// (`argparse`'s `prog`), and the modules Python loads for it in load
    /// order. `None` for TypeScript.
    python: Option<PythonEntry>,
    /// TypeScript: the name of the file `node` is given, when it is not
    /// `main.ts`, for `process.argv[1]`.
    script: Option<String>,
    /// C: the module with `main`. `None` for TypeScript and Python.
    c: Option<CEntry>,
    /// Go: the module of `package main` and the `init` functions.
    /// `None` for the other languages.
    go: Option<GoEntry>,
    /// Java: what `main` runs, and how each `impl` block starts. `None` for
    /// the other languages.
    java: Option<jvm_rules::JavaEntry>,
    /// C: c2rust's machine translation of a function, by slot id: shown
    /// to the model as a reference only, never put in the crate (stage 3
    /// decision 2). Empty for TypeScript and Python, and without c2rust.
    pub references: BTreeMap<String, String>,
    /// C: the project files each module includes, directly or through
    /// other project headers (the frontend's `Module::includes`), by Rust
    /// module name, for the prompt: `#define` values, prototypes and the
    /// fields of types the model writes are there. Go: the files of a
    /// package after its first (`RustModule::ts_file`), which one module
    /// holds. Empty for TypeScript and Python.
    pub includes: BTreeMap<String, Vec<String>>,
    /// TypeScript: the object types a `JSON.parse` result becomes, so the
    /// prompt names `js::json_as` or `js::json_as_declared` (issue #189).
    pub json_reads: JsonReads,
    /// The caps on the permission bits of what the program makes, which
    /// `main` hands the runtime first (issue #71, [`mode_caps`]). Unused
    /// for C.
    mode_caps: ModeCaps,
    /// Issue #72: why a cap was lifted ([`Skeleton::widen_mode_caps`]),
    /// one line per kind, for the report. Empty when none was.
    pub mode_caps_widened: Vec<String>,
    /// Go: the types the model writes that package variables' cells and
    /// states name (issue #104), by Rust module: [`Skeleton::render_alone`]
    /// puts an empty type in their place.
    model_types: Vec<(String, String)>,
    /// Every class the rules declared a struct for: (file, class name) to
    /// (Rust module, struct name). Partial conversion reads its records'
    /// fields there. Empty for C and Go.
    pub classes: BTreeMap<(String, String), (String, String)>,
    /// The project classes above the error classes, for the prompts.
    pub above: ClassesAbove,
    /// The line of the crate's root that lets rustc follow types that hold
    /// each other in a long chain or a large circle ([`recursion_limit`]).
    /// Empty for every other program, and for C and Go.
    pub recursion_limit: String,
}

/// The project classes above the error classes whose constructor the model
/// writes, each once with its source (issue #388): what a class inherits is
/// said there, maybe in a file the prompt does not show.
#[derive(Debug, Clone, Default)]
pub struct ClassesAbove {
    classes: Vec<ClassAbove>,
    /// The place in `classes` of the nearest one, by the constructor's slot.
    nearest: BTreeMap<String, usize>,
}

#[derive(Debug, Clone)]
pub struct ClassAbove {
    /// The file of the class.
    pub file: String,
    pub source: String,
    /// The place of the class above this one.
    above: Option<usize>,
}

impl ClassesAbove {
    /// How many bytes of these classes one prompt shows.
    pub const SHOWN_BYTES: usize = 256 << 10;

    /// The classes above those that `slots` construct, each once, without
    /// the ones the prompt has `already`; and how many more there are that
    /// [`ClassesAbove::SHOWN_BYTES`] leaves no place for.
    pub fn of(
        &self,
        slots: &[&Slot],
        already: impl Fn(&ClassAbove) -> bool,
    ) -> (Vec<&ClassAbove>, usize) {
        let (mut shown, mut more, mut bytes) = (Vec::new(), 0, 0);
        let mut met = BTreeSet::new();
        for slot in slots {
            let mut at = self.nearest.get(&slot.id).copied();
            // What is above a class that was met was met with it.
            while let Some(place) = at.filter(|place| met.insert(*place)) {
                let class = &self.classes[place];
                at = class.above;
                if already(class) {
                    continue;
                }
                if bytes + class.source.len() > Self::SHOWN_BYTES {
                    more += 1;
                    continue;
                }
                bytes += class.source.len();
                shown.push(class);
            }
        }
        (shown, more)
    }
}

/// How a C crate starts (see [`Skeleton::main_rs`]).
#[derive(Debug, Clone)]
struct CEntry {
    /// The Rust module of the file with `main`; `None` when there is none.
    module: Option<String>,
    /// `main` takes `argc` and `argv`.
    argv: bool,
    /// The program's calls of the functions in [`RUNTIME_C_ON_USE`]
    /// ([`Program::library_calls`]).
    library_calls: Vec<String>,
    /// The Rust module and name of each function of
    /// [`Program::before_main`], in that order.
    before_main: Vec<(String, String)>,
    /// The same for [`Program::at_exit`].
    at_exit: Vec<(String, String)>,
}

/// How a Go crate starts (see [`Skeleton::main_rs`]).
#[derive(Debug, Clone)]
struct GoEntry {
    /// The Rust module of `package main` with `func main`; `None` when
    /// there is none.
    module: Option<String>,
    /// The statements `main` runs first, imported packages first: each
    /// package's variables Go computes before `main` (`module::value()`,
    /// or `module::STATE.with(|_| ())` for one the code changes), then its
    /// `init` functions (`module::init()`).
    inits: Vec<String>,
    /// The program calls `fmt.Scan` or one of its forms
    /// ([`Program::library_calls`]).
    scans: bool,
}

/// How a Python crate starts (see [`Skeleton::main_rs`]).
#[derive(Debug, Clone)]
struct PythonEntry {
    /// The Rust module of the entry file; `None` when the program has
    /// none (nothing runs `main_guard`).
    module: Option<String>,
    script: String,
    /// Modules that the entry file loads, directly or not, imports first:
    /// `main` runs what loading them does ([`RustModule::inits`]).
    inits: Vec<String>,
    /// The program may add floats with the built-in `sum` (issue #188).
    float_sums: bool,
    /// The program names the built-in `input` (issue #250).
    inputs: bool,
    /// The minor version of the Python 3 the original runs with.
    minor: Option<u32>,
}

/// The minor version of the Python that ran the cases, else of the one that
/// read the sources (`python 3.12.3`).
fn python_minor(program: &Program) -> Option<u32> {
    let version = program
        .python
        .as_deref()
        .or_else(|| program.frontend.strip_prefix("python "))?;
    version.strip_prefix("3.")?.split('.').next()?.parse().ok()
}

/// The last part of the [`Placed::id`] of a model's `use` line
/// (`report::#use`).
pub const USE_ID: &str = "#use";

/// Code for one slot or helper in a rendered file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Placed {
    /// Slot id, or `module::helper` for a helper function.
    pub id: String,
    pub file: String,
    /// 1-based, inclusive.
    pub first_line: usize,
    pub last_line: usize,
}

/// Filled code: per slot id the whole function; per module the model's
/// helper items (keyed `fn name`, `struct Name`, `impl Trait for Name` ...)
/// and `use` lines; per (module, type) helper methods.
#[derive(Debug, Clone, Default)]
pub struct Filled {
    pub functions: BTreeMap<String, String>,
    pub items: BTreeMap<String, Vec<(String, String)>>,
    pub methods: BTreeMap<(String, String), Vec<(String, String)>>,
    pub uses: BTreeMap<String, BTreeSet<String>>,
}

impl Filled {
    /// Sets the code of a helper item, replacing one with the same key.
    pub fn set_item(&mut self, module: &str, key: &str, code: String) {
        let items = self.items.entry(module.to_string()).or_default();
        match items.iter_mut().find(|(k, _)| k == key) {
            Some(item) => item.1 = code,
            None => items.push((key.to_string(), code)),
        }
    }

    /// Sets the code of a helper method, replacing one with the same name.
    pub fn set_method(&mut self, module: &str, owner: &str, name: &str, code: String) {
        let methods = self
            .methods
            .entry((module.to_string(), owner.to_string()))
            .or_default();
        match methods.iter_mut().find(|(n, _)| n == name) {
            Some(method) => method.1 = code,
            None => methods.push((name.to_string(), code)),
        }
    }

    /// The code of a slot, helper item (`module::key`) or helper method
    /// (`module::Owner::name`).
    pub fn code(&self, id: &str) -> Option<&str> {
        if let Some(code) = self.functions.get(id) {
            return Some(code);
        }
        let (module, rest) = id.split_once("::")?;
        if let Some((_, code)) = self
            .items
            .get(module)
            .and_then(|items| items.iter().find(|(k, _)| k == rest))
        {
            return Some(code);
        }
        let (owner, name) = rest.split_once("::")?;
        self.methods
            .get(&(module.to_string(), owner.to_string()))
            .and_then(|m| m.iter().find(|(n, _)| n == name))
            .map(|(_, code)| code.as_str())
    }

    /// Whether the model's code holds this function, helper or method.
    pub fn contains(&self, id: &str) -> bool {
        if self.functions.contains_key(id) {
            return true;
        }
        let Some((module, rest)) = id.split_once("::") else {
            return false;
        };
        if self
            .items
            .get(module)
            .is_some_and(|items| items.iter().any(|(k, _)| k == rest))
        {
            return true;
        }
        rest.split_once("::").is_some_and(|(owner, name)| {
            self.methods
                .get(&(module.to_string(), owner.to_string()))
                .is_some_and(|methods| methods.iter().any(|(n, _)| n == name))
        })
    }

    /// Takes the model's code for `id` out (a function, helper item or
    /// method that keeps failing); returns whether there was any.
    pub fn remove(&mut self, id: &str) -> bool {
        let had = self.contains(id);
        self.functions.remove(id);
        let Some((module, rest)) = id.split_once("::") else {
            return had;
        };
        if let Some(items) = self.items.get_mut(module) {
            items.retain(|(k, _)| k != rest);
        }
        if let Some((owner, name)) = rest.split_once("::")
            && let Some(methods) = self
                .methods
                .get_mut(&(module.to_string(), owner.to_string()))
        {
            methods.retain(|(n, _)| n != name);
        }
        had
    }
}

/// The crate's files, relative path to content, and where each function is.
#[derive(Debug, Clone)]
pub struct Rendered {
    pub files: BTreeMap<String, String>,
    pub placed: Vec<Placed>,
}

impl Rendered {
    /// The slot or helper at a line of a file.
    pub fn at(&self, file: &str, line: usize) -> Option<&Placed> {
        self.placed
            .iter()
            .find(|p| p.file == file && p.first_line <= line && line <= p.last_line)
    }
}

/// Go package variables whose initial value calls a function but whose type
/// the rules cannot write, as `unsupported` entries for the Go frontend to
/// add (issue #55; `go_rules::UNCOMPUTED_PACKAGE_VARIABLE`).
pub fn go_uncomputed_package_variables(program: &Program) -> Vec<crate::ir::Unsupported> {
    go_rules::uncomputed_package_variables(program)
}

/// What the rules for Java cannot write and what the runtime does not have,
/// as `unsupported` entries (issue #344).
pub fn java_outside(program: &Program) -> Vec<crate::ir::Unsupported> {
    jvm_rules::outside(program)
}

pub use go_rules::UNCOMPUTED_PACKAGE_VARIABLE;
pub use mode_caps::{ModeCaps, REQUESTABLE_BITS, mode_caps};

/// The notes, a line each whatever the names, types and excerpts of the
/// source in them hold (issue #136): they are printed one to a line.
fn one_line_each(notes: Vec<String>) -> Vec<String> {
    notes.iter().map(|note| escape_controls(note)).collect()
}

/// Builds the skeleton of `program`; the crate and binary are `package`.
pub fn generate(program: &Program, package: &str) -> Skeleton {
    generate_as(program, package, false, types::UNNAMED_BYTES)
}

/// [`generate`] for a partial conversion (`suggest`, `convert --partial`):
/// the fields of TypeScript and Python types have ASCII names, the only
/// ones its plan takes ([`names::ascii`]). A whole conversion keeps `이름`.
/// Of a whole project, to choose functions from: nothing builds it.
pub fn generate_partial(program: &Program, package: &str) -> Skeleton {
    generate_as(program, package, true, types::SURVEY_UNNAMED_BYTES)
}

/// [`generate_partial`] of the functions chosen, the crate that is built.
pub fn generate_core(program: &Program, package: &str) -> Skeleton {
    generate_as(program, package, true, types::UNNAMED_BYTES)
}

fn generate_as(program: &Program, package: &str, partial: bool, unnamed_most: usize) -> Skeleton {
    if program.lang == "c" {
        return c_rules::generate(program, package);
    }
    if program.lang == "go" {
        return go_rules::generate(program, package);
    }
    if program.lang == "java" {
        return jvm_rules::generate(program, package);
    }
    let python = program.lang == "python";
    let (extension, suffix) = if python {
        (".py", "_py")
    } else {
        (".ts", "_ts")
    };
    let order = module_order(program);
    let mut modules_by_file = BTreeMap::new();
    let mut used = BTreeSet::new();
    for module in &program.modules {
        let mut name = names::module(module.file.trim_end_matches(extension));
        if RESERVED_MODULES.contains(&name.as_str())
            || (python && RESERVED_PY_MODULES.contains(&name.as_str()))
            || core_runtime(python).reserves(&name)
            || !names::is_plain_ident(&name)
        {
            name = format!("{name}{suffix}");
        }
        let name = names::unique(name, |n| used.contains(n));
        used.insert(name.clone());
        modules_by_file.insert(module.file.clone(), name);
    }
    let mut types = Types::new(program, modules_by_file.clone());
    types.ascii_fields = partial;
    types.unnamed_most = unnamed_most;
    types.declare_all();
    let mut notes = Vec::new();
    for ((file, ts_name), declared) in &types.declared {
        if let Some(Err(reason)) = &declared.result {
            notes.push(format!("{file}: {ts_name}: {reason}"));
        }
    }
    notes.append(&mut types.boxed);
    notes.append(&mut types.json_notes);

    let mut builder = Gen {
        program,
        types,
        modules_by_file: modules_by_file.clone(),
        slots: Vec::new(),
        notes,
        fn_names: BTreeMap::new(),
        impl_generics: BTreeMap::new(),
        shared: BTreeMap::new(),
        in_order: Vec::new(),
        used: BTreeSet::new(),
        states: BTreeMap::new(),
        pattern_names: vec![String::new(); program.regex_patterns.len()],
        class_states: BTreeMap::new(),
        above: ClassesAbove::default(),
        above_places: BTreeMap::new(),
        alike: BTreeMap::new(),
        python,
    };
    builder.name_values();
    let mut modules = Vec::new();
    for file in &order {
        let module = program.module(file).expect("ordered modules exist");
        modules.push(builder.module(module));
    }
    let thrown = if python {
        builder.thrown_py()
    } else {
        builder.thrown()
    };
    for u in &program.unsupported {
        builder.notes.push(format!(
            "{}:{}: 지원하지 않는 구문({}): {}",
            u.file, u.line, u.construct, u.excerpt
        ));
    }
    let python = python.then(|| builder.python_entry(&order));
    let mut classes = BTreeMap::new();
    for module in &program.modules {
        for item in &module.items {
            if let ir::Item::Class(class) = item {
                let key = (module.file.clone(), class.name.clone());
                if let Some(declared) = builder.types.declared.get(&key)
                    && matches!(declared.result, Some(Ok(_)))
                {
                    classes.insert(key, (declared.module.clone(), declared.name.clone()));
                }
            }
        }
    }
    Skeleton {
        package: package.to_string(),
        modules,
        json_reads: (builder.types.json.as_ref())
            .map(|j| j.reads.clone())
            .unwrap_or_default(),
        slots: builder.slots,
        notes: one_line_each(builder.notes),
        thrown,
        impl_generics: builder.impl_generics,
        script: match &program.entry {
            Some(entry) if python.is_none() => Some(file_name(entry)).filter(|f| f != "main.ts"),
            _ => None,
        },
        python,
        c: None,
        go: None,
        java: None,
        references: BTreeMap::new(),
        includes: BTreeMap::new(),
        mode_caps: mode_caps(program),
        mode_caps_widened: Vec::new(),
        model_types: Vec::new(),
        classes,
        above: builder.above,
        recursion_limit: recursion_limit(builder.types.depth),
    }
}

/// rustc gives up at 128 types inside each other when it looks for what a
/// value drops (E0320) and how large it is: 64 interfaces whose field is
/// `Next | null`. A release build looks into the library's types as well
/// and gives up sooner (E0275, issue #200): at 18 interfaces whose field is
/// a `Map` of the next, a `depth` of 36, and 240 of those levels took a
/// limit of 896. The attribute of the crate's root that raises the limit,
/// for a program more than half as deep as that.
fn recursion_limit(depth: usize) -> String {
    if depth <= 16 {
        return String::new();
    }
    format!("#![recursion_limit = \"{}\"]\n", 128 + depth * 4)
}

/// A Python method name in Rust: a dunder method is `py_` and its name
/// (`__str__` is `py_str`), a leading `_` goes (`_helper` is `helper`),
/// `process` is `process_`.
/// A TypeScript method's Rust name: snake case, renamed like every other
/// value name (`fs` gives `fs_`, `rtMkdir` gives `rt_mkdir_`), so the
/// answer check and the crate check read it the same way.
fn ts_method_name(name: &str) -> String {
    names::value(names::snake(name))
}

fn setter_name(property: &str) -> String {
    names::snake(&format!("set {property}"))
}

/// The Rust names of a class's methods, in the order of the source: a
/// setter's after the others are given, which keep theirs.
fn method_names(class: &ir::Class, python: bool) -> Vec<String> {
    let mut taken: BTreeSet<String> = BTreeSet::from(["new".to_string()]);
    let mut names = vec![String::new(); class.methods.len()];
    for setters in [false, true] {
        for (method, name) in class.methods.iter().zip(&mut names) {
            if (method.accessor == Some(ir::Accessor::Set)) != setters {
                continue;
            }
            let own = if python {
                python_method_name(&method.function.name)
            } else if setters {
                setter_name(&method.function.name)
            } else {
                ts_method_name(&method.function.name)
            };
            *name = names::unique(own, |n| taken.contains(n));
            taken.insert(name.clone());
        }
    }
    names
}

fn python_method_name(name: &str) -> String {
    match name.strip_prefix("__").and_then(|n| n.strip_suffix("__")) {
        Some(inner) if !inner.is_empty() => {
            names::escape(format!("py_{}", names::snake_plain(inner)))
        }
        _ => names::value(names::snake(name)),
    }
}

/// A field default the rules can write for Python (`0`, `0.0`, `None`,
/// `True`, `""`, `[]`, `{}`, `set()`, `Counter()` and
/// `field(default_factory=list)` and the like), or `None`.
fn rule_initializer_py(ty: &RTy, init: Option<&str>) -> Option<String> {
    let init = init.map(str::trim);
    let factory = init
        .and_then(|i| i.strip_prefix("field(default_factory="))
        .and_then(|r| r.strip_suffix(')'))
        .map(|f| format!("{}()", f.trim()));
    let init = factory.as_deref().or(init);
    match (ty, init) {
        (RTy::Option(..), None | Some("None")) => Some("None".into()),
        (RTy::I64, Some(i)) => i
            .replace('_', "")
            .parse::<i64>()
            .ok()
            .map(|v| v.to_string()),
        (RTy::F64, Some(i))
            if i.chars()
                .all(|c| c.is_ascii_digit() || "+-._eE".contains(c)) =>
        {
            i.replace('_', "")
                .parse::<f64>()
                .ok()
                .filter(|v| v.is_finite())
                .map(|v| format!("{v:?}"))
        }
        (RTy::Bool, Some("True")) => Some("true".into()),
        (RTy::Bool, Some("False")) => Some("false".into()),
        (RTy::Vec(_), Some("[]" | "list()")) => Some("Vec::new()".into()),
        (RTy::Map(..), Some("{}" | "dict()" | "OrderedDict()" | "collections.OrderedDict()")) => {
            Some("IndexMap::new()".into())
        }
        (RTy::Set(_), Some("set()")) => Some("IndexSet::new()".into()),
        (RTy::Counter(..), Some("Counter()" | "collections.Counter()")) => {
            Some("py::Counter::new()".into())
        }
        (RTy::Str, Some(_)) => rule_initializer(ty, init),
        _ => None,
    }
}

/// `main.py` of `app/main.py`.
fn file_name(path: &str) -> String {
    path.rsplit('/').next().unwrap_or(path).to_string()
}

/// Files `entry` loads, directly or not, in the order Python runs their
/// top-level code: a module's imports before it, each module once.
fn load_order(program: &Program, entry: &str) -> Vec<String> {
    fn visit(program: &Program, file: &str, done: &mut Vec<String>, seen: &mut BTreeSet<String>) {
        if !seen.insert(file.to_string()) {
            return;
        }
        if let Some(module) = program.module(file) {
            for import in &module.imports {
                if let Some(dep) = &import.file {
                    visit(program, dep, done, seen);
                }
            }
        }
        done.push(file.to_string());
    }
    let mut done = Vec::new();
    visit(program, entry, &mut done, &mut BTreeSet::new());
    done
}

/// Files in an order where imported modules come first.
fn module_order(program: &Program) -> Vec<String> {
    let mut done: Vec<String> = Vec::new();
    let mut visiting = BTreeSet::new();
    fn visit(
        program: &Program,
        file: &str,
        done: &mut Vec<String>,
        visiting: &mut BTreeSet<String>,
    ) {
        if done.iter().any(|f| f == file) || !visiting.insert(file.to_string()) {
            return;
        }
        // A name no module has (an import convert would have refused) is
        // left out rather than ordered.
        let Some(module) = program.module(file) else {
            return;
        };
        for import in &module.imports {
            if let Some(dep) = &import.file {
                visit(program, dep, done, visiting);
            }
        }
        done.push(file.to_string());
    }
    for module in &program.modules {
        visit(program, &module.file, &mut done, &mut visiting);
    }
    done
}

/// How many values one sentence of [`Gen::copy_hints`] names, and how many
/// sentences a slot has.
const COPY_VALUES: usize = 5;
const COPY_SENTENCES: usize = 8;

struct Gen<'p> {
    program: &'p Program,
    types: Types<'p>,
    modules_by_file: BTreeMap<String, String>,
    slots: Vec<Slot>,
    notes: Vec<String>,
    /// (file, TypeScript name) of functions and constants to their Rust
    /// name.
    fn_names: BTreeMap<(String, String), String>,
    impl_generics: BTreeMap<(String, String), Vec<(String, bool)>>,
    /// (file, TypeScript name) of constants kept in a thread-local, to
    /// the thread-local's name.
    shared: BTreeMap<(String, String), String>,
    /// The constants of the module being written that are
    /// computed at their place ([`ir::Const::in_order`]), by the line and
    /// column of their statement.
    in_order: Vec<((u32, u32), Init)>,
    /// (file, TypeScript name) of constants that change or are computed at
    /// their place, to the name of their thread-local.
    states: BTreeMap<(String, String), String>,
    /// The names of functions, constants and thread-locals that the module
    /// being written has or imports.
    used: BTreeSet<String>,
    /// Python: the static of each of the program's `regex_patterns`.
    pattern_names: Vec<String>,
    /// Python: the thread-local of each class attribute the program
    /// changes, by (file, class, attribute).
    class_states: BTreeMap<(String, String, String), String>,
    /// What [`Gen::show_above`] found, with the place of each class by
    /// (file, name).
    above: ClassesAbove,
    above_places: BTreeMap<(String, String), usize>,
    /// [`alike_below`] of the error classes, by (file, name).
    alike: BTreeMap<(String, String), bool>,
    python: bool,
}

/// A translated pattern as the prompt and the comments show it:
/// `` `LINE = re.compile('^\\d+$')` ``, on one line, cut at 160 characters.
fn shown_pattern(pattern: &ir::RegexPattern) -> String {
    let mut text = escape_controls(&pattern.source);
    if text.chars().count() > 160 {
        text = text.chars().take(160).collect::<String>() + "...";
    }
    match &pattern.name {
        Some(name) => format!("`{} = {text}`", escape_controls(name)),
        None => format!("`{text}`"),
    }
}

/// A name of the source inside a `/* ... */` of the outline: on one line,
/// and with nothing that ends the comment or begins one inside it (a
/// method `"a*/b"() {}`, issue #146).
fn in_a_block_comment(name: &str) -> String {
    escape_controls(name)
        .replace("*/", "* /")
        .replace("/*", "/ *")
}

/// The thread-local that holds a module constant functions change:
/// `seen` is `SEEN_STATE`. A C variable's is [`c_state_name`].
pub fn shared_state_name(ts_name: &str) -> String {
    format!("{}_STATE", names::screaming(ts_name))
}

/// The thread-local of a changed C variable, whose first value the function
/// `fn_name` gives. `count` and `Count` give one name: their functions are
/// `COUNT` and `COUNT2`, and the number goes with it (`COUNT2_STATE`, issue
/// #242).
fn c_state_name(fn_name: &str) -> String {
    format!("{fn_name}_STATE")
}

/// The thread-local `state` of a shared constant (`ts_name`, whose first
/// value the function `fn_name` gives) holding a `ty`.
fn shared_state_decl(ts_name: &str, state: &str, fn_name: &str, ty: &str) -> String {
    let shown = escape_controls(ts_name);
    format!(
        "thread_local! {{\n    /// `{shown}`, which functions change. Read it with `{state}.with_borrow(|v| ...)`, change it with `{state}.with_borrow_mut(|v| ...)`.\n    pub static {state}: std::cell::RefCell<{ty}> = std::cell::RefCell::new({fn_name}());\n}}"
    )
}

/// The thread-local cell that keeps `value()`, a `ty`, once computed.
fn cell_decl(cell: &str, value: &str, ty: &str) -> String {
    format!(
        "thread_local! {{\n    /// What `{value}()` gave, computed once.\n    static {cell}: std::cell::OnceCell<{ty}> = const {{ std::cell::OnceCell::new() }};\n}}\n"
    )
}

/// The thread-local that holds the function `value()` made, a `ty`: it runs
/// at the first use.
fn made_decl(cell: &str, value: &str, ty: &str) -> String {
    format!(
        "thread_local! {{\n    /// The function `{value}()` made, once.\n    pub static {cell}: {ty} = {value}();\n}}\n"
    )
}

/// The name of the function that computes the values of a destructuring's
/// names, `a_b_c` or `a_b_c_and_2_more`.
fn joined(rust: &[String]) -> String {
    let names: Vec<&str> = rust.iter().map(|n| names::bare(n)).collect();
    match names.len() {
        0..=3 => names.join("_"),
        n => format!("{}_and_{}_more", names[..3].join("_"), n - 3),
    }
}

/// The return type of a function with no parameters as written (`()`
/// without one); `None` when `code` is not such a function.
fn return_type_of(code: &str) -> Option<String> {
    let file: syn::File = syn::parse_str(code).ok()?;
    let syn::Item::Fn(f) = file.items.first()? else {
        return None;
    };
    if !f.sig.inputs.is_empty() || !f.sig.generics.params.is_empty() {
        return None;
    }
    match &f.sig.output {
        syn::ReturnType::Default => Some("()".to_string()),
        syn::ReturnType::Type(..) => {
            let sig = signature_of(code)?;
            let (_, ty) = sig.split_once("->")?;
            Some(ty.trim().to_string())
        }
    }
}

impl Slot {
    /// The thread-local that holds the value of a shared constant.
    pub fn state_name(&self) -> String {
        if let Some(state) = &self.state {
            return state.clone();
        }
        // By the file and not by the capitals of `name`: `값` has none, and
        // `값2` is a number all the same.
        if self.ts_file.ends_with(".c") || self.ts_file.ends_with(".h") {
            c_state_name(&self.name)
        } else {
            shared_state_name(&self.ts_name)
        }
    }

    /// For a shared constant whose type the model writes: the
    /// thread-local that goes after the model's function (`code`), typed
    /// by its return type.
    fn state_after(&self, code: &str) -> Option<String> {
        if self.kind != SlotKind::SharedConstant || self.signature.is_some() {
            return None;
        }
        let ty = return_type_of(code)?;
        let state = self.state_name();
        Some(shared_state_decl(&self.ts_name, &state, &self.name, &ty))
    }
}

/// Python calls that write, move or remove files. `open(` counts only with
/// a mode that writes (see [`writes_files`]).
const WRITE_CALLS_PY: &[&str] = &[
    ".write_text(",
    ".write_bytes(",
    ".mkdir(",
    ".unlink(",
    ".rmdir(",
    ".rename(",
    ".touch(",
    "os.remove(",
    "os.makedirs(",
    "os.mkdir(",
    "os.rename(",
    "os.replace(",
    "os.unlink(",
    "shutil.",
    "tempfile.",
];

/// Whether Python `source` writes, moves or removes files. TypeScript
/// takes the frontend's record instead ([`Gen::writes_files`]); there
/// `writeSync` to standard output or error (`js::stdout_write`) is no file
/// write, and every other descriptor stops the conversion (`openSync` is
/// outside v1).
fn writes_files(source: &str) -> bool {
    // `open(path, "w")`, `open(p, mode="a")`: any `w`, `a`, `x` or `+`
    // mode literal after an `open(`. Generous on purpose: the flag only
    // allows the Rust code to write.
    let opens_for_writing = source.split("open(").skip(1).any(|rest| {
        let call = rest.split(')').next().unwrap_or("");
        call.split(['"', '\'']).skip(1).step_by(2).any(|lit| {
            !lit.is_empty()
                && lit.len() <= 3
                && lit.chars().all(|c| "rwaxbt+".contains(c))
                && lit.chars().any(|c| "wax+".contains(c))
        })
    });
    opens_for_writing || WRITE_CALLS_PY.iter().any(|call| source.contains(call))
}

fn is_literal_const(c: &ir::Const) -> bool {
    !c.mutated
        && matches!(
            c.literal,
            Some(
                serde_json::Value::String(_)
                    | serde_json::Value::Number(_)
                    | serde_json::Value::Bool(_)
            )
        )
}

/// Whether `name` is one of the functions the rules write for a module's
/// top-level statements ([`Gen::inits`]).
fn is_module_init(name: &str) -> bool {
    name.strip_prefix("module_init").is_some_and(|rest| {
        rest.is_empty()
            || rest
                .strip_prefix('_')
                .is_some_and(|n| n.parse::<u32>().is_ok())
    })
}

impl Gen<'_> {
    /// Whether the code of a slot writes files. Python reads the source
    /// ([`writes_files`]); TypeScript takes the frontend's record of the
    /// `node:fs` calls that make files, found in the syntax tree (issue
    /// #47): a project method named `writeFileSync`, a comment or a string
    /// does not let the answer use the runtime's write functions. Every
    /// other TypeScript file change stops the conversion before any model
    /// call (`file operation outside the v1 range`), so the record is the
    /// whole list.
    fn writes_files(&self, source: &str, file_modes: &[ir::FileMode]) -> bool {
        if self.python {
            writes_files(source)
        } else {
            !file_modes.is_empty()
        }
    }

    /// Rust names of every function and constant, so imports and other
    /// modules can refer to them.
    fn name_values(&mut self) {
        // `struct N(..)` is a function `N` as well: `const n` is `N2`, in
        // every module, for one can import them both.
        let wrappers = self.types.wrappers();
        for module in &self.program.modules {
            let mut taken: BTreeSet<String> = BTreeSet::new();
            let mut numbers = names::Numbers::default();
            for item in &module.items {
                let mut name = match item {
                    Item::Function(f) => names::value(names::snake(&f.name)),
                    Item::Const(c)
                        if is_literal_const(c) || self.pattern_of(module, c).is_some() =>
                    {
                        names::screaming(&c.name)
                    }
                    Item::Const(c) => names::value(names::snake(&c.name)),
                    _ => continue,
                };
                let python = self.python;
                // `module_init_2` with a number after it (`module_init_22`)
                // is such a name again, a billion times over.
                if name != "module_init" && is_module_init(&name) {
                    name.push('_');
                }
                // So is `rt_open_`: the runtime reserves every name that
                // starts so.
                if name.starts_with("rt_") {
                    name = format!("n_{}", name.trim_end_matches('_'));
                }
                let runtime = core_runtime(python);
                let name = numbers.unique(name, "value", |n| {
                    taken.contains(n)
                        || wrappers.contains(n)
                        || is_module_init(n)
                        || (python && n == "main_guard")
                        || runtime.reserves(n)
                });
                taken.insert(name.clone());
                self.fn_names
                    .insert((module.file.clone(), item.name().to_string()), name);
            }
            self.name_states(module, &mut taken, &mut numbers);
            self.name_statics(module, taken, &mut numbers);
        }
    }

    /// Names the thread-locals of the constants that `module` changes or
    /// computes at their place. Two of them may ask for one name (`count`
    /// and `Count`, `Id.next` and `idNext`), and a literal may have it
    /// (`const COUNT_STATE = 1`): the later one gets a number (issues #240
    /// and #252).
    fn name_states(
        &mut self,
        module: &ir::Module,
        taken: &mut BTreeSet<String>,
        numbers: &mut names::Numbers<&'static str>,
    ) {
        let constants = |mutated: bool| {
            module.items.iter().filter_map(move |item| match item {
                Item::Const(c) if c.mutated == mutated => Some(c),
                _ => None,
            })
        };
        // One that nothing changes has a thread-local only where the rules
        // do not know its type.
        let computed = constants(false).filter(|c| c.in_order);
        for c in constants(true).chain(computed) {
            let name = shared_state_name(&c.name);
            let state = numbers.unique(name, "state", |n| taken.contains(n));
            taken.insert(state.clone());
            self.states
                .insert((module.file.clone(), c.name.clone()), state);
        }
    }

    /// The thread-local of the constant `name` of the module `file`.
    fn state(&self, file: &str, name: &str) -> String {
        self.states
            .get(&(file.to_string(), name.to_string()))
            .cloned()
            .unwrap_or_else(|| shared_state_name(name))
    }

    /// `name`, or `name` with a number where the module being written has
    /// such a name already.
    fn unused(&mut self, name: String) -> String {
        let name = names::unique(name, |n| self.used.contains(n));
        self.used.insert(name.clone());
        name
    }

    /// Python: names the statics the rules write for `module` besides its
    /// constants: the patterns not bound to a constant (`rx =
    /// re.compile(..)` on line 14 is `RX_LINE_14`, one of a class
    /// `PARSER_ITEM`), and the state of the class attributes the program
    /// changes (`Account._counter` is `ACCOUNT_COUNTER_STATE`).
    fn name_statics(
        &mut self,
        module: &ir::Module,
        mut taken: BTreeSet<String>,
        numbers: &mut names::Numbers<&'static str>,
    ) {
        for item in &module.items {
            if let Item::Const(c) = item {
                taken.insert(self.state(&module.file, &c.name));
            }
        }
        for item in &module.items {
            let Item::Class(class) = item else { continue };
            for field in class.fields.iter().filter(|f| f.mutated) {
                let name = shared_state_name(&format!("{}_{}", class.name, field.name));
                let name = numbers.unique(name, "state", |n| taken.contains(n));
                taken.insert(name.clone());
                self.class_states.insert(
                    (module.file.clone(), class.name.clone(), field.name.clone()),
                    name,
                );
            }
        }
        for (i, pattern) in self.program.regex_patterns.iter().enumerate() {
            if pattern.file != module.file {
                continue;
            }
            let bound = pattern.name.as_deref().unwrap_or("regex");
            let name = if pattern.constant {
                let key = (module.file.clone(), bound.to_string());
                self.fn_names.get(&key).cloned().unwrap_or_default()
            } else {
                let base = match &pattern.class {
                    Some(class) => names::screaming(&format!("{class}_{bound}")),
                    None => format!("{}_LINE_{}", names::screaming(bound), pattern.line),
                };
                // `RX_LINE_14_2`: `RX_LINE_142` would read as another line.
                std::iter::once(base.clone())
                    .chain((2..).map(|n| format!("{base}_{n}")))
                    .find(|n| !taken.contains(n))
                    .expect("an unused name")
            };
            taken.insert(name.clone());
            self.pattern_names[i] = name;
        }
    }

    /// The pattern the rules write for constant `c` of `module`: its place
    /// among the program's `regex_patterns`.
    fn pattern_of(&self, module: &ir::Module, c: &ir::Const) -> Option<usize> {
        self.program.regex_patterns.iter().position(|p| {
            p.constant && p.file == module.file && p.name.as_deref() == Some(c.name.as_str())
        })
    }

    /// The static of pattern `i` (issue #182).
    fn pattern_static(&self, i: usize) -> String {
        let pattern = &self.program.regex_patterns[i];
        let groups: Vec<String> = pattern
            .groups
            .iter()
            .map(|(name, i)| format!("({name:?}, {i})"))
            .collect();
        format!(
            "\n/// Python {} ({}, line {}), translated by the rules: call its methods (`crate::py::pattern`).\npub static {}: py::pattern::Pattern = py::pattern::Pattern::translated(\n    r\"{}\",\n    &[{}],\n    {},\n);\n",
            shown_pattern(pattern),
            escape_controls(&pattern.file),
            pattern.line,
            self.pattern_names[i],
            pattern.rust,
            groups.join(", "),
            pattern.repeats,
        )
    }

    /// What the prompt says where the code at the lines `here` of `file` waits
    /// for a promise or gives one (issue #269).
    fn wait_hint(&self, file: &str, here: impl Fn(&u32) -> bool) -> Option<String> {
        let mut waits = self.program.waits.iter();
        waits.any(|at| at.file == file && here(&at.line)).then(|| {
            "Everything here runs in order, without promises: an `async` function is a plain function that returns its value, `await f()`, `return f()` and `f()` are plain calls, and `f().catch(h)` handles the `Err` of that call. `readFile`, `writeFile`, `appendFile` and `mkdir` of `fs/promises` are the runtime functions of `readFileSync`, `writeFileSync`, `appendFileSync` and `mkdirSync`. An error of the last call that nothing catches ends the program with exit code 1.".to_string()
        })
    }

    /// What the prompt says where the code at the lines `here` of `file` changes
    /// what a function gave it, a copy in Rust (issue #156). The code can
    /// reach what it names from any module: the thread-locals and all
    /// fields are `pub`, `#name` ones too, and the frontend counts such a
    /// change as one of the object, so the code has it as `&mut`. A long
    /// program may name many: past the first few only their number is told.
    fn copy_hints(&self, file: &str, here: impl Fn(&u32) -> bool) -> Vec<String> {
        // One sentence for all the changes of what one function gives.
        let mut found: Vec<(&ir::CopyChange, Vec<u32>)> = Vec::new();
        for change in &self.program.copy_changes {
            if change.file != file || !here(&change.line) {
                continue;
            }
            let line = change.line;
            let same = found.iter_mut().find(|(first, _)| {
                let key = |c: &ir::CopyChange| (c.of_object, c.by_interface);
                (&first.from, &first.values, &first.of_params, key(first))
                    == (&change.from, &change.values, &change.of_params, key(change))
            });
            match same {
                Some((_, lines)) if lines.contains(&line) => {}
                Some((_, lines)) => lines.push(line),
                None => found.push((change, vec![line])),
            }
        }
        let at = |lines: &[u32]| {
            let list: Vec<String> = lines.iter().map(u32::to_string).collect();
            let lines = if list.len() == 1 { "line" } else { "lines" };
            format!("{lines} {}", list.join(", "))
        };
        let sentence = |(change, lines): (&ir::CopyChange, Vec<u32>)| {
            let from = escape_controls(&change.from);
            let mut places = Vec::new();
            let mut ways = Vec::new();
            for value in change.values.iter().take(COPY_VALUES) {
                places.push(format!("`{}`", escape_controls(&value.name)));
                let module = self.modules_by_file.get(&value.file);
                ways.push(format!(
                    "`crate::{}::{}.with_borrow_mut(|v| ...)`",
                    module.map_or("", String::as_str),
                    self.state(&value.file, &value.name)
                ));
            }
            if let Some(more @ 1..) = change.values.len().checked_sub(COPY_VALUES) {
                places.push(format!("{more} more"));
                ways.push(format!("the {more} more the same way"));
            }
            if change.of_object {
                places.push(format!("the object `{from}` is asked of"));
                ways.push(if change.by_interface {
                    "a method of that object's trait that takes the changed value".into()
                } else {
                    "`get_mut(..)`, `iter_mut()` or `&mut` on the field of that object that holds the value".into()
                });
            }
            for param in change.of_params.iter().take(COPY_VALUES) {
                let param = escape_controls(param);
                places.push(format!("what `{from}` is given as `{param}`"));
                ways.push(format!(
                    "`get_mut(..)`, `iter_mut()` or `&mut` on the argument for `{param}`"
                ));
            }
            if let Some(more @ 1..) = change.of_params.len().checked_sub(COPY_VALUES) {
                places.push(format!("{more} more arguments"));
                ways.push(format!("the {more} more the same way"));
            }
            format!(
                "`{from}` gives a copy here ({}); in the original the change stays in {}, as long as the value is still in there. Change it in its place ({}), not in what `{from}` gives.",
                at(&lines),
                places.join(" or "),
                ways.join("; ")
            )
        };
        let rest = found.split_off(found.len().min(COPY_SENTENCES));
        let mut sentences: Vec<String> = found.into_iter().map(sentence).collect();
        if !rest.is_empty() {
            let mut lines: Vec<u32> = rest.iter().flat_map(|(_, lines)| lines).copied().collect();
            lines.sort_unstable();
            lines.dedup();
            let functions = match rest.len() {
                1 => "1 other function gives".to_string(),
                n => format!("{n} other functions give"),
            };
            sentences.push(format!(
                "The same holds here for what {functions} ({}).",
                at(&lines)
            ));
        }
        sentences
    }

    /// What the prompt says about the values the code `here` prints with
    /// `console.log` and its like (issue #268).
    fn print_hint(&self, file: &str, here: impl Fn(&u32) -> bool) -> Option<String> {
        let prints = self.program.prints.iter();
        let prints: Vec<&ir::Print> = prints.filter(|p| p.file == file && here(&p.line)).collect();
        if prints.is_empty() {
            return None;
        }
        let lines: BTreeSet<u32> = prints.iter().map(|p| p.line).collect();
        let lines: Vec<String> = lines.iter().map(u32::to_string).collect();
        // Each shape once, with all the values that have it.
        let mut texts: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for s in prints.iter().flat_map(|p| &p.shapes) {
            let values = texts.entry(on_a_line(&s.shape)).or_default();
            values.insert(format!("`{}`", on_a_line(&s.text)));
        }
        let shapes: BTreeSet<String> = texts
            .into_iter()
            .map(|(shape, values)| format!("{} as `{shape}`", Vec::from_iter(values).join(", ")))
            .collect();
        let mut hint = format!(
            "The console calls in {} {} print something other than one text: write them as js::console_log(&js::format_log(&[..])) (js::console_error for error and warn), one js::Shown for each argument and for each item of `...x`.",
            if lines.len() == 1 { "line" } else { "lines" },
            lines.join(", "),
        );
        if !shapes.is_empty() {
            let shapes = Vec::from_iter(shapes).join("; ");
            hint.push_str(&format!(" Node shows {shapes}."));
        }
        Some(hint)
    }

    /// What the prompt says about the patterns the code at `spans` of
    /// `file`, one slot's, makes or uses, the copies it changes, the runtime
    /// functions of `os`, `os.path` and `time` it calls, the enums of other
    /// files it names, and the values it prints.
    fn hints<'s>(&self, file: &str, spans: impl IntoIterator<Item = &'s ir::Span>) -> Vec<String> {
        let spans: Vec<&ir::Span> = spans.into_iter().collect();
        let here = |line: &u32| {
            let mut spans = spans.iter();
            spans.any(|s| (s.line..=s.end_line).contains(line))
        };
        let calls: BTreeSet<&str> = self
            .program
            .modules
            .iter()
            .filter(|m| m.file == file)
            .flat_map(|m| &m.file_modes)
            .filter(|record| here(&record.line))
            .map(|record| record.call.as_str())
            .collect();
        let folders = calls.into_iter().filter_map(|call| match call {
            "os.mkdir" => Some("`os.mkdir(p, mode)` is `py::folders::rt_mkdir(&p, mode)`, with `None` for no mode; not `py::Path::rt_mkdir`, whose errors show the path otherwise.".to_string()),
            "os.makedirs" => Some("`os.makedirs(p, mode, exist_ok)` is `py::folders::rt_makedirs(&p, exist_ok, mode)`, with `None` for no mode; not `py::Path::rt_mkdir`, whose errors show the path otherwise.".to_string()),
            _ => None,
        });
        self.program
            .regex_patterns
            .iter()
            .zip(&self.pattern_names)
            .filter(|(p, _)| p.file == file && (here(&p.line) || p.uses.iter().any(here)))
            .map(|(p, name)| {
                format!(
                    "The pattern {} (line {}) is the static `{name}` the rules wrote: call its methods (`crate::py::pattern`), do not write that pattern again.",
                    shown_pattern(p),
                    p.line
                )
            })
            .chain(folders)
            .chain(self.wait_hint(file, here))
            .chain(self.copy_hints(file, here))
            .chain(self.system_calls(file, here))
            .chain(self.enum_values(file, here))
            .chain(self.print_hint(file, here))
            .collect()
    }

    /// Issue #271: what the members of enums of other files that the code
    /// `here` names are, one sentence for each enum.
    fn enum_values(&self, file: &str, here: impl Fn(&u32) -> bool) -> Vec<String> {
        let mut enums: Vec<((&str, &str), Vec<String>)> = Vec::new();
        for v in &self.program.enum_values {
            if v.file != file || !here(&v.line) {
                continue;
            }
            let key = (v.declared.as_str(), v.enum_name.as_str());
            let shown = format!("`{}` is {}", v.member, v.value);
            match enums.iter_mut().find(|(k, _)| *k == key) {
                Some((_, values)) if values.contains(&shown) => {}
                Some((_, values)) => values.push(shown),
                None => enums.push((key, vec![shown])),
            }
        }
        enums
            .into_iter()
            .map(|((declared, name), values)| {
                escape_controls(&format!(
                    "Of the enum `{name}` of `{declared}`, {}.",
                    values.join(", ")
                ))
            })
            .collect()
    }

    /// Issue #256: the runtime function of each `os.path`, `os.getcwd` and
    /// `time.sleep` call `here`, one line each.
    fn system_calls(&self, file: &str, here: impl Fn(&u32) -> bool) -> Vec<String> {
        let calls: BTreeSet<&str> = self
            .program
            .system_calls
            .iter()
            .filter(|c| c.file == file && here(&c.line))
            .map(|c| c.call.as_str())
            .collect();
        const PATH: &str = "It reads the path as written, `py::Path` does not; \
             a `Path` is given as `&py::str(&p)`.";
        const SLEEP: &str = "`time.sleep(s)` is `py::time::sleep(s)`; its error is Python's \
             for a negative `s`, so with a number that is not negative it may use expect. \
             It flushes nothing: `sys.stdout.flush()` and `print(.., flush=True)` are \
             `py::time::stdout::flush()` after the text is written.";
        calls
            .into_iter()
            .filter_map(|call| {
                let (python, rust) = match call {
                    "os.path.exists" => ("(p)", "exists(&p)"),
                    "os.path.isfile" => ("(p)", "is_file(&p)"),
                    "os.path.isdir" => ("(p)", "is_dir(&p)"),
                    "os.path.join" => ("(a, b, c)", "join(&a, &[&b, &c])"),
                    "os.path.split" => ("(p)", "split(&p)"),
                    "os.path.dirname" => ("(p)", "dirname(&p)"),
                    "os.path.basename" => ("(p)", "basename(&p)"),
                    "os.path.splitext" => ("(p)", "splitext(&p)"),
                    "os.path.normpath" => ("(p)", "normpath(&p)"),
                    "os.path.abspath" => ("(p)", "env::abspath(&p)"),
                    "os.path.getsize" => ("(p)", "env::getsize(&p)"),
                    "os.getcwd" => {
                        return Some("`os.getcwd()` is `py::ospath::env::getcwd()`.".to_string());
                    }
                    "time.sleep" => return Some(SLEEP.to_string()),
                    _ => return None,
                };
                Some(format!("`{call}{python}` is `py::ospath::{rust}`. {PATH}"))
            })
            .collect()
    }

    /// Python: the thread-locals of the attributes of `class` the program
    /// changes (issue #182). They stand apart from the struct, so also
    /// when the rules leave the class to the model.
    fn class_state(&mut self, module: &ir::Module, rust_mod: &str, class: &ir::Class) -> String {
        let mut code = String::new();
        for field in class.fields.iter().filter(|f| f.mutated) {
            let key = (module.file.clone(), class.name.clone(), field.name.clone());
            let Some(state) = self.class_states.get(&key) else {
                continue;
            };
            let shown = format!("{}.{}", class.name, field.name);
            let value = self
                .types
                .value(
                    &field.ty,
                    &module.file,
                    rust_mod,
                    &names::pascal(&field.name),
                )
                .ok()
                .and_then(|ty| {
                    let init = field.initializer.as_deref();
                    let value = match &ty {
                        RTy::Str => serde_json::from_str::<String>(init?)
                            .ok()
                            .map(|s| format!("{s:?}.to_string()")),
                        _ => rule_initializer_py(&ty, init),
                    };
                    Some((ty.owned(), value?))
                });
            let Some((ty, value)) = value else {
                self.notes.push(format!(
                    "{}: 바뀌는 클래스 속성 {shown}의 처음 값을 규칙이 쓰지 못했습니다",
                    module.file
                ));
                continue;
            };
            let _ = write!(
                code,
                "\nthread_local! {{\n    /// Python class attribute `{shown}`, which the program changes: one value for the class, its objects and its subclasses (`self.{}` reads it too). Read it with `{state}.with_borrow(|v| ...)`, change it with `{state}.with_borrow_mut(|v| ...)`; another module names it `crate::{rust_mod}::{state}`.\n    pub static {state}: std::cell::RefCell<{ty}> = std::cell::RefCell::new({value});\n}}\n",
                field.name,
            );
        }
        code
    }

    /// What `name`, imported from the project file `dep`, brings into a
    /// module: its type, its value or, when a TypeScript type and value
    /// share the name (issue #144), both. And whether it is a type the
    /// rules could not declare, which is left out. `taken` holds the
    /// module's own names of functions and constants: TypeScript has
    /// `Color` and `color` side by side, Rust one `color`, so the imported
    /// one gets another name there, told in the notes.
    fn imported(
        &mut self,
        module: &ir::Module,
        dep: &str,
        name: &ir::ImportedName,
        taken: &mut BTreeMap<String, String>,
    ) -> (Vec<String>, bool) {
        let key = (dep.to_string(), name.name.clone());
        let part = |rust: &String, local: String| {
            if name.alias == name.name || local == *rust {
                rust.clone()
            } else {
                format!("{rust} as {local}")
            }
        };
        let ty = self.types.declared.get(&key);
        // `import type { Color }` cannot use the value.
        let value = self
            .fn_names
            .get(&key)
            .filter(|_| ty.is_none() || !name.type_only);
        let refused = ty.is_some_and(|ty| matches!(ty.result, Some(Err(_))));
        let mut parts = Vec::new();
        if let Some(ty) = ty
            && !refused
        {
            parts.push(part(&ty.name, names::pascal(&name.alias)));
        }
        let mut values = Vec::new();
        if let Some(rust) = value {
            let constant = |c: char| c.is_uppercase() || c == '_' || c.is_ascii_digit();
            let local = if name.alias == name.name {
                rust.clone()
            } else if rust.chars().all(constant) {
                names::screaming(&name.alias)
            } else {
                names::value(names::snake(&name.alias))
            };
            values.push((rust.clone(), local));
            // A constant kept in a thread-local comes with it.
            values.extend(self.shared.get(&key).map(|s| (s.clone(), s.clone())));
        }
        // A class brings its static fields, which are constants and
        // functions of its module (`Id.next`, issue #156).
        if !name.type_only
            && let Some(Item::Class(class)) = self.program.item(dep, &name.name)
        {
            let of_class = format!("{}.", class.name);
            let items = self.program.module(dep).map_or(&[][..], |m| &m.items);
            for item in items {
                let exported = match item {
                    Item::Const(c) => c.exported,
                    Item::Function(f) => f.exported,
                    _ => false,
                };
                if !exported || !item.name().starts_with(&of_class) {
                    continue;
                }
                let key = (dep.to_string(), item.name().to_string());
                let names = [self.fn_names.get(&key), self.shared.get(&key)];
                values.extend(names.into_iter().flatten().map(|n| (n.clone(), n.clone())));
            }
        }
        for (rust, local) in values {
            let from = format!("{dep}:{rust}");
            let clash = |n: &str| !self.python && taken.get(n).is_some_and(|f| *f != from);
            let free = names::unique(local.clone(), clash);
            if free != local {
                self.notes.push(format!(
                    "{}: {dep}에서 가져오는 {}: Rust 이름 {local}이(가) 이 모듈에 이미 있어 값은 {free}로 가져옵니다",
                    module.file, name.name
                ));
            }
            parts.push(if free == rust {
                rust
            } else {
                format!("{rust} as {free}")
            });
            taken.insert(free, from);
        }
        (parts, refused)
    }

    fn module(&mut self, module: &ir::Module) -> RustModule {
        let rust_mod = self.modules_by_file[&module.file].clone();
        let runtime = if self.python { "py" } else { "js" };
        let mut header = format!(
            "//! Converted from `{}` by rustport.\n\nuse std::rc::Rc;\n\nuse indexmap::{{IndexMap, IndexSet}};\n\nuse crate::{runtime};\nuse crate::thrown::Exception;\n",
            escape_controls(&module.file)
        );
        // The module's own functions and constants, and as they come the
        // imported ones, by the Rust name (see `imported`).
        let mut taken = BTreeMap::new();
        for item in &module.items {
            let key = (module.file.clone(), item.name().to_string());
            if let (Item::Function(_) | Item::Const(_), Some(name)) =
                (item, self.fn_names.get(&key))
            {
                taken.insert(name.clone(), String::new());
            }
            if let Some(state) = self.states.get(&key) {
                taken.insert(state.clone(), String::new());
            }
        }
        for import in &module.imports {
            let Some(dep) = &import.file else { continue };
            let Some(dep_mod) = self.modules_by_file.get(dep).cloned() else {
                continue;
            };
            let mut parts = Vec::new();
            for name in &import.names {
                match name.name.as_str() {
                    "*" => {
                        let _ = writeln!(
                            header,
                            "use crate::{dep_mod} as {};",
                            names::value(names::snake(&name.alias))
                        );
                    }
                    "default" => self.notes.push(format!(
                        "{}: 기본(default) import는 지원하지 않습니다: {}",
                        module.file, import.from
                    )),
                    _ => {
                        let (found, refused) = self.imported(module, dep, name, &mut taken);
                        // A type the rules could not declare: there is
                        // nothing to import (the reason is in the notes
                        // already).
                        if refused {
                            self.notes.push(format!(
                                "{}: {}에서 가져오는 {}는 규칙이 옮기지 못한 타입이라 가져오지 않습니다",
                                module.file, import.from, name.name
                            ));
                        } else if found.is_empty() {
                            self.notes.push(format!(
                                "{}: {}에서 가져오는 {}를 찾지 못했습니다",
                                module.file, import.from, name.name
                            ));
                        }
                        parts.extend(found);
                    }
                }
            }
            if !parts.is_empty() {
                parts.sort();
                parts.dedup();
                let _ = writeln!(header, "use crate::{dep_mod}::{{{}}};", parts.join(", "));
            }
        }
        header.push('\n');
        self.used = taken.into_keys().collect();
        for item in &module.items {
            self.item(module, &rust_mod, item, &mut header);
        }
        for (i, pattern) in self.program.regex_patterns.iter().enumerate() {
            if pattern.file == module.file && !pattern.constant {
                header.push_str(&self.pattern_static(i));
            }
        }
        if let Some(decls) = self.types.decls.get(&rust_mod) {
            for decl in decls {
                header.push_str(&decl.code(self.python));
                header.push('\n');
            }
        }
        let inits = self.inits(module, &rust_mod);
        if let Some(guard) = &module.main_guard
            && self.entry_file().as_deref() == Some(module.file.as_str())
        {
            self.slots.push(Slot {
                state: None,
                id: format!("{rust_mod}::main_guard"),
                module: rust_mod.clone(),
                ts_file: module.file.clone(),
                owner: None,
                name: "main_guard".into(),
                ts_name: "if __name__ == \"__main__\":".into(),
                kind: SlotKind::EntryPoint,
                signature: Some("pub fn main_guard()".into()),
                unmapped: None,
                writes_files: writes_files(&guard.source),
                file_modes: Vec::new(),
                regex_helper: self.regex_helper(&module.file, &guard.span),
                hints: self.hints(&module.file, [&guard.span]),
                ts_source: guard.source.clone(),
                rule_body: None,
            });
        }
        RustModule {
            name: rust_mod,
            ts_file: module.file.clone(),
            header,
            inits,
        }
    }

    /// What loading `module` runs, in source order: its top-level
    /// statements, a slot for each run of them, and between the runs the
    /// constants computed at their place ([`ir::Const::in_order`], issue
    /// #155). Most modules have one run, `module_init`.
    fn inits(&mut self, module: &ir::Module, rust_mod: &str) -> Vec<Init> {
        let mut computed = std::mem::take(&mut self.in_order).into_iter().peekable();
        let mut inits = Vec::new();
        let mut runs: Vec<&[ir::Snippet]> = Vec::new();
        let mut rest = module.statements.as_slice();
        loop {
            let place = |s: &ir::Snippet| (s.span.line, s.span.column);
            let before = rest.first().map(place);
            while let Some((_, init)) =
                computed.next_if(|(at, _)| before.is_none_or(|before| *at <= before))
            {
                inits.push(init);
            }
            if rest.is_empty() {
                break;
            }
            let next = computed.peek().map(|(at, _)| *at);
            let run = rest.partition_point(|s| next.is_none_or(|next| place(s) < next));
            let name = match runs.len() {
                0 => "module_init".to_string(),
                n => format!("module_init_{}", n + 1),
            };
            inits.push(Init {
                code: format!("{name}()"),
                after: None,
            });
            runs.push(&rest[..run]);
            rest = &rest[run..];
        }
        let whole = runs.len() == 1;
        for (i, run) in runs.into_iter().enumerate() {
            let name = match i {
                0 => "module_init".to_string(),
                i => format!("module_init_{}", i + 1),
            };
            let lines = (
                run.first().map_or(0, |s| s.span.line),
                run.last().map_or(0, |s| s.span.end_line),
            );
            let source: Vec<&str> = run.iter().map(|s| s.source.as_str()).collect();
            let source = source.join("\n");
            let file_modes: Vec<ir::FileMode> = module
                .file_modes
                .iter()
                .filter(|m| whole || (lines.0..=lines.1).contains(&m.line))
                .cloned()
                .collect();
            self.slots.push(Slot {
                state: None,
                id: format!("{rust_mod}::{name}"),
                module: rust_mod.to_string(),
                ts_file: module.file.clone(),
                owner: None,
                signature: Some(format!("pub fn {name}()")),
                name,
                ts_name: if whole {
                    "(top-level statements)".into()
                } else {
                    format!("(top-level statements, lines {}-{})", lines.0, lines.1)
                },
                kind: SlotKind::ModuleInit,
                unmapped: None,
                writes_files: self.writes_files(&source, &file_modes),
                file_modes,
                regex_helper: run.iter().any(|s| self.regex_helper(&module.file, &s.span)),
                hints: self.hints(&module.file, run.iter().map(|s| &s.span)),
                ts_source: source,
                rule_body: None,
            });
        }
        inits
    }

    fn item(&mut self, module: &ir::Module, rust_mod: &str, item: &Item, header: &mut String) {
        match item {
            Item::Function(f) => {
                let name = self.fn_names[&(module.file.clone(), f.name.clone())].clone();
                let slot =
                    self.function_slot(module, rust_mod, None, &name, f, SlotKind::Function, None);
                self.slots.push(slot);
            }
            Item::Const(c) => self.constant(module, rust_mod, c, header),
            Item::Class(c) => {
                header.push_str(&self.class_state(module, rust_mod, c));
                self.class(module, rust_mod, c);
            }
            Item::TypeAlias(_) | Item::Interface(_) | Item::Enum(_) => {}
        }
    }

    fn constant(
        &mut self,
        module: &ir::Module,
        rust_mod: &str,
        c: &ir::Const,
        header: &mut String,
    ) {
        if let Some(first) = c.pattern.first() {
            if *first == c.name {
                self.destructured(module, rust_mod, c, header);
            }
            return;
        }
        if let Some(i) = self.pattern_of(module, c) {
            header.push_str(&self.pattern_static(i));
            return;
        }
        let name = self.fn_names[&(module.file.clone(), c.name.clone())].clone();
        // A literal the program assigns over (Python's `global X`, `X += 1`
        // at the top level, a TypeScript `let`) cannot be a `const`.
        let literal = if c.mutated { None } else { c.literal.as_ref() };
        // A static field: which class it is of.
        if literal.is_some() && !self.python && c.name.contains('.') {
            let _ = writeln!(header, "/// TypeScript `{}`.", escape_controls(&c.name));
        }
        match literal {
            Some(serde_json::Value::String(s)) => {
                let _ = writeln!(header, "pub const {name}: &str = {s:?};");
                return;
            }
            // Python keeps `int` and `float` apart (`5` and `5.0`).
            Some(serde_json::Value::Number(n))
                if self.python && !n.is_f64() && n.as_i64().is_some() =>
            {
                let value = n.as_i64().unwrap_or_default();
                let _ = writeln!(header, "pub const {name}: i64 = {value};");
                return;
            }
            Some(serde_json::Value::Number(n)) => {
                let value = n.as_f64().unwrap_or(f64::NAN);
                let _ = writeln!(header, "pub const {name}: f64 = {value:?};");
                return;
            }
            Some(serde_json::Value::Bool(b)) => {
                let _ = writeln!(header, "pub const {name}: bool = {b};");
                return;
            }
            _ => {}
        }
        // A constant holding a function is that function. A `let` that
        // holds one function after another is a state like any other, and
        // one made at its place is made once (below).
        let function_type = match &c.ty {
            Type::Function {
                params,
                returns,
                throws,
            } if !c.mutated && !c.in_order => Some((params.clone(), (**returns).clone(), *throws)),
            _ => None,
        };
        if let Some((params, returns, throws)) = function_type {
            let f = ir::Function {
                name: c.name.clone(),
                exported: c.exported,
                type_params: vec![],
                params,
                returns,
                generator: false,
                is_async: false,
                arrow: true,
                throws,
                snippet: c.snippet.clone(),
                raises: vec![],
                throws_because: vec![],
                observed_returns: vec![],
                decorators: vec![],
                machine_translation: None,
                file_modes: c.file_modes.clone(),
                returns_fresh: false,
                returns_kept: false,
                may_be_nil: false,
                reentrant: false,
                jvm: None,
            };
            let slot =
                self.function_slot(module, rust_mod, None, &name, &f, SlotKind::Function, None);
            self.slots.push(slot);
            return;
        }
        let hint = names::pascal(&c.name);
        let ty = self.types.value(&c.ty, &module.file, rust_mod, &hint);
        let place = (c.snippet.span.line, c.snippet.span.column);
        // Computed once, at its place: a cell keeps the value (issue #155).
        if c.in_order
            && !c.mutated
            && let Ok(ty) = &ty
        {
            // `r#match` in a longer name is `match`.
            let value = self.unused(format!("init_value_of_{}", names::bare(&name)));
            let cell = self.unused(format!("{}_CELL", names::bare(&name).to_uppercase()));
            // What a call made (`memoize(..)`) is a function like any other
            // for the code that calls it (issue #239).
            if let (RTy::Fn(args, ret), Type::Function { params, .. }) = (ty, &c.ty) {
                let mut taken = Vec::new();
                for p in params {
                    let p = names::unique(names::value(names::snake(&p.name)), |n| {
                        taken.iter().any(|t| t == n)
                    });
                    taken.push(p);
                }
                let typed = taken.iter().zip(args).map(|(p, ty)| format!("{p}: {ty}"));
                let _ = write!(
                    header,
                    "\n{}\n/// {} `{}`, made once, at its place among the top-level statements (`src/main.rs`).\npub fn {name}({}){} {{\n    {cell}.with(|made| made.clone())({})\n}}\n",
                    made_decl(&cell, &value, &ty.owned()),
                    if self.python { "Python" } else { "TypeScript" },
                    escape_controls(&c.name),
                    typed.collect::<Vec<_>>().join(", "),
                    types::arrow(ret),
                    taken.join(", "),
                );
                self.in_order.push((
                    place,
                    Init {
                        code: format!("{cell}.with(|_| ())"),
                        after: None,
                    },
                ));
                let ty = ty.owned();
                self.slots
                    .push(self.value_slot(module, rust_mod, c, value, c.name.clone(), &ty));
                return;
            }
            let ty = ty.owned();
            let _ = write!(
                header,
                "\n{}\n/// {} `{}`, computed at its place among the top-level statements (`src/main.rs`).\npub fn {name}() -> {ty} {{\n    {cell}.with(|cell| cell.get_or_init({value}).clone())\n}}\n",
                cell_decl(&cell, &value, &ty),
                if self.python { "Python" } else { "TypeScript" },
                escape_controls(&c.name),
            );
            self.in_order.push((
                place,
                Init {
                    code: format!("{name}()"),
                    after: None,
                },
            ));
            self.slots
                .push(self.value_slot(module, rust_mod, c, value, c.name.clone(), &ty));
            return;
        }
        // Read through a function, a constant that code changes would
        // start over at every read; it is kept in a thread-local instead,
        // which the function only fills. Without a Rust type the model
        // writes the function, and the thread-local follows its return
        // type ([`Skeleton::render`]); so does one computed at its place.
        let state = self.state(&module.file, &c.name);
        let kind = if c.mutated || c.in_order {
            self.shared
                .insert((module.file.clone(), c.name.clone()), state.clone());
            SlotKind::SharedConstant
        } else {
            SlotKind::Constant
        };
        let plain = matches!(&ty, Ok(RTy::Str | RTy::F64 | RTy::Bool));
        let (signature, unmapped) = match ty {
            Ok(ty) => {
                if c.mutated {
                    header.push('\n');
                    header.push_str(&shared_state_decl(&c.name, &state, &name, &ty.owned()));
                    header.push('\n');
                }
                (Some(format!("pub fn {name}() -> {}", ty.owned())), None)
            }
            Err(reason) => (None, Some(reason)),
        };
        if let Some(reason) = &unmapped {
            self.notes.push(format!(
                "{}: 상수 {}의 타입을 정하지 못해 모델이 함수 전체를 씁니다: {reason}",
                module.file, c.name
            ));
        }
        if c.in_order {
            self.in_order.push((
                place,
                Init {
                    code: format!("{state}.with(|_| ())"),
                    after: signature.is_none().then(|| format!("{rust_mod}::{name}")),
                },
            ));
        }
        // The first value of a reassigned literal is written by the rules
        // (a TypeScript one of a plain type: `let mode: Mode = "a"` is a
        // variant of an enum).
        let rule_body = if (self.python || plain) && c.mutated && signature.is_some() {
            match &c.literal {
                Some(serde_json::Value::String(s)) => {
                    Some(format!("{{\n    {s:?}.to_string()\n}}"))
                }
                Some(serde_json::Value::Number(n))
                    if self.python && !n.is_f64() && n.as_i64().is_some() =>
                {
                    Some(format!("{{\n    {}\n}}", n.as_i64().unwrap_or_default()))
                }
                Some(serde_json::Value::Number(n)) => {
                    Some(format!("{{\n    {:?}\n}}", n.as_f64().unwrap_or(f64::NAN)))
                }
                Some(serde_json::Value::Bool(b)) => Some(format!("{{\n    {b}\n}}")),
                _ => None,
            }
        } else {
            None
        };
        let state = (state != shared_state_name(&c.name)).then_some(state);
        self.slots.push(Slot {
            id: format!("{rust_mod}::{name}"),
            module: rust_mod.to_string(),
            ts_file: module.file.clone(),
            owner: None,
            name,
            ts_name: c.name.clone(),
            state,
            kind,
            signature,
            unmapped,
            ts_source: c.snippet.source.clone(),
            writes_files: self.writes_files(&c.snippet.source, &c.file_modes),
            file_modes: c.file_modes.clone(),
            rule_body,
            regex_helper: self.regex_helper(&module.file, &c.snippet.span),
            hints: self.hints(&module.file, [&c.snippet.span]),
        });
    }

    /// The slot that computes a constant's cell (`c` alone, or
    /// the names of its destructuring as a tuple).
    fn value_slot(
        &self,
        module: &ir::Module,
        rust_mod: &str,
        c: &ir::Const,
        name: String,
        ts_name: String,
        ty: &str,
    ) -> Slot {
        Slot {
            state: None,
            id: format!("{rust_mod}::{name}"),
            module: rust_mod.to_string(),
            ts_file: module.file.clone(),
            owner: None,
            signature: Some(format!("pub fn {name}() -> {ty}")),
            name,
            ts_name,
            kind: SlotKind::Constant,
            unmapped: None,
            ts_source: c.snippet.source.clone(),
            writes_files: self.writes_files(&c.snippet.source, &c.file_modes),
            file_modes: c.file_modes.clone(),
            rule_body: None,
            regex_helper: self.regex_helper(&module.file, &c.snippet.span),
            hints: self.hints(&module.file, [&c.snippet.span]),
        }
    }

    /// The names of a top-level destructuring (issue #155), `first` the
    /// first of them: the model writes one function that computes them all
    /// as a tuple, a cell keeps it, and the rules write a function for
    /// each name, whose state starts from it when code changes the name.
    /// Without a Rust type for one of them there is no such tuple: all are
    /// left out with the reason.
    fn destructured(
        &mut self,
        module: &ir::Module,
        rust_mod: &str,
        first: &ir::Const,
        header: &mut String,
    ) {
        let bound: Vec<&ir::Const> = first
            .pattern
            .iter()
            .filter_map(|name| {
                module.items.iter().find_map(|item| match item {
                    Item::Const(c) if c.name == *name => Some(c),
                    _ => None,
                })
            })
            .collect();
        let shown = first.pattern.join(", ");
        let mut types = Vec::new();
        for c in &bound {
            match self
                .types
                .value(&c.ty, &module.file, rust_mod, &names::pascal(&c.name))
            {
                Ok(ty) => types.push(ty.owned()),
                Err(reason) => {
                    self.notes.push(format!(
                        "{}: 최상위 구조 분해({shown})의 {} 타입을 정하지 못해 묶은 이름을 모두 옮기지 못했습니다: {reason}",
                        module.file, c.name
                    ));
                    for c in &bound {
                        self.fn_names.remove(&(module.file.clone(), c.name.clone()));
                    }
                    return;
                }
            }
        }
        let rust: Vec<String> = bound
            .iter()
            .map(|c| self.fn_names[&(module.file.clone(), c.name.clone())].clone())
            .collect();
        let value = self.unused(format!("init_values_of_{}", joined(&rust)));
        let cell = self.unused(format!("{}_VALUES", joined(&rust).to_uppercase()));
        let tuple = format!("({})", types.join(", "));
        let _ = write!(header, "\n{}", cell_decl(&cell, &value, &tuple));
        for (i, ((c, name), ty)) in bound.iter().zip(&rust).zip(&types).enumerate() {
            let first_value = if c.mutated { "The first value of " } else { "" };
            let _ = write!(
                header,
                "\n/// {first_value}TypeScript `{}`, one of the names destructured together ({}).\npub fn {name}() -> {ty} {{\n    {cell}.with(|cell| cell.get_or_init({value}).{i}.clone())\n}}\n",
                escape_controls(&c.name),
                escape_controls(&shown),
            );
            if c.mutated {
                let state = self.state(&module.file, &c.name);
                let decl = shared_state_decl(&c.name, &state, name, ty);
                let _ = write!(header, "\n{decl}\n");
                self.shared
                    .insert((module.file.clone(), c.name.clone()), state);
            }
        }
        if first.in_order {
            self.in_order.push((
                (first.snippet.span.line, first.snippet.span.column),
                Init {
                    code: format!("{}()", rust[0]),
                    after: None,
                },
            ));
        }
        self.slots
            .push(self.value_slot(module, rust_mod, first, value, shown, &tuple));
    }

    fn class(&mut self, module: &ir::Module, rust_mod: &str, class: &ir::Class) {
        let key = (module.file.clone(), class.name.clone());
        let Some(declared) = self.types.declared.get(&key).cloned() else {
            return;
        };
        let owner = declared.name.clone();
        let failed = matches!(declared.result, Some(Err(_)));
        if failed {
            // The note was taken when the types were declared.
            return;
        }
        if !class.type_params.is_empty() {
            let params = class.type_params.iter().map(|p| {
                let keyed = self.types.keyed(&module.file, &class.name, p);
                (self.types.param_name(rust_mod, p), keyed)
            });
            self.impl_generics
                .insert((rust_mod.to_string(), owner.clone()), params.collect());
        }
        let self_ty = RTy::Named {
            path: owner.clone(),
            args: Vec::new(),
            copy: false,
            plain: true,
            hashable: false,
            class: true,
        };
        // The rules write a dataclass's generated `__init__` (the frontend
        // gives it the class's own snippet) unless `__post_init__` runs
        // after it; a dataclass's own `__init__` is an ordinary constructor.
        let dataclass = self.python
            && (class.named_tuple || class.decorators.iter().any(|d| d == "dataclass"))
            && class
                .constructor
                .as_ref()
                .is_some_and(|c| c.snippet.source == class.snippet.source)
            && !class
                .methods
                .iter()
                .any(|m| m.function.name == "__post_init__");
        let above = self.types.above(class);
        let unknown = types::constructor_unknown(class, &above);
        self.note_left_out(module, rust_mod, &owner, class, above.len());
        match &class.constructor {
            Some(ctor)
                if dataclass
                    && unknown.is_none()
                    && self.dataclass_constructor(module, rust_mod, &owner, class, ctor) => {}
            Some(ctor) => {
                let mut slot = self.function_slot(
                    module,
                    rust_mod,
                    Some(&owner),
                    "new",
                    ctor,
                    SlotKind::Constructor,
                    Some(&self_ty),
                );
                if ctor.snippet.source == class.snippet.source {
                    // A dataclass's generated `__init__`: its source is the
                    // class's, whose methods are slots of their own.
                    slot.regex_helper = self.class_body_regex_helper(&module.file, class);
                }
                if let Some(reason) = unknown {
                    self.notes.push(constructor_note(module, class, &reason));
                    (slot.signature, slot.unmapped) = (None, Some(reason));
                }
                slot.hints
                    .extend(self.show_above(&slot.id, rust_mod, &owner, class));
                self.slots.push(slot);
            }
            None => self.default_constructor(module, rust_mod, &owner, class),
        }
        // A getter is a method of its name, a setter `set_` and its name
        // (issue #156), which a method written in the source keeps.
        let names = method_names(class, self.python);
        for (method, name) in class.methods.iter().zip(&names) {
            if method.accessor != Some(ir::Accessor::Set) {
                continue;
            }
            let own = setter_name(&method.function.name);
            if *name != own {
                self.notes.push(format!(
                    "{}: {}.{}의 setter: 메서드 {own}이(가) 이미 있어 {name}으로 씁니다",
                    module.file, class.name, method.function.name
                ));
            }
        }
        for (method, name) in class.methods.iter().zip(names) {
            let mut slot = self.method_slot(module, rust_mod, &owner, &name, method);
            slot.ts_name = format!("{}.{}", class.name, method.function.name);
            if let Some(accessor) = method.accessor {
                slot.ts_name.push_str(match accessor {
                    ir::Accessor::Get => " (getter)",
                    ir::Accessor::Set => " (setter)",
                });
            }
            self.slots.push(slot);
        }
    }

    /// A dataclass's `__init__`, written by the rules: one owned parameter
    /// per field (`Option<_>` for a field with a default), stored as is or
    /// replaced by the default. Returns false, leaving the constructor to
    /// the model, when the parameters do not line up with the fields or a
    /// default is not a literal the rules can write.
    fn dataclass_constructor(
        &mut self,
        module: &ir::Module,
        rust_mod: &str,
        owner: &str,
        class: &ir::Class,
        ctor: &ir::Function,
    ) -> bool {
        let fields = self
            .types
            .class_fields
            .get(&(rust_mod.to_string(), owner.to_string()))
            .cloned()
            .unwrap_or_default();
        if fields.len() != ctor.params.len()
            || (fields.iter().zip(&ctor.params)).any(|(f, p)| f.ts_name != p.name)
        {
            return false;
        }
        let mut params = Vec::new();
        let mut inits = Vec::new();
        for (p, ClassField { rust_name, ty, .. }) in ctor.params.iter().zip(&fields) {
            match p.default.as_deref().map(str::trim) {
                None => {
                    params.push(format!("{rust_name}: {}", ty.owned()));
                    inits.push(rust_name.clone());
                }
                // `x: T | None = None`: the caller's `None` is the default.
                Some("None") if matches!(ty, RTy::Option(..)) => {
                    params.push(format!("{rust_name}: {}", ty.owned()));
                    inits.push(rust_name.clone());
                }
                Some(default) => {
                    let Some(value) = rule_initializer_py(ty, Some(default)) else {
                        return false;
                    };
                    params.push(format!("{rust_name}: Option<{}>", ty.owned()));
                    inits.push(format!(
                        "{rust_name}: {rust_name}.unwrap_or_else(|| {value})"
                    ));
                }
            }
        }
        inits.extend(self.phantom_init(rust_mod, owner));
        let body = if inits.is_empty() {
            format!("{{\n    {owner} {{}}\n}}")
        } else {
            format!(
                "{{\n    {owner} {{\n        {},\n    }}\n}}",
                inits.join(",\n        ")
            )
        };
        self.slots.push(Slot {
            state: None,
            id: format!("{rust_mod}::{owner}::new"),
            module: rust_mod.to_string(),
            ts_file: module.file.clone(),
            owner: Some(owner.to_string()),
            name: "new".into(),
            ts_name: format!("{} (dataclass __init__)", class.name),
            kind: SlotKind::Constructor,
            signature: Some(format!("pub fn new({}) -> Self", params.join(", "))),
            unmapped: None,
            ts_source: class.snippet.source.clone(),
            writes_files: false,
            file_modes: Vec::new(),
            rule_body: Some(body),
            regex_helper: self.class_body_regex_helper(&module.file, class),
            hints: Vec::new(),
        });
        true
    }

    /// The field for the type parameters no other field uses, set in a
    /// constructor the rules write.
    fn phantom_init(&self, rust_mod: &str, owner: &str) -> Option<String> {
        let class = (rust_mod.to_string(), owner.to_string());
        let field = self.types.phantoms.get(&class)?;
        Some(format!("{field}: std::marker::PhantomData"))
    }

    /// The constructor the error class `class` inherits from the nearest
    /// class above it with one (issue #388): what it takes and whether it
    /// throws, or the reason the rules cannot say so.
    fn inherited_form(
        &mut self,
        rust_mod: &str,
        class: &ir::Class,
    ) -> Option<Result<FunctionForm, String>> {
        let above = self.types.above(class);
        if let Some(reason) = types::constructor_unknown(class, &above) {
            return Some(Err(reason));
        }
        let (file, ctor) =
            (above.iter()).find_map(|(file, c)| Some((*file, c.constructor.as_ref()?)))?;
        let form = (self.types).function_form(ctor, file, rust_mod, false);
        Some(form.map_err(|reason| cut(&reason, types::CAUSE)))
    }

    /// The class above `class` as the code of `rust_mod` names it, and its
    /// fields, when the rules can make a `class` out of what its constructor
    /// gives: the values are the same for every class below, and every one
    /// of `form` and `fields` is of a type two modules write alike. The
    /// `message` of Python is `str(exc)`, which a `__str__` may make of what
    /// the class below has.
    fn made_above(
        &mut self,
        rust_mod: &str,
        class: &ir::Class,
        form: &FunctionForm,
        fields: &[ClassField],
    ) -> Option<(String, Vec<ClassField>)> {
        let above = self.types.above(class);
        let worded = |c: &ir::Class| c.methods.iter().any(|m| m.function.name == "__str__");
        let passed = (form.params.iter()).all(|p| is_plain_value(&p.ty))
            && (fields.iter())
                .filter(|f| matches!(f.first, FirstValue::Above))
                .all(|f| is_plain_value(&f.ty))
            && (above.iter()).all(|(file, c)| {
                let key = (file.to_string(), c.name.clone());
                let known = self.alike.entry(key);
                *known.or_insert_with(|| alike_below(c, self.python))
            })
            && !(self.python && (above.iter().map(|(_, c)| *c)).chain([class]).any(worded));
        let (file, parent) = above.first().filter(|_| passed)?;
        let declared = (self.types.declared).get(&(file.to_string(), parent.name.clone()))?;
        if !matches!(declared.result, Some(Ok(_))) {
            return None;
        }
        let home = (declared.module.clone(), declared.name.clone());
        let theirs = self.types.class_fields.get(&home)?.clone();
        let path = match home.0 == rust_mod {
            true => home.1,
            false => format!("crate::{}::{}", home.0, home.1),
        };
        Some((path, theirs))
    }

    /// For the model, which writes the constructor `slot` of the error class
    /// `class`: where its values come from. The prompt shows the classes
    /// above it once, however many constructors need them
    /// ([`ClassesAbove`]).
    fn show_above(
        &mut self,
        slot: &str,
        rust_mod: &str,
        owner: &str,
        class: &ir::Class,
    ) -> Option<String> {
        let above = self.types.above(class);
        let mut nearest = None;
        for (file, class) in above.iter().rev() {
            let classes = &mut self.above.classes;
            let key = (file.to_string(), class.name.clone());
            let place = self.above_places.entry(key).or_insert_with(|| {
                classes.push(ClassAbove {
                    file: file.to_string(),
                    source: class.snippet.source.clone(),
                    above: nearest,
                });
                classes.len() - 1
            });
            nearest = Some(*place);
        }
        self.above.nearest.insert(slot.to_string(), nearest?);
        let key = (rust_mod.to_string(), owner.to_string());
        let left_out = self.types.left_out.get(&key).into_iter();
        let names: Vec<String> = (left_out.flat_map(|fields| &fields.first))
            .map(|(field, _)| format!("`{}`", escape_controls(field)))
            .collect();
        let left_out = match names.is_empty() {
            true => String::new(),
            false => format!(" The struct has no place for {}.", names.join(", ")),
        };
        let line: Vec<&ir::Class> = (std::iter::once(class))
            .chain(above.iter().map(|(_, c)| *c))
            .collect();
        let starts: String = types::values_said_again(&line)
            .iter()
            .map(|(field, value)| {
                let value = escape_controls(&cut(value, types::CAUSE));
                format!(
                    " Its `{}` starts as `{value}`, as a class below the one that sets it says.",
                    escape_controls(field)
                )
            })
            .collect();
        Some(format!(
            "`{owner}` has the fields of the classes it extends, shown above, with the values they get there, and their constructor when it has none of its own.{left_out}{starts}"
        ))
    }

    /// Says which fields of the classes above it the struct of the error
    /// class `class` is without. `found`: how many of those the program has.
    fn note_left_out(
        &mut self,
        module: &ir::Module,
        rust_mod: &str,
        owner: &str,
        class: &ir::Class,
        found: usize,
    ) {
        let (file, name) = (&module.file, cut(&class.name, types::CAUSE));
        if let Some(missing) = types::missing_above(class, found) {
            self.notes.push(format!(
                "{file}: {name}: 상위 클래스 {}을(를) 찾지 못해 그 필드를 struct에 넣지 못했습니다",
                cut(missing, types::CAUSE)
            ));
        }
        let key = (rust_mod.to_string(), owner.to_string());
        let Some(fields) = self.types.left_out.get(&key) else {
            return;
        };
        let shown: Vec<String> = (fields.first.iter().take(5))
            .map(|(field, reason)| format!("{field}({reason})"))
            .collect();
        let more = match fields.count - shown.len() {
            0 => String::new(),
            more => format!(" 외 {more}개"),
        };
        self.notes.push(format!(
            "{file}: {name}: 상위 클래스의 필드를 struct에 넣지 못했습니다: {}{more}",
            shown.join(", ")
        ));
    }

    /// `new()` for a class without a constructor: the field initializers,
    /// written by rules when each one is a plain literal, after the
    /// constructor an error class inherits.
    fn default_constructor(
        &mut self,
        module: &ir::Module,
        rust_mod: &str,
        owner: &str,
        class: &ir::Class,
    ) {
        let fields = self
            .types
            .class_fields
            .get(&(rust_mod.to_string(), owner.to_string()))
            .cloned()
            .unwrap_or_default();
        let error = !class.error_chain.is_empty();
        let base = self
            .types
            .runtime_bases
            .get(&(rust_mod.to_string(), owner.to_string()))
            .cloned();
        let (form, unmapped) = match self.inherited_form(rust_mod, class) {
            Some(Ok(form)) => (Some(form), None),
            Some(Err(reason)) => {
                self.notes.push(constructor_note(module, class, &reason));
                (None, Some(reason))
            }
            None => (None, None),
        };
        let above = form
            .as_ref()
            .and_then(|form| self.made_above(rust_mod, class, form, &fields));
        let theirs: HashMap<&str, &str> = (above.iter())
            .flat_map(|(_, theirs)| theirs)
            .map(|f| (f.ts_name.as_str(), f.rust_name.as_str()))
            .collect();
        let mut inits = Vec::new();
        let mut all_rules = unmapped.is_none() && form.is_some() == above.is_some();
        for (i, field) in fields.iter().enumerate() {
            let ClassField { rust_name, ty, .. } = field;
            let value = match &field.first {
                // The runtime object it extends, made by the caller.
                _ if base.is_some() && i == 0 => Some(rust_name.clone()),
                FirstValue::Unclear => None,
                FirstValue::Above => match inherited_name(self.program, class) {
                    // `this.constructor.name` is the class that is made.
                    Some(name)
                        if field.ts_name == "name" && name == format!("\"{}\"", class.name) =>
                    {
                        rule_initializer(ty, Some(&name))
                    }
                    _ => (theirs.get(field.ts_name.as_str())).map(|name| format!("base.{name}")),
                },
                FirstValue::Written(init)
                    if error && field.builtin && (self.python || init.is_none()) =>
                {
                    // `name = "NotFound"` of a class it extends is its name too.
                    match (rust_name.as_str(), inherited_name(self.program, class)) {
                        ("name", Some(init)) => rule_initializer(ty, Some(&init)),
                        ("name", None) => Some("\"Error\".to_string()".to_string()),
                        _ => Some("message.to_string()".to_string()),
                    }
                }
                FirstValue::Written(init) if self.python => {
                    rule_initializer_py(ty, init.as_deref())
                }
                FirstValue::Written(init) => rule_initializer(ty, init.as_deref()),
            };
            match value {
                Some(v) if v == *rust_name => inits.push(v),
                Some(v) => inits.push(format!("{rust_name}: {v}")),
                None => all_rules = false,
            }
        }
        inits.extend(self.phantom_init(rust_mod, owner));
        let signature = match (&base, fields.first(), &form) {
            (Some(base), Some(field), _) => {
                format!("pub fn new({}: {}) -> Self", field.rust_name, base.owned())
            }
            (_, _, Some(form)) => form.constructor(),
            _ if error => "pub fn new(message: &str) -> Self".to_string(),
            _ => "pub fn new() -> Self".to_string(),
        };
        let rule_body = all_rules.then(|| {
            let made = if inits.is_empty() {
                format!("{owner} {{}}")
            } else {
                format!("{owner} {{\n        {},\n    }}", inits.join(",\n        "))
            };
            let Some((form, (path, _))) = form.as_ref().zip(above.as_ref()) else {
                return format!("{{\n    {made}\n}}");
            };
            let args: Vec<&str> = form.params.iter().map(|p| p.name.as_str()).collect();
            let (failed, made) = match form.throws {
                true => ("?", format!("Ok({made})")),
                false => ("", made),
            };
            format!(
                "{{\n    let base = {path}::new({}){failed};\n    {made}\n}}",
                args.join(", ")
            )
        });
        let mut hints = self.enum_values(&module.file, |line| {
            (class.snippet.span.line..=class.snippet.span.end_line).contains(line)
        });
        let id = format!("{rust_mod}::{owner}::new");
        if rule_body.is_none() {
            hints.extend(self.show_above(&id, rust_mod, owner, class));
        }
        self.slots.push(Slot {
            state: None,
            id,
            module: rust_mod.to_string(),
            ts_file: module.file.clone(),
            owner: Some(owner.to_string()),
            name: "new".into(),
            ts_name: match form.is_some() || unmapped.is_some() {
                true => format!("{} (the constructor it inherits)", class.name),
                false => format!("{} (field initializers)", class.name),
            },
            kind: SlotKind::Constructor,
            signature: unmapped.is_none().then_some(signature),
            unmapped,
            ts_source: class.snippet.source.clone(),
            writes_files: false,
            file_modes: Vec::new(),
            rule_body,
            regex_helper: self.class_body_regex_helper(&module.file, class),
            hints,
        });
    }

    fn method_slot(
        &mut self,
        module: &ir::Module,
        rust_mod: &str,
        owner: &str,
        name: &str,
        method: &ir::Method,
    ) -> Slot {
        let receiver = if method.is_static {
            None
        } else if method.mutates_this {
            Some("&mut self")
        } else {
            Some("&self")
        };
        let mut slot = self.function_slot(
            module,
            rust_mod,
            Some(owner),
            name,
            &method.function,
            SlotKind::Method,
            None,
        );
        if let (Some(sig), Some(receiver)) = (&slot.signature, receiver) {
            let open = sig.find('(').expect("signatures have parameters");
            let rest = &sig[open + 1..];
            let joined = if rest.starts_with(')') {
                format!("{}({receiver}{rest}", &sig[..open])
            } else {
                format!("{}({receiver}, {rest}", &sig[..open])
            };
            // A changing method that returns a project class instance hands
            // out the stored one, as JavaScript does (`getOrCreate`), and
            // one that returns `this` the object itself.
            let class_return = returns_class(self.program, &method.function.returns);
            slot.signature = Some(if method.returns_this {
                borrowed_return(&joined)
            } else if method.mutates_this && class_return {
                mutable_return(&joined)
            } else {
                joined
            });
        }
        slot
    }

    #[allow(clippy::too_many_arguments)]
    fn function_slot(
        &mut self,
        module: &ir::Module,
        rust_mod: &str,
        owner: Option<&str>,
        name: &str,
        f: &ir::Function,
        kind: SlotKind,
        constructs: Option<&RTy>,
    ) -> Slot {
        let id = match owner {
            Some(o) => format!("{rust_mod}::{o}::{name}"),
            None => format!("{rust_mod}::{name}"),
        };
        let (signature, unmapped) = match self.signature(module, rust_mod, name, f, constructs) {
            Ok(sig) => (Some(sig), None),
            Err(reason) => {
                self.notes.push(format!(
                    "{}: {}의 시그니처를 규칙으로 정하지 못해 모델이 함수 전체를 씁니다: {reason}",
                    module.file, f.name
                ));
                (None, Some(reason))
            }
        };
        Slot {
            state: None,
            id,
            module: rust_mod.to_string(),
            ts_file: module.file.clone(),
            owner: owner.map(str::to_string),
            name: name.to_string(),
            ts_name: f.name.clone(),
            kind,
            signature,
            unmapped,
            writes_files: self.writes_files(&f.snippet.source, &f.file_modes),
            file_modes: f.file_modes.clone(),
            regex_helper: self.regex_helper(&module.file, &f.snippet.span),
            hints: self.hints(&module.file, [&f.snippet.span]),
            ts_source: f.snippet.source.clone(),
            rule_body: None,
        }
    }

    /// Whether the code at `span` of `file` holds a call the frontend
    /// listed for `py::re::search`/`py::re::match_` (issue #57).
    fn regex_helper(&self, file: &str, span: &ir::Span) -> bool {
        self.program
            .regex_helper_calls
            .iter()
            .any(|c| c.file == file && span.line <= c.line && c.line <= span.end_line)
    }

    /// `regex_helper` for a constructor slot whose source is the whole
    /// class (field initializers, a dataclass's generated `__init__`):
    /// the listed calls in the class but outside its methods and its own
    /// `__init__`, whose slots carry their calls (issue #62: a class
    /// body's calls were never marked).
    fn class_body_regex_helper(&self, file: &str, class: &ir::Class) -> bool {
        let whole = &class.snippet.span;
        let methods: Vec<&ir::Span> = class
            .methods
            .iter()
            .map(|m| &m.function.snippet.span)
            .chain(class.constructor.iter().map(|c| &c.snippet.span))
            .filter(|s| *s != whole)
            .collect();
        self.program.regex_helper_calls.iter().any(|c| {
            c.file == file
                && whole.line <= c.line
                && c.line <= whole.end_line
                && !methods
                    .iter()
                    .any(|s| s.line <= c.line && c.line <= s.end_line)
        })
    }

    /// `pub fn name(params) -> ret` (without a receiver).
    fn signature(
        &mut self,
        module: &ir::Module,
        rust_mod: &str,
        name: &str,
        f: &ir::Function,
        constructs: Option<&RTy>,
    ) -> Result<String, String> {
        let form = (self.types).function_form(f, &module.file, rust_mod, constructs.is_none())?;
        if constructs.is_some() {
            return Ok(form.constructor());
        }
        Ok(format!("pub fn {name}({}){}", form.listed(), form.arrow()))
    }

    /// `src/thrown.rs`: the `Exception` enum.
    fn thrown(&self) -> String {
        let mut code = String::from(
            "//! Everything a converted function can throw: one variant per error\n//! class of the program, and `Error` for runtime errors.\n\n",
        );
        let mut variants: Vec<(String, String)> = Vec::new();
        for (module, name) in &self.types.error_classes {
            let variant = names::unique(name.clone(), |n| {
                n == "Error" || variants.iter().any(|(v, _)| v == n)
            });
            variants.push((variant, format!("crate::{module}::{name}")));
        }
        code.push_str("#[derive(Debug, Clone)]\npub enum Exception {\n");
        for (variant, path) in &variants {
            let _ = writeln!(code, "    {variant}({path}),");
        }
        code.push_str("    /// A runtime error (`Error`, `TypeError`, a failed system call).\n    Error(crate::js::JsError),\n}\n\n");
        code.push_str("impl Exception {\n    /// `err.message`.\n    pub fn message(&self) -> String {\n        match self {\n");
        for (variant, _) in &variants {
            let _ = writeln!(
                code,
                "            Exception::{variant}(e) => e.message.clone(),"
            );
        }
        code.push_str(
            "            Exception::Error(e) => e.message.clone(),\n        }\n    }\n\n",
        );
        code.push_str(
            "    /// `err.name`.\n    pub fn name(&self) -> String {\n        match self {\n",
        );
        for (variant, _) in &variants {
            let _ = writeln!(
                code,
                "            Exception::{variant}(e) => e.name.clone(),"
            );
        }
        code.push_str(
            "            Exception::Error(e) => e.name.clone(),\n        }\n    }\n}\n\n",
        );
        for (variant, path) in &variants {
            let _ = writeln!(
                code,
                "impl From<{path}> for Exception {{\n    fn from(e: {path}) -> Exception {{\n        Exception::{variant}(e)\n    }}\n}}\n"
            );
        }
        code.push_str("impl From<crate::js::JsError> for Exception {\n    fn from(e: crate::js::JsError) -> Exception {\n        Exception::Error(e)\n    }\n}\n\n");
        code.push_str("impl From<std::io::Error> for Exception {\n    fn from(e: std::io::Error) -> Exception {\n        Exception::Error(crate::js::JsError::new(\"Error\", &e.to_string()))\n    }\n}\n\n");
        code.push_str("impl std::fmt::Display for Exception {\n    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {\n        write!(f, \"{}: {}\", self.name(), self.message())\n    }\n}\n");
        code
    }

    /// Python: the file the program starts from: the sample's entry, else
    /// the only module with `if __name__ == "__main__":`.
    fn entry_file(&self) -> Option<String> {
        if let Some(entry) = &self.program.entry {
            return Some(entry.clone());
        }
        let guarded: Vec<&str> = self
            .program
            .modules
            .iter()
            .filter(|m| m.main_guard.is_some())
            .map(|m| m.file.as_str())
            .collect();
        match guarded.as_slice() {
            [one] => Some(one.to_string()),
            _ => None,
        }
    }

    /// Python: what `main` runs: the top-level statements of the modules
    /// the entry file loads and the constants computed between them, in
    /// load order, then its `main_guard`.
    fn python_entry(&self, order: &[String]) -> PythonEntry {
        let entry = self.entry_file();
        let files = match &entry {
            Some(file) => load_order(self.program, file),
            None => order.to_vec(),
        };
        let inits = files
            .iter()
            .filter_map(|f| self.modules_by_file.get(f).cloned())
            .collect();
        let script = entry.as_deref().map(file_name).unwrap_or_default();
        let module = entry
            .filter(|e| {
                self.program
                    .module(e)
                    .is_some_and(|m| m.main_guard.is_some())
            })
            .and_then(|e| self.modules_by_file.get(&e).cloned());
        PythonEntry {
            module,
            script,
            inits,
            float_sums: !self.program.float_sums.is_empty(),
            inputs: !self.program.inputs.is_empty(),
            minor: python_minor(self.program),
        }
    }

    /// Python's `src/thrown.rs`: one variant per exception class of the
    /// program and `Error` for the standard library's exceptions;
    /// `is_instance` follows the class chains, so `except` catches what
    /// Python's would.
    fn thrown_py(&self) -> String {
        let mut variants: Vec<(String, String, String, Vec<String>)> = Vec::new();
        for module in &self.program.modules {
            for item in &module.items {
                let Item::Class(c) = item else { continue };
                if c.error_chain.is_empty() {
                    continue;
                }
                let Some(d) = self
                    .types
                    .declared
                    .get(&(module.file.clone(), c.name.clone()))
                else {
                    continue;
                };
                if !matches!(d.result, Some(Ok(_))) {
                    continue;
                }
                let variant = names::unique(d.name.clone(), |n| {
                    n == "Error" || variants.iter().any(|(v, ..)| v == n)
                });
                variants.push((
                    variant,
                    format!("crate::{}::{}", d.module, d.name),
                    c.name.clone(),
                    c.error_chain.clone(),
                ));
            }
        }
        let mut code = String::from(
            "//! Everything a converted function can raise: one variant per exception\n//! class of the program, and `Error` for the standard library's.\n\n#[derive(Debug, Clone)]\npub enum Exception {\n",
        );
        for (variant, path, _, _) in &variants {
            let _ = writeln!(code, "    {variant}({path}),");
        }
        code.push_str("    /// An exception of the standard library (`ValueError`, `OSError` ...).\n    Error(crate::py::PyErr),\n}\n\nimpl Exception {\n    /// `str(exc)`.\n    pub fn message(&self) -> String {\n        match self {\n");
        for (variant, ..) in &variants {
            let _ = writeln!(
                code,
                "            Exception::{variant}(e) => e.message.clone(),"
            );
        }
        code.push_str("            Exception::Error(e) => e.message.clone(),\n        }\n    }\n\n    /// `type(exc).__name__`.\n    pub fn class_name(&self) -> String {\n        match self {\n");
        for (variant, _, py_name, _) in &variants {
            let _ = writeln!(
                code,
                "            Exception::{variant}(_) => {py_name:?}.to_string(),"
            );
        }
        code.push_str("            Exception::Error(e) => e.class.clone(),\n        }\n    }\n\n    /// `isinstance(exc, cls)` by class name: `except OSError` catches a\n    /// `FileNotFoundError`, `except AppError` its subclasses.\n    pub fn is_instance(&self, class: &str) -> bool {\n        match self {\n");
        for (variant, _, _, chain) in &variants {
            let names: Vec<String> = chain.iter().map(|c| format!("{c:?}")).collect();
            let base = chain.last().cloned().unwrap_or_else(|| "Exception".into());
            let _ = writeln!(
                code,
                "            Exception::{variant}(_) => [{}].contains(&class) || crate::py::is_subclass({base:?}, class),",
                names.join(", ")
            );
        }
        code.push_str("            Exception::Error(e) => e.is(class),\n        }\n    }\n}\n\n");
        for (variant, path, _, _) in &variants {
            let _ = writeln!(
                code,
                "impl From<{path}> for Exception {{\n    fn from(e: {path}) -> Exception {{\n        Exception::{variant}(e)\n    }}\n}}\n"
            );
        }
        code.push_str("impl From<crate::py::PyErr> for Exception {\n    fn from(e: crate::py::PyErr) -> Exception {\n        Exception::Error(e)\n    }\n}\n\n");
        code.push_str("/// `str(exc)`.\nimpl std::fmt::Display for Exception {\n    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {\n        f.write_str(&self.message())\n    }\n}\n");
        code
    }
}

/// Whether a number, a text, a boolean, an array of those or one of them
/// with `null`: every module writes such a type the same way.
fn is_plain_value(ty: &RTy) -> bool {
    match ty {
        RTy::F64 | RTy::I64 | RTy::Num | RTy::Bool | RTy::Str => true,
        RTy::Vec(inner) | RTy::Option(inner, _) => is_plain_value(inner),
        _ => false,
    }
}

/// Why the model writes the constructor of `class` whole.
fn constructor_note(module: &ir::Module, class: &ir::Class, reason: &str) -> String {
    format!(
        "{}: {}의 생성자의 시그니처를 규칙으로 정하지 못해 모델이 함수 전체를 씁니다: {reason}",
        module.file,
        cut(&class.name, types::CAUSE)
    )
}

/// Whether making a class that extends `class` gives the fields of `class`
/// the values that making a `class` gives them. Read from the source: its
/// constructor only assigns to fields of `this` (`self`). What it reads
/// there, or gives to other code, may be another class's
/// (`this.constructor`, a method or an attribute the class below has too).
/// `this.name = this.constructor.name` is known ([`inherited_name`]).
fn alike_below(class: &ir::Class, python: bool) -> bool {
    let init = class.constructor.as_ref();
    let source = init.map_or("", |c| c.snippet.source.as_str());
    let word = |c: char| c.is_alphanumeric() || c == '_' || c == '$';
    let (this, source) = if python {
        // The rules leave what `@dataclass` takes to the model.
        let after = source.split_once("__init__(").map_or("", |(_, rest)| rest);
        let body = after.trim_start().strip_prefix("self");
        if types::made_by_dataclass(class) || init.is_some() && body.is_none() {
            return false;
        }
        let body = body.unwrap_or_default();
        ("self", body.replace("super().__init__(", ""))
    } else if class.sets_name.as_deref() == Some("constructor.name") {
        let source = source.replace("this.name = this.constructor.name", "");
        ("this", source.replace("this.name = new.target.name", ""))
    } else {
        ("this", source.to_string())
    };
    let assigned = |after: &str| {
        let Some(rest) = after.strip_prefix('.') else {
            return false;
        };
        let rest = rest.trim_start_matches(word).trim_start_matches(' ');
        // What follows a hint is on its line.
        let rest = match python && rest.starts_with(':') {
            true => rest
                .split('\n')
                .next()
                .and_then(|line| line.split_once('=')),
            false => rest.strip_prefix('=').map(|value| ("", value)),
        };
        rest.is_some_and(|(_, value)| !value.starts_with(['=', '>']))
    };
    let alone = |text: &str| {
        text.match_indices(this).all(|(at, _)| {
            let after = &text[at + this.len()..];
            text[..at].ends_with(word) || after.starts_with(word) || assigned(after)
        })
    };
    let others: &[&str] = match python {
        true => &["super", "__class__"],
        false => &["super.", "new.target"],
    };
    let mut values = class.fields.iter().filter_map(|f| f.initializer.as_deref());
    alone(&source)
        && !others.iter().any(|other| source.contains(other))
        && (python || values.all(|init| !init.contains("this") && !init.contains("new.target")))
}

/// The source of the value `name` has in `class` from the nearest class it
/// extends that gives it one, in its constructor or as a field.
fn inherited_name(program: &Program, made: &ir::Class) -> Option<String> {
    let mut class = made;
    // A class cannot extend itself; the count ends a broken input.
    for _ in 0..class.error_chain.len() {
        let Some(Type::Named { name, file, .. }) = &class.extends else {
            return None;
        };
        let Some(Item::Class(parent)) = program.item(file, name) else {
            return None;
        };
        match parent.sets_name.as_deref() {
            Some("constructor.name") => return Some(format!("\"{}\"", made.name)),
            Some(set) => return Some(set.to_string()),
            None => {}
        }
        let field = parent
            .fields
            .iter()
            .find(|f| f.name == "name" && !f.is_static);
        if let Some(init) = field.and_then(|f| f.initializer.as_deref()) {
            return Some(init.to_string());
        }
        class = parent;
    }
    None
}

/// Whether `ty` is a project class (not an error class), maybe with
/// `null`/`undefined`.
fn returns_class(program: &Program, ty: &Type) -> bool {
    let is_class = |t: &Type| match t {
        Type::Named { name, file, .. } => {
            matches!(program.item(file, name), Some(Item::Class(c)) if c.error_chain.is_empty())
        }
        _ => false,
    };
    match ty {
        Type::Union { types } => {
            let rest: Vec<&Type> = types
                .iter()
                .filter(|t| !matches!(t, Type::Null | Type::Undefined))
                .collect();
            rest.len() == 1 && is_class(rest[0])
        }
        other => is_class(other),
    }
}

/// `-> Shelf<T>` of a method that returns `this` becomes `-> &mut Shelf<T>`,
/// inside `Result` and `Option` too.
fn borrowed_return(sig: &str) -> String {
    fn borrowed(ty: &str) -> String {
        for (open, close) in [("Result<", ", Exception>"), ("Option<", ">")] {
            let inner = ty.strip_prefix(open).and_then(|t| t.strip_suffix(close));
            if let Some(inner) = inner {
                return format!("{open}{}{close}", borrowed(inner));
            }
        }
        format!("&mut {ty}")
    }
    match sig.rfind(" -> ") {
        Some(at) => format!("{}{}", &sig[..at + 4], borrowed(&sig[at + 4..])),
        None => sig.to_string(),
    }
}

/// `-> T` becomes `-> &mut T` (also inside `Option`).
fn mutable_return(sig: &str) -> String {
    let Some(at) = sig.rfind(" -> ") else {
        return sig.to_string();
    };
    let (head, ret) = sig.split_at(at + 4);
    let simple = |t: &str| {
        t.chars().next().is_some_and(char::is_uppercase)
            && t.chars().all(|c| c.is_alphanumeric() || c == '_')
            && !matches!(t, "String" | "Self")
    };
    let wrapped = if simple(ret) {
        format!("&mut {ret}")
    } else if let Some(inner) = ret
        .strip_prefix("Option<")
        .and_then(|r| r.strip_suffix('>'))
        && simple(inner)
    {
        format!("Option<&mut {inner}>")
    } else {
        return sig.to_string();
    };
    format!("{head}{wrapped}")
}

/// A field initializer the rules can write, or `None`.
fn rule_initializer(ty: &RTy, init: Option<&str>) -> Option<String> {
    let init = init.map(str::trim);
    match (ty, init) {
        (RTy::Option(..), None | Some("null" | "undefined")) => Some("None".into()),
        (RTy::Vec(_), Some("[]")) => Some("Vec::new()".into()),
        (RTy::Map(..), Some(i)) if i.starts_with("new Map") && i.ends_with("()") => {
            Some("IndexMap::new()".into())
        }
        (RTy::Set(_), Some(i)) if i.starts_with("new Set") && i.ends_with("()") => {
            Some("IndexSet::new()".into())
        }
        (RTy::F64, Some("Infinity" | "Number.POSITIVE_INFINITY")) => Some("f64::INFINITY".into()),
        (RTy::F64, Some("-Infinity" | "Number.NEGATIVE_INFINITY")) => {
            Some("f64::NEG_INFINITY".into())
        }
        (RTy::F64, Some("NaN" | "Number.NaN")) => Some("f64::NAN".into()),
        // Rust's parser also reads "inf" and "nan", which `{:?}` prints back
        // as names that do not exist; only finite numbers are literals.
        (RTy::F64, Some(i)) => i
            .replace('_', "")
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite())
            .map(|v| format!("{v:?}")),
        (RTy::Bool, Some(i @ ("true" | "false"))) => Some(i.to_string()),
        (RTy::Str, Some(i)) => {
            let inner = i
                .strip_prefix('"')
                .and_then(|s| s.strip_suffix('"'))
                .or_else(|| i.strip_prefix('\'').and_then(|s| s.strip_suffix('\'')))?;
            if inner.contains('\\') || inner.contains('"') || inner.contains('\'') {
                return None;
            }
            Some(if inner.is_empty() {
                "String::new()".into()
            } else {
                format!("{inner:?}.to_string()")
            })
        }
        _ => None,
    }
}

impl Skeleton {
    /// Python: whether the program may add floats with the built-in `sum`
    /// (issue #188).
    pub fn sums_floats(&self) -> bool {
        self.python.as_ref().is_some_and(|p| p.float_sums)
    }

    /// Python: whether the program names the built-in `input` (issue #250).
    pub fn asks_input(&self) -> bool {
        self.python.as_ref().is_some_and(|p| p.inputs)
    }

    /// Whether the crate is converted from Python (its prompts, runtime
    /// and answer checks differ from TypeScript's).
    pub fn is_python(&self) -> bool {
        self.python.is_some()
    }

    /// Whether the crate is converted from C.
    pub fn is_c(&self) -> bool {
        self.c.is_some()
    }

    /// Issue #72: lifts each cap a recorded case passes. `made` is what
    /// the original made in each case (`(case, path, bits)` from
    /// `expected/requested_modes.json`, the bits it asked for, else
    /// `expected/modes.json`; folders end in `/`); a bit its kind's cap
    /// lacks means the cap is below what the original gives, and the
    /// right conversion would fail at that write, so the kind gets no cap
    /// (wider, never narrower). Only the kinds the crate seals count: none
    /// for C, folders for Python (its runtime makes files 0o666).
    pub fn widen_mode_caps(&mut self, made: &[(String, String, u32)]) {
        if self.is_c() {
            return;
        }
        let folders_only = self.is_python();
        let made: Vec<&(String, String, u32)> = made
            .iter()
            .filter(|(_, path, _)| !folders_only || path.ends_with('/'))
            .collect();
        self.mode_caps_widened = mode_caps::widen(&mut self.mode_caps, &made);
    }

    /// C: whether the prompts describe the runtime's `item`: always, but
    /// for the items of [`RUNTIME_C_ON_USE`] only when the program calls
    /// a function they are for.
    pub fn shows_runtime_c(&self, item: &str) -> bool {
        let calls = self.c.as_ref().map_or(&[][..], |c| &c.library_calls);
        RUNTIME_C_ON_USE
            .iter()
            .find(|(name, _)| *name == item)
            .is_none_or(|(_, functions)| calls.iter().any(|c| functions.contains(&c.as_str())))
    }

    /// Whether the crate is converted from Go.
    pub fn is_go(&self) -> bool {
        self.go.is_some()
    }

    /// Whether the crate is converted from Java.
    pub fn is_java(&self) -> bool {
        self.java.is_some()
    }

    /// Java: what the program uses of the runtime, for its prompts.
    pub fn java_used(&self) -> Option<&JavaUsed> {
        self.java.as_ref().map(|java| &java.used)
    }

    /// The runtime files of the crate, by path.
    fn runtime_files(&self) -> Vec<(&'static str, &'static str)> {
        self.runtime().files()
    }

    /// Whether the prompts describe [`RUNTIME_GO_SCAN`].
    pub fn shows_runtime_go_scan(&self) -> bool {
        self.go.as_ref().is_some_and(|go| go.scans)
    }

    /// The runtime of the crate's language: the runtime files
    /// [`Skeleton::render`] writes, and the only ones the crate check of
    /// every build takes as such (issue #101,
    /// [`crate::crate_check::Origin::Converted`]).
    pub fn runtime(&self) -> crate::crate_check::CoreRuntime {
        if self.is_c() {
            crate::crate_check::CoreRuntime::C
        } else if self.is_go() {
            crate::crate_check::CoreRuntime::Go
        } else if self.is_java() {
            crate::crate_check::CoreRuntime::Jvm
        } else {
            core_runtime(self.is_python())
        }
    }

    /// Whether `owner` in `module` is a generic class (its methods go in
    /// an `impl<T: ...> Owner<T>` block).
    pub fn generic_owner(&self, module: &str, owner: &str) -> bool {
        let key = (module.to_string(), owner.to_string());
        // Java has its heads as they are written, and only for these.
        self.impl_generics.contains_key(&key)
            || self
                .java
                .as_ref()
                .is_some_and(|java| java.heads.contains_key(&key))
    }

    /// `impl Owner`, or for a generic class `impl<T: Clone + PartialEq +
    /// std::fmt::Debug> Owner<T>`: the bounds its derived traits use, so
    /// methods can clone and compare values of `T`, and `Eq` and `Hash`
    /// for one that is a key in the class.
    fn impl_head(&self, module: &str, owner: &str) -> String {
        let key = (module.to_string(), owner.to_string());
        if let Some(head) = self.java.as_ref().and_then(|java| java.heads.get(&key)) {
            return head.clone();
        }
        match self
            .impl_generics
            .get(&(module.to_string(), owner.to_string()))
        {
            Some(params) => format!(
                "impl<{}> {owner}<{}>",
                params
                    .iter()
                    .map(|(p, keyed)| match keyed {
                        true => format!("{p}: Clone + Eq + std::hash::Hash + std::fmt::Debug"),
                        false => format!("{p}: Clone + PartialEq + std::fmt::Debug"),
                    })
                    .collect::<Vec<_>>()
                    .join(", "),
                params
                    .iter()
                    .map(|(p, _)| p.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            None => format!("impl {owner}"),
        }
    }

    pub fn slot(&self, id: &str) -> Option<&Slot> {
        self.slots.iter().find(|s| s.id == id)
    }

    /// Slots of a module in declaration order.
    pub fn module_slots(&self, module: &str) -> Vec<&Slot> {
        self.slots.iter().filter(|s| s.module == module).collect()
    }

    /// `Cargo.toml`.
    pub fn cargo_toml(&self) -> String {
        format!(
            "[package]\nname = \"{}\"\nversion = \"0.1.0\"\nedition = \"2021\"\npublish = false\n\n[dependencies]\n{CARGO_DEPENDENCIES}",
            self.package
        )
    }

    /// `src/main.rs`: the modules and `main`, which runs the modules'
    /// top-level statements in import order and exits with
    /// `process.exitCode`.
    pub fn main_rs(&self) -> String {
        self.main_rs_for(|_| true)
    }

    /// [`Skeleton::main_rs`] while some slots have no function yet:
    /// `written` tells whether one is.
    fn main_rs_for(&self, written: impl Fn(&str) -> bool) -> String {
        if let Some(entry) = &self.c {
            return self.main_rs_c(entry);
        }
        if let Some(entry) = &self.go {
            return self.main_rs_go(entry);
        }
        if let Some(entry) = &self.java {
            return self.main_rs_java(entry);
        }
        let (language, runtime) = match &self.python {
            Some(_) => ("Python", "py"),
            None => ("TypeScript", "js"),
        };
        let mut code = format!(
            "//! Converted from {language} by rustport.\n\n#![forbid(unsafe_code)]\n{}#![allow(\n    dead_code,\n    unused_imports,\n    unused_variables,\n    unused_mut,\n    unreachable_code,\n    non_snake_case,\n    clippy::all\n)]\n\nmod {runtime};\nmod thrown;\n",
            self.recursion_limit
        );
        let mut names: Vec<&str> = self.modules.iter().map(|m| m.name.as_str()).collect();
        names.sort();
        for name in names {
            let _ = writeln!(code, "mod {name};");
        }
        // Python: `sys.argv[0]` is the entry file; only the modules it
        // loads run their top-level code, then `if __name__ == "__main__":`;
        // the end of the program exits 0 (stdout flushed).
        // Issue #71: the caps on permission bits, before any project code
        // runs (the first call seals them).
        if let Some(entry) = &self.python {
            code.push_str("\nfn main() {\n");
            let _ = writeln!(
                code,
                "    py::seal_mode_caps({});",
                mode_caps::show(self.mode_caps.folder)
            );
            let _ = writeln!(code, "    py::sys::set_script({:?});", entry.script);
            // The runtime's `sum` follows 3.14 unless told otherwise.
            if let Some(minor) = entry.minor.filter(|m| entry.float_sums && *m < 14) {
                let _ = writeln!(code, "    py::set_python_minor({minor});");
            }
            for module in &entry.inits {
                code.push_str(&self.loading(module, &written));
            }
            if let Some(module) = &entry.module {
                let _ = writeln!(code, "    {module}::main_guard();");
            }
            code.push_str("    py::sys::exit(0);\n}\n");
            return code;
        }
        code.push_str("\nfn main() {\n");
        let _ = writeln!(
            code,
            "    js::seal_mode_caps({}, {});",
            mode_caps::show(self.mode_caps.file),
            mode_caps::show(self.mode_caps.folder)
        );
        if let Some(script) = &self.script {
            let _ = writeln!(code, "    js::set_script({script:?});");
        }
        for module in &self.modules {
            code.push_str(&self.loading(&module.name, &written));
        }
        code.push_str("    js::exit(js::exit_code());\n}\n");
        code
    }

    /// The lines of `main` that load the Rust module `name`
    /// ([`RustModule::inits`]).
    fn loading(&self, name: &str, written: impl Fn(&str) -> bool) -> String {
        let inits = self.modules.iter().filter(|m| m.name == name);
        inits
            .flat_map(|m| &m.inits)
            .filter(|init| init.after.as_deref().is_none_or(&written))
            .map(|init| format!("    {name}::{};\n", init.code))
            .collect()
    }

    /// `src/main.rs` of a C crate: the modules, and `main`, which calls the
    /// C `main` with the arguments as bytes and exits with its status
    /// (stdout and open files written out first, as `exit` does).
    ///
    /// Around it run the functions C runs by itself. glibc registers those
    /// for the end with `atexit` before anything of the program runs
    /// (`csu/libc-start.c`), so they come after all that the program gives
    /// `atexit`, and an `exit` anywhere runs them too.
    fn main_rs_c(&self, entry: &CEntry) -> String {
        let mut code = String::from(
            "//! Converted from C by rustport.\n\n#![forbid(unsafe_code)]\n#![allow(\n    dead_code,\n    unused_imports,\n    unused_variables,\n    unused_mut,\n    unused_assignments,\n    unreachable_code,\n    non_snake_case,\n    non_camel_case_types,\n    non_upper_case_globals,\n    clippy::all\n)]\n\nmod c;\n",
        );
        let mut names: Vec<&str> = self.modules.iter().map(|m| m.name.as_str()).collect();
        names.sort();
        for name in names {
            let _ = writeln!(code, "mod {name};");
        }
        code.push_str("\nfn main() {\n");
        if !entry.at_exit.is_empty() {
            code.push_str("    c::atexit(at_exit);\n");
        }
        for (module, name) in &entry.before_main {
            let _ = writeln!(code, "    {module}::{name}();");
        }
        match (&entry.module, entry.argv) {
            (Some(module), true) => {
                code.push_str("    let args = c::args();\n");
                let _ = writeln!(
                    code,
                    "    let status = {module}::main(args.len() as i32, &args);"
                );
                code.push_str("    c::exit(status);\n");
            }
            (Some(module), false) => {
                let _ = writeln!(code, "    let status = {module}::main();");
                code.push_str("    c::exit(status);\n");
            }
            (None, _) => code.push_str("    c::exit(0);\n"),
        }
        code.push_str("}\n");
        if !entry.at_exit.is_empty() {
            code.push_str("\n/// What C runs by itself when the program ends.\nfn at_exit() {\n");
            for (module, name) in &entry.at_exit {
                let _ = writeln!(code, "    {module}::{name}();");
            }
            code.push_str("}\n");
        }
        code
    }

    /// `src/main.rs` of a Go crate: the modules, and `main`, which runs
    /// the packages' `init` functions, then Go's `main`, and exits with 0
    /// as a Go program that returns from `main` does. A panic in any of
    /// them ends the program as Go's does (issue #313).
    fn main_rs_go(&self, entry: &GoEntry) -> String {
        let mut code = String::from(
            "//! Converted from Go by rustport.\n\n#![forbid(unsafe_code)]\n#![allow(\n    dead_code,\n    unused_imports,\n    unused_variables,\n    unused_mut,\n    unused_assignments,\n    unreachable_code,\n    non_snake_case,\n    non_camel_case_types,\n    non_upper_case_globals,\n    clippy::all\n)]\n\nmod go;\n",
        );
        let mut names: Vec<&str> = self.modules.iter().map(|m| m.name.as_str()).collect();
        names.sort();
        for name in names {
            let _ = writeln!(code, "mod {name};");
        }
        code.push_str("\nfn main() {\n");
        // Issue #71: the caps on permission bits, before any init.
        let _ = writeln!(
            code,
            "    go::os::seal_mode_caps({}, {});",
            mode_caps::show(self.mode_caps.file),
            mode_caps::show(self.mode_caps.folder)
        );
        code.push_str("    let _ends = go::end_panics();\n");
        for init in &entry.inits {
            let _ = writeln!(code, "    {init};");
        }
        if let Some(module) = &entry.module {
            let _ = writeln!(code, "    {module}::main();");
        }
        code.push_str("    go::os::exit(0);\n}\n");
        code
    }

    /// `src/main.rs` of a Java crate: the modules, and `main`, which
    /// initialises the class with Java's `main` and runs that.
    fn main_rs_java(&self, entry: &jvm_rules::JavaEntry) -> String {
        let mut code = String::from(
            "//! Converted from Java by rustport.\n\n#![forbid(unsafe_code)]\n#![allow(\n    dead_code,\n    unused_imports,\n    unused_variables,\n    unused_mut,\n    unused_assignments,\n    unreachable_code,\n    unreachable_patterns,\n    non_snake_case,\n    non_camel_case_types,\n    non_upper_case_globals,\n    clippy::all\n)]\n\nmod jvm;\n",
        );
        let mut names: Vec<&str> = self.modules.iter().map(|m| m.name.as_str()).collect();
        names.sort();
        for name in names {
            let _ = writeln!(code, "mod {name};");
        }
        // Issue #71: the caps on permission bits, before anything else. Until
        // then the runtime makes no file and no folder.
        let _ = writeln!(
            code,
            "\nfn main() {{\n    jvm::seal_mode_caps({}, {});",
            mode_caps::show(self.mode_caps.file),
            mode_caps::show(self.mode_caps.folder)
        );
        code.push_str("    let args: jvm::Array<jvm::JString> = std::env::args().skip(1).map(jvm::JString::from).collect();\n    jvm::run_main(|| {\n");
        for line in &entry.start {
            let _ = writeln!(code, "        {line}");
        }
        code.push_str("        Ok(())\n    })\n}\n");
        code
    }

    /// The skeleton alone, for `--skeleton-only` and the check after a
    /// build error in code the model did not write: every slot `todo!()`,
    /// and a placeholder `pub fn name() { todo!() }` for each free function
    /// or constant whose signature the model decides (a generic function),
    /// so that another module's `use crate::a::{name}` resolves, and for
    /// each type the model writes that a package variable's cell names.
    /// Prompts never show this rendering.
    pub fn render_alone(&self) -> Rendered {
        let mut filled = Filled::default();
        for slot in &self.slots {
            if slot.owner.is_none() && slot.signature.is_none() && slot.rule_body.is_none() {
                filled.functions.insert(
                    slot.id.clone(),
                    format!(
                        "/// Placeholder: the model writes this function and its signature.\npub fn {}() {{\n    todo!()\n}}",
                        slot.name
                    ),
                );
            }
        }
        for (module, name) in &self.model_types {
            filled.items.entry(module.clone()).or_default().push((
                format!("struct {name}"),
                format!(
                    "/// Placeholder: the model writes this type.\n#[derive(Clone)]\npub struct {name};"
                ),
            ));
        }
        self.render(&filled)
    }

    /// Every file of the crate with the filled functions in place (slots
    /// not filled keep `todo!()`; model-written signatures not filled yet
    /// are left out).
    pub fn render(&self, filled: &Filled) -> Rendered {
        let mut files = BTreeMap::new();
        let mut placed = Vec::new();
        files.insert("Cargo.toml".to_string(), self.cargo_toml());
        let written = |id: &str| filled.functions.contains_key(id);
        files.insert("src/main.rs".to_string(), self.main_rs_for(written));
        // The crate check takes these, and only these, as the runtime.
        for (path, text) in self.runtime_files() {
            files.insert(path.to_string(), text.to_string());
        }
        // C has no exceptions, Go's errors are values and Java's are the
        // runtime's: no `thrown.rs`.
        if !self.is_c() && !self.is_go() && !self.is_java() {
            files.insert("src/thrown.rs".to_string(), self.thrown.clone());
        }
        for module in &self.modules {
            let file = format!("src/{}.rs", module.name);
            let mut text = module.header.clone();
            if !text.ends_with('\n') {
                text.push('\n');
            }
            if let Some(uses) = filled.uses.get(&module.name) {
                for line in uses {
                    text.push_str(line);
                    text.push('\n');
                    let at = text.lines().count();
                    // The model's `use` lines are placed too: an error in
                    // one removes that line.
                    placed.push(Placed {
                        id: format!("{}::{USE_ID}", module.name),
                        file: file.clone(),
                        first_line: at,
                        last_line: at,
                    });
                }
            }
            let mut line = text.lines().count() + 1;
            let mut push =
                |text: &mut String, line: &mut usize, id: &str, code: &str, indent: &str| {
                    text.push('\n');
                    *line += 1;
                    let first = *line;
                    for l in code.lines() {
                        if l.is_empty() {
                            text.push('\n');
                        } else {
                            text.push_str(indent);
                            text.push_str(l);
                            text.push('\n');
                        }
                        *line += 1;
                    }
                    placed.push(Placed {
                        id: id.to_string(),
                        file: file.clone(),
                        first_line: first,
                        last_line: *line - 1,
                    });
                };
            let slots = self.module_slots(&module.name);
            for slot in slots.iter().filter(|s| s.owner.is_none()) {
                if let Some(mut code) = filled
                    .functions
                    .get(&slot.id)
                    .cloned()
                    .or_else(|| slot.stub())
                {
                    // Placed with the function: an error in the
                    // thread-local comes from the return type the model
                    // chose, which a fix of the function can change.
                    if let Some(state) = slot.state_after(&code) {
                        code.push_str("\n\n");
                        code.push_str(&state);
                    }
                    push(&mut text, &mut line, &slot.id, &code, "");
                }
            }
            if let Some(items) = filled.items.get(&module.name) {
                for (key, code) in items {
                    push(
                        &mut text,
                        &mut line,
                        &format!("{}::{key}", module.name),
                        code,
                        "",
                    );
                }
            }
            // The owners in the order of their first slot, then those
            // that only have methods the model wrote, and each owner's
            // slots in the module's order: one pass over the slots. (A
            // look through all of them for every owner took the square
            // of a module's classes: each Python dataclass owns a
            // constructor slot.)
            let mut owners: Vec<&str> = Vec::new();
            let mut owned: BTreeMap<&str, Vec<&Slot>> = BTreeMap::new();
            for slot in &slots {
                if let Some(owner) = slot.owner.as_deref() {
                    let of_owner = owned.entry(owner).or_default();
                    if of_owner.is_empty() {
                        owners.push(owner);
                    }
                    of_owner.push(*slot);
                }
            }
            for (m, owner) in filled.methods.keys() {
                if *m == module.name && !owned.contains_key(owner.as_str()) {
                    owners.push(owner.as_str());
                    owned.insert(owner.as_str(), Vec::new());
                }
            }
            for owner in owners {
                let head = self.impl_head(&module.name, owner);
                text.push_str(&format!("\n{head} {{\n"));
                line += 2;
                for slot in &owned[owner] {
                    if let Some(code) = filled
                        .functions
                        .get(&slot.id)
                        .cloned()
                        .or_else(|| slot.stub())
                    {
                        push(&mut text, &mut line, &slot.id, &code, "    ");
                    }
                }
                if let Some(methods) = filled
                    .methods
                    .get(&(module.name.clone(), owner.to_string()))
                {
                    for (name, code) in methods {
                        push(
                            &mut text,
                            &mut line,
                            &format!("{}::{owner}::{name}", module.name),
                            code,
                            "    ",
                        );
                    }
                }
                text.push_str("}\n");
                line += 1;
            }
            files.insert(file, text);
        }
        Rendered { files, placed }
    }

    /// The whole crate as one text for prompts: every module's types and
    /// constants, and each function's signature (bodies elided).
    pub fn outline(&self, filled: &Filled) -> String {
        let mut out = String::new();
        for module in &self.modules {
            let _ = writeln!(
                out,
                "// ===== src/{}.rs (from {}) =====",
                module.name,
                escape_controls(&module.ts_file)
            );
            out.push_str(&module.header);
            for slot in self.module_slots(&module.name) {
                let sig = slot.signature.clone().or_else(|| {
                    filled
                        .functions
                        .get(&slot.id)
                        .and_then(|code| signature_of(code))
                });
                let place = match &slot.owner {
                    Some(owner) => format!("{} {{ ", self.impl_head(&module.name, owner)),
                    None => String::new(),
                };
                let close = if slot.owner.is_some() { " }" } else { "" };
                match sig {
                    Some(sig) => {
                        let c_name = self.numbered_c_name(slot);
                        let called = self.called_by_main_rs(slot);
                        let _ = writeln!(out, "{place}{sig} {{ ... }}{close}{c_name}{called}");
                    }
                    None => {
                        let lang = if self.c.is_some() {
                            "C"
                        } else if self.python.is_some() {
                            "Python"
                        } else {
                            "TypeScript"
                        };
                        let _ = writeln!(
                            out,
                            "{place}/* {} ({lang} `{}`): signature not written yet */{close}",
                            slot.name,
                            in_a_block_comment(&slot.ts_name)
                        );
                    }
                }
                if slot.kind == SlotKind::SharedConstant && slot.signature.is_none() {
                    match filled
                        .functions
                        .get(&slot.id)
                        .and_then(|code| slot.state_after(code))
                    {
                        Some(state) => {
                            let _ = writeln!(out, "{state}");
                        }
                        None => {
                            let _ = writeln!(
                                out,
                                "/* thread_local {}: std::cell::RefCell<the return type of {}()>, declared once {}() is written */",
                                slot.state_name(),
                                slot.name,
                                slot.name
                            );
                        }
                    }
                }
            }
            if let Some(uses) = filled.uses.get(&module.name) {
                for line in uses {
                    let _ = writeln!(out, "{line}");
                }
            }
            if let Some(items) = filled.items.get(&module.name) {
                for (key, code) in items {
                    match signature_of(code) {
                        Some(sig) => {
                            let _ = writeln!(out, "{sig} {{ ... }}");
                        }
                        None if key.starts_with("impl ") => {
                            let _ = writeln!(out, "{key} {{ ... }}");
                        }
                        None => {
                            let _ = writeln!(out, "{code}");
                        }
                    }
                }
            }
            for ((m, owner), methods) in &filled.methods {
                if *m != module.name {
                    continue;
                }
                for (_, code) in methods {
                    if let Some(sig) = signature_of(code) {
                        let _ = writeln!(out, "impl {owner} {{ {sig} {{ ... }} }}");
                    }
                }
            }
            out.push('\n');
        }
        out
    }

    /// C: what the outline says after `pub fn is_empty2(..)`, whose number
    /// keeps it apart from another C name (issue #242): which of the two C
    /// calls so. Nothing for a name without one.
    fn numbered_c_name(&self, slot: &Slot) -> String {
        if self.c.is_none() {
            return String::new();
        }
        let plain = match slot.kind {
            SlotKind::Function => c_rules::value_name(&slot.ts_name),
            _ => names::screaming(&slot.ts_name),
        };
        if slot.name == plain {
            return String::new();
        }
        format!(" // C `{}`", escape_controls(&slot.ts_name))
    }

    /// C: what the outline says after a function that C runs by itself, so
    /// that no answer adds the call `src/main.rs` makes (issue #316).
    /// Nothing for any other function.
    fn called_by_main_rs(&self, slot: &Slot) -> &'static str {
        let is = |(module, name): &(String, String)| *module == slot.module && *name == slot.name;
        match &self.c {
            Some(c) if c.before_main.iter().chain(&c.at_exit).any(is) => {
                " // src/main.rs calls it where C runs it by itself: call it only where the C code does"
            }
            _ => "",
        }
    }
}

/// The text of a function before its body, `pub fn a(x: f64) -> f64`, as
/// written (attributes and doc comments left out).
pub fn signature_of(code: &str) -> Option<String> {
    let file: syn::File = syn::parse_str(code).ok()?;
    let syn::Item::Fn(f) = file.items.first()? else {
        return None;
    };
    let start = match &f.vis {
        syn::Visibility::Inherited => f.sig.span_start(),
        vis => syn::spanned::Spanned::span(vis).start(),
    };
    let end = f.block.brace_token.span.open().start();
    let text = slice_lines(code, start, end)?;
    Some(text.split_whitespace().collect::<Vec<_>>().join(" "))
}

/// Token text (`proc_macro2`'s `to_string`) with the spaces Rust code does
/// not write removed, for messages: `& mut self` becomes `&mut self`.
pub fn squash(tokens: &str) -> String {
    let mut out = tokens.trim().to_string();
    for (from, to) in [
        (" :: ", "::"),
        (":: ", "::"),
        (" ::", "::"),
        ("& ", "&"),
        (" ,", ","),
        ("( ", "("),
        (" )", ")"),
        (" <", "<"),
        ("< ", "<"),
        (" >", ">"),
        (" :", ":"),
        ("[ ", "["),
        (" ]", "]"),
        ("' ", "'"),
        ("? ", "?"),
    ] {
        while out.contains(from) {
            out = out.replace(from, to);
        }
    }
    // `name (` and `Fn (` lose the space; `-> (A, B)` keeps it.
    let mut tidy = String::with_capacity(out.len());
    let chars: Vec<char> = out.chars().collect();
    for (i, &c) in chars.iter().enumerate() {
        if c == ' '
            && chars.get(i + 1) == Some(&'(')
            && i > 0
            && (chars[i - 1].is_alphanumeric() || chars[i - 1] == '_' || chars[i - 1] == '>')
            && !(chars[i - 1] == '>' && i > 1 && chars[i - 2] == '-')
        {
            continue;
        }
        tidy.push(c);
    }
    tidy
}

trait SpanStart {
    fn span_start(&self) -> proc_macro2::LineColumn;
}

impl SpanStart for syn::Signature {
    fn span_start(&self) -> proc_macro2::LineColumn {
        match (&self.constness, &self.unsafety) {
            (Some(c), _) => c.span.start(),
            (None, Some(u)) => u.span.start(),
            _ => self.fn_token.span.start(),
        }
    }
}

/// Byte offset of a span position (1-based line, 0-based column in
/// characters) in `text`.
pub fn offset(text: &str, at: proc_macro2::LineColumn) -> Option<usize> {
    let mut line_start = 0;
    for _ in 1..at.line {
        line_start += text[line_start..].find('\n')? + 1;
    }
    let line = &text[line_start..];
    let column = line
        .char_indices()
        .nth(at.column)
        .map_or(line.len(), |(i, _)| i);
    Some(line_start + column)
}

/// The text between two span positions.
pub fn slice_lines(
    text: &str,
    from: proc_macro2::LineColumn,
    to: proc_macro2::LineColumn,
) -> Option<&str> {
    let (a, b) = (offset(text, from)?, offset(text, to)?);
    text.get(a..b)
}

#[cfg(test)]
mod tests;

/// Compiled only in rustport's own tests, to test the runtime's behavior.
#[cfg(test)]
#[path = "runtime_js.rs"]
mod runtime_js_tests;

/// The JavaScript runtime's tests against the output Node recorded
/// (`runtime_js_node/expected.rs`).
#[cfg(test)]
#[path = "runtime_js_node/tests.rs"]
mod runtime_js_node;

/// The Python runtime, compiled the same way, and its tests against the
/// output CPython recorded (`runtime_py/expected.rs`).
#[cfg(test)]
#[path = "runtime_py/mod.rs"]
mod runtime_py_tests;

#[cfg(test)]
#[path = "runtime_py/tests.rs"]
mod runtime_py_cpython;

/// The C runtime, compiled the same way, and its tests against what glibc
/// printed (`runtime_c/expected.rs`, written by `runtime_c/c_expected.c`).
#[cfg(test)]
#[path = "runtime_c/mod.rs"]
mod runtime_c_tests;

#[cfg(test)]
#[path = "runtime_c/tests.rs"]
mod runtime_c_glibc;

/// The Go runtime, compiled the same way, and its tests against what Go
/// 1.27.5 printed (`runtime_go/expected.rs`, written by
/// `runtime_go/go_expected.go`).
#[cfg(test)]
#[path = "runtime_go/mod.rs"]
mod runtime_go_tests;

#[cfg(test)]
#[path = "runtime_go/tests.rs"]
mod runtime_go_go;

/// The JVM runtime, compiled the same way, and its tests against what JDK
/// 25 printed (`runtime_jvm/expected.rs`, written by
/// `runtime_jvm/JvmExpected.java`).
#[cfg(test)]
#[path = "runtime_jvm/mod.rs"]
mod runtime_jvm_tests;

#[cfg(test)]
#[path = "runtime_jvm/tests.rs"]
mod runtime_jvm_jdk;

#[cfg(test)]
#[path = "runtime_jvm/class_tests.rs"]
mod runtime_jvm_classes;
