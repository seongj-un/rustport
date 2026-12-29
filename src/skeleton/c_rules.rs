//! The skeleton rules for C (stage 3 decision 3, `docs/convert-c.md`).
//!
//! - Integers keep their x86_64 Linux width (`int` is `i32`, `long` is
//!   `i64`, `size_t` is `usize`, `char` is `u8`), `double` is `f64`.
//! - A struct whose fields are all values (numbers, `bool`, fixed arrays,
//!   other such structs, enums) is declared by the rules; a struct with a
//!   pointer or flexible array field is the model's to write (who owns
//!   what is not in the types). An enum gets its C values.
//! - A function pointer is `fn(..)` as a parameter and `Option<fn(..)>`
//!   (it may be `NULL`) in a struct, when every function of its C type has
//!   that Rust type (issue #181).
//! - A table of string literals the program only reads is a constant:
//!   `&[&[u8]]` for `char *T[]` (`&[Option<&[u8]>]` when an entry is
//!   `NULL`), `&[[u8; m]]` for `char T[n][m]` (issue #160). So is any other
//!   variable of a rules type whose value literals give: `&[T]` for an
//!   array, the struct or number itself (issue #181).
//! - A variable the program changes is a thread-local of its C type that
//!   starts at its C value, up to [`MAX_STATE`] bytes.
//! - Parameters: values as values, `const char *` as `&[u8]` (no NUL),
//!   `FILE *` as `&c::File`, `const T *` as `&T` (or `&[T]` when a length
//!   follows), `T *` as `&mut T` for a rules type `T`. Any other pointer,
//!   and a pointer return, leaves the signature to the model, with the
//!   reason in the report. Parameters are `mut`: C parameters are local
//!   variables the body may change.
//! - `main(argc, argv)` is `pub fn main(argc: i32, argv: &[Vec<u8>]) ->
//!   i32`; `src/main.rs` calls it with the arguments from [`c::args`] and
//!   exits with what it returns.

use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use super::types::RESERVED_TYPE_NAMES;
use super::{CEntry, RESERVED_MODULES, RustModule, Skeleton, Slot, SlotKind, module_order, names};
use crate::ir::{self, Item, Param, Program, Type, is_length_name};
use crate::text::escape_controls;

/// A type the rules declare: its Rust name, whether it has a `Default`
/// (zero) value, and the bytes it takes, not counting padding.
#[derive(Debug, Clone)]
struct Declared {
    rust: String,
    default: bool,
    bytes: u64,
}

struct Gen<'p> {
    program: &'p Program,
    /// (module file, item name) to the item.
    items: Items<'p>,
    /// Module file to Rust module name.
    modules: BTreeMap<String, String>,
    /// (module file, item name) of every type the rules declare.
    declared: BTreeMap<(String, String), Declared>,
    /// (module file, item name) of structs the model writes, with why.
    model_types: BTreeMap<(String, String), (String, String)>,
    /// (module file, C name) to the Rust name of functions and constants.
    values: BTreeMap<(String, String), String>,
    /// (module file, item name) to the Rust names of a struct's fields, in
    /// order: every value of the struct is written with them.
    fields: BTreeMap<(&'p str, &'p str), Vec<String>>,
    /// The Rust types of the program's functions by their C type
    /// ([`Gen::functions_by_type`]).
    functions: BTreeMap<String, FunctionTypes>,
    /// Values the rules may still write out ([`MAX_ALL_VALUES`]).
    values_left: Cell<usize>,
    notes: Vec<String>,
}

/// The Rust types of the functions of one C type, each with the first
/// function that has it; `None` for functions the model types.
type FunctionTypes = BTreeMap<Option<String>, String>;

/// Every item of a program by its module's file and its name.
type Items<'p> = BTreeMap<(&'p str, &'p str), &'p Item>;

pub(super) fn generate(program: &Program, package: &str) -> Skeleton {
    let mut modules = BTreeMap::new();
    let mut used = BTreeSet::new();
    for module in &program.modules {
        let stem = module
            .file
            .strip_suffix(".c")
            .or_else(|| module.file.strip_suffix(".h"))
            .unwrap_or(&module.file);
        let mut name = names::module(stem);
        if RESERVED_MODULES.contains(&name.as_str())
            || crate::crate_check::CoreRuntime::C.reserves(&name)
            || !names::is_plain_ident(&name)
        {
            name = format!("{name}_c");
        }
        let name = names::unique(name, |n| used.contains(n));
        used.insert(name.clone());
        modules.insert(module.file.clone(), name);
    }
    let items = program.modules.iter().flat_map(|module| {
        module
            .items
            .iter()
            .map(|item| ((module.file.as_str(), item.name()), item))
    });
    let items: Items = items.collect();
    let fields = items.iter().filter_map(|(key, item)| match item {
        Item::Interface(s) => Some((*key, field_names(s))),
        _ => None,
    });
    let mut g = Gen {
        program,
        fields: fields.collect(),
        items,
        modules,
        declared: BTreeMap::new(),
        model_types: BTreeMap::new(),
        values: BTreeMap::new(),
        functions: BTreeMap::new(),
        values_left: Cell::new(MAX_ALL_VALUES),
        notes: Vec::new(),
    };
    g.declare_types();
    g.name_values();
    let mut rust_modules = Vec::new();
    let mut slots = Vec::new();
    for file in module_order(program) {
        let module = program.module(&file).expect("ordered modules exist");
        let (rust, module_slots) = g.module(module);
        rust_modules.push(rust);
        slots.extend(module_slots);
    }
    for u in &program.unsupported {
        g.notes.push(format!(
            "{}:{}: 지원하지 않는 구문({}): {}",
            u.file, u.line, u.construct, u.excerpt
        ));
    }
    let entry = program.entry.as_ref().and_then(|file| {
        let module = g.modules.get(file)?.clone();
        let main = program.module(file)?.items.iter().find_map(|i| match i {
            Item::Function(f) if f.name == "main" => Some(f),
            _ => None,
        })?;
        Some((module, !main.params.is_empty()))
    });
    let by_itself = |functions: &[ir::FunctionName]| -> Vec<(String, String)> {
        let rust = |f: &ir::FunctionName| {
            let name = g.values.get(&(f.file.clone(), f.name.clone()))?;
            Some((g.modules.get(&f.file)?.clone(), name.clone()))
        };
        functions.iter().filter_map(rust).collect()
    };
    let (before_main, at_exit) = (by_itself(&program.before_main), by_itself(&program.at_exit));
    if entry.is_none() {
        let what = if before_main.is_empty() && at_exit.is_empty() {
            "아무것도 하지 않고"
        } else {
            "C가 저절로 부르는 함수(constructor, destructor)만 부르고"
        };
        g.notes.push(format!(
            "main 함수가 없습니다: src/main.rs는 {what} 끝납니다"
        ));
    }
    // The project files each module's prompts show besides its source and
    // own header: everything its files include, directly or not, as the
    // frontend resolved it (issue #37; a header of `#define`s and
    // prototypes has no module, so the modules' imports miss it).
    let mut includes: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for module in &program.modules {
        if !module.includes.is_empty() {
            includes.insert(g.modules[&module.file].clone(), module.includes.clone());
        }
    }
    // c2rust's translation of each function, for the prompt only.
    let mut references = BTreeMap::new();
    for module in &program.modules {
        for item in &module.items {
            if let Item::Function(f) = item
                && let Some(code) = &f.machine_translation
                && let Some(rust) = g.values.get(&(module.file.clone(), f.name.clone()))
            {
                references.insert(format!("{}::{rust}", g.modules[&module.file]), code.clone());
            }
        }
    }
    Skeleton {
        package: package.to_string(),
        modules: rust_modules,
        slots,
        notes: super::one_line_each(g.notes),
        thrown: String::new(),
        impl_generics: BTreeMap::new(),
        python: None,
        script: None,
        go: None,
        java: None,
        c: Some(CEntry {
            module: entry.as_ref().map(|(m, _)| m.clone()),
            argv: entry.is_some_and(|(_, argv)| argv),
            library_calls: program.library_calls.clone(),
            before_main,
            at_exit,
        }),
        references,
        includes,
        // C's file functions take no permission records: no caps.
        mode_caps: super::ModeCaps::default(),
        mode_caps_widened: Vec::new(),
        json_reads: Default::default(),
        model_types: Vec::new(),
        classes: Default::default(),
        above: Default::default(),
        recursion_limit: String::new(),
    }
}

/// `int` is `i32`, `size_t` is `usize` ... (x86_64 Linux).
fn int_name(bits: u8, signed: bool, name: &str) -> String {
    match name {
        "size_t" | "uintptr_t" => return "usize".into(),
        "ssize_t" | "ptrdiff_t" | "intptr_t" => return "isize".into(),
        _ => {}
    }
    format!("{}{bits}", if signed { "i" } else { "u" })
}

/// The note for a type the model writes.
fn model_type_note(file: &str, name: &str, rust: &str, why: &str) -> String {
    format!("{file}: {name} (Rust {rust})는 모델이 정합니다: {why}")
}

/// Whether a type is a C byte (`char`, `unsigned char`, `uint8_t`).
fn is_byte(ty: &Type) -> bool {
    matches!(ty, Type::CInt { bits: 8, name, .. }
        if matches!(name.as_str(), "char" | "unsigned char" | "uint8_t"))
}

/// The C spelling of a type, for reasons and comments.
fn c_text(ty: &Type) -> String {
    match ty {
        Type::CInt { name, .. } => name.clone(),
        Type::CFloat { bits: 32 } => "float".into(),
        Type::CFloat { .. } => "double".into(),
        Type::Boolean => "_Bool".into(),
        Type::Void => "void".into(),
        Type::Named { name, .. } => name.clone(),
        Type::Runtime { name, .. } => name.clone(),
        Type::CPointer {
            target,
            const_target,
        } => {
            if let Type::Function {
                params, returns, ..
            } = target.as_ref()
            {
                let params: Vec<String> = params.iter().map(|p| c_text(&p.ty)).collect();
                let params = if params.is_empty() {
                    "void".to_string()
                } else {
                    params.join(", ")
                };
                return format!("{} (*)({params})", c_text(returns));
            }
            let inner = c_text(target);
            let sep = if inner.ends_with('*') { "" } else { " " };
            let qualifier = if *const_target && !matches!(target.as_ref(), Type::CPointer { .. }) {
                "const "
            } else {
                ""
            };
            format!("{qualifier}{inner}{sep}*")
        }
        Type::CArray { .. } => {
            // `char[3][6]` is three rows of six: outer length first.
            let mut lengths = String::new();
            let mut inner = ty;
            while let Type::CArray { element, len } = inner {
                let _ = match len {
                    Some(n) => write!(lengths, "[{n}]"),
                    None => write!(lengths, "[]"),
                };
                inner = element;
            }
            format!("{}{lengths}", c_text(inner))
        }
        Type::Function { .. } => "function".into(),
        Type::Other { text } => text.clone(),
        other => format!("{other:?}"),
    }
}

/// A Rust byte string literal.
fn byte_literal(bytes: &[u8]) -> String {
    let mut out = String::from("b\"");
    for &b in bytes {
        match b {
            b'"' => out.push_str("\\\""),
            b'\\' => out.push_str("\\\\"),
            b'\n' => out.push_str("\\n"),
            b'\t' => out.push_str("\\t"),
            b'\r' => out.push_str("\\r"),
            0x20..=0x7e => out.push(b as char),
            _ => {
                let _ = write!(out, "\\x{b:02x}");
            }
        }
    }
    out.push('"');
    out
}

/// Whether a type is one [`string_table`] can write: `char *T[]` or
/// `char T[][m]`.
fn is_string_table(ty: &Type) -> bool {
    matches!(ty, Type::CArray { element, .. } if match element.as_ref() {
        Type::CPointer { target, .. } => is_byte(target),
        Type::CArray { element, .. } => is_byte(element),
        _ => false,
    })
}

/// Most bytes of a changed variable the rules give its C type: the array
/// passes over the stack on its way to the thread-local, and a bigger one
/// is a `Vec` in Rust, which the model writes.
const MAX_STATE: u64 = 64 * 1024;

/// Most values the rules write out for one variable: every prompt shows the
/// constants.
const MAX_VALUES: usize = 1024;

/// The same for all variables of a program: `int T[1024] = {1};` is one
/// short line of C each.
const MAX_ALL_VALUES: usize = 64 * MAX_VALUES;

/// Longest chain of typedefs followed.
const MAX_TYPEDEFS: usize = 64;

/// Most rounds of [`Gen::declare_types`]. One declares every type written
/// after what it uses; only pointers to functions name later structs.
const MAX_ROUNDS: usize = 64;

/// The variants of a rules enum with their values, in order.
fn variants(e: &ir::EnumDecl) -> Vec<(String, i64)> {
    let mut used = BTreeSet::new();
    let values = e
        .members
        .iter()
        .filter_map(|m| m.value.as_ref()?.as_i64().map(|v| (&m.name, v)));
    values
        .map(|(name, value)| {
            let variant = names::unique(names::pascal(name), |n| used.contains(n));
            used.insert(variant.clone());
            (variant, value)
        })
        .collect()
}

/// Whether an initial value is zero throughout: `0`, or `null` for an
/// element C code leaves out.
fn is_zero(value: &serde_json::Value) -> bool {
    match value {
        serde_json::Value::Null => true,
        serde_json::Value::Number(n) => n.as_i64() == Some(0),
        serde_json::Value::String(text) => text.is_empty(),
        serde_json::Value::Array(values) => values.iter().all(is_zero),
        _ => false,
    }
}

/// A whole number that fits the Rust integer type `rust`.
fn integer(rust: &str, value: &serde_json::Value, byte: bool) -> Option<String> {
    let mut v = match value {
        serde_json::Value::Null => 0,
        serde_json::Value::Number(n) => n
            .as_i64()
            .map(i128::from)
            .or_else(|| n.as_u64().map(i128::from))?,
        _ => return None,
    };
    // x86_64 `char` is signed: clang gives `'\xe9'` as -23, which is the
    // byte 0xE9 in the `u8` the rules use.
    if byte && (-128..0).contains(&v) {
        v += 256;
    }
    let fits = match rust {
        "u8" => u8::try_from(v).is_ok(),
        "u16" => u16::try_from(v).is_ok(),
        "u32" => u32::try_from(v).is_ok(),
        "u64" | "usize" => u64::try_from(v).is_ok(),
        "i8" => i8::try_from(v).is_ok(),
        "i16" => i16::try_from(v).is_ok(),
        "i32" => i32::try_from(v).is_ok(),
        "i64" | "isize" => i64::try_from(v).is_ok(),
        _ => false,
    };
    fits.then(|| v.to_string())
}

/// A constant the rules write.
struct Constant {
    /// What its comment adds to the C name.
    about: &'static str,
    ty: String,
    value: String,
}

/// The constant of a table of string literals (`entries`, as the frontend
/// reads them: a text or `null` for each element). A `char *` is its text
/// without the NUL, as everywhere, so `NULL` needs an `Option`; a row of
/// `char T[n][m]` is an array and keeps every byte.
fn string_table(element: &Type, entries: &[serde_json::Value]) -> Option<Constant> {
    let texts: Vec<Option<&str>> = entries.iter().map(serde_json::Value::as_str).collect();
    let (about, ty, lines): (_, String, Vec<String>) = match element {
        Type::CPointer { target, .. } if is_byte(target) => {
            if texts.iter().all(Option::is_some) {
                let line = |t: &Option<&str>| byte_literal(t.unwrap_or_default().as_bytes());
                ("", "&[&[u8]]".into(), texts.iter().map(line).collect())
            } else {
                let line = |t: &Option<&str>| match t {
                    Some(t) => format!("Some({})", byte_literal(t.as_bytes())),
                    None => "None".to_string(),
                };
                (
                    ": `None` is NULL",
                    "&[Option<&[u8]>]".into(),
                    texts.iter().map(line).collect(),
                )
            }
        }
        Type::CArray {
            element,
            len: Some(width),
        } if is_byte(element) => {
            let width = usize::try_from(*width).ok()?;
            let mut lines = Vec::new();
            for text in &texts {
                let mut row = text.as_ref()?.as_bytes().to_vec();
                if row.len() > width {
                    return None;
                }
                row.resize(width, 0);
                lines.push(format!("*{}", byte_literal(&row)));
            }
            (
                ": each row whole, with the NULs after its text",
                format!("&[[u8; {width}]]"),
                lines,
            )
        }
        _ => return None,
    };
    let lines: String = lines.iter().map(|l| format!("    {l},\n")).collect();
    Some(Constant {
        about,
        ty,
        value: format!("&[\n{lines}]"),
    })
}

/// The Rust name of a C function, field or parameter, when no other name in
/// its place gives the same.
pub(super) fn value_name(name: &str) -> String {
    names::value(names::snake(name))
}

/// The Rust names of the fields of a struct or the parameters of a function,
/// in order. C tells `n` from `N`, which are both `n` here: one that is
/// written so in C keeps it, and the other is `n2` (issue #242).
fn value_names<'n>(names: impl Iterator<Item = &'n str>) -> Vec<String> {
    let mut all: Vec<(&str, String)> = names.map(|name| (name, value_name(name))).collect();
    let mut given = names::Given::default();
    for as_written in [true, false] {
        for (name, rust) in &mut all {
            if (names::bare(&value_name(name)) == *name) == as_written {
                *rust = given.give(std::mem::take(rust), |_| Vec::new());
            }
        }
    }
    all.into_iter().map(|(_, rust)| rust).collect()
}

fn field_names(s: &ir::Interface) -> Vec<String> {
    value_names(s.fields.iter().map(|f| f.name.as_str()))
}

/// The modules that have each type, by its file and name: its own, those
/// that import it and those whose declarations name it.
fn seen_by<'p>(
    program: &'p Program,
    items: &Items<'p>,
) -> BTreeMap<(&'p str, &'p str), BTreeSet<usize>> {
    let mut seen_by: BTreeMap<(&str, &str), BTreeSet<usize>> = BTreeMap::new();
    for (at, module) in program.modules.iter().enumerate() {
        let own = module.items.iter().filter(|item| item.is_type());
        let own = own.map(|item| (module.file.as_str(), item.name()));
        let imported = module.imports.iter().flat_map(|import| {
            let file = import.file.as_deref();
            let names = import.names.iter().filter(|n| n.type_only);
            names.filter_map(move |n| Some((file?, n.name.as_str())))
        });
        for of in own.chain(imported).chain(used_types(module, items)) {
            seen_by.entry(of).or_default().insert(at);
        }
    }
    seen_by
}

/// The types a module's declarations name, by module file and item name:
/// those of its fields, parameters and variables, and the structs and enums
/// the first value of a variable is written with (`PointS { x: 1, y: 2 }`
/// for a variable of the typedef `Point`).
fn used_types<'p>(module: &'p ir::Module, items: &Items<'p>) -> BTreeSet<(&'p str, &'p str)> {
    /// `seen` has the types behind which nothing is left to find.
    fn add_written<'p>(
        ty: &'p Type,
        items: &Items<'p>,
        seen: &mut BTreeSet<(&'p str, &'p str)>,
        out: &mut BTreeSet<(&'p str, &'p str)>,
    ) {
        match ty {
            Type::CArray { element, .. } => add_written(element, items, seen, out),
            Type::Named { name, file, .. } => {
                let key = (file.as_str(), name.as_str());
                if !seen.insert(key) {
                    return;
                }
                match items.get(&key) {
                    Some(Item::TypeAlias(t)) => add_written(&t.ty, items, seen, out),
                    Some(Item::Interface(s)) => {
                        out.insert(key);
                        for field in &s.fields {
                            add_written(&field.ty, items, seen, out);
                        }
                    }
                    Some(Item::Enum(_)) => {
                        out.insert(key);
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }
    fn add<'t>(ty: &'t Type, out: &mut BTreeSet<(&'t str, &'t str)>) {
        match ty {
            Type::Named { name, file, .. } => {
                out.insert((file, name));
            }
            Type::CPointer { target, .. } => add(target, out),
            Type::CArray { element, .. } => add(element, out),
            Type::Function {
                params, returns, ..
            } => {
                params.iter().for_each(|p| add(&p.ty, out));
                add(returns, out);
            }
            _ => {}
        }
    }
    let mut out = BTreeSet::new();
    let mut seen = BTreeSet::new();
    for item in &module.items {
        match item {
            Item::Interface(s) => s.fields.iter().for_each(|f| add(&f.ty, &mut out)),
            Item::TypeAlias(t) => add(&t.ty, &mut out),
            Item::Const(c) => {
                add(&c.ty, &mut out);
                if c.literal.is_some() {
                    add_written(&c.ty, items, &mut seen, &mut out);
                }
            }
            Item::Function(f) => {
                f.params.iter().for_each(|p| add(&p.ty, &mut out));
                add(&f.returns, &mut out);
            }
            Item::Enum(_) | Item::Class(_) => {}
        }
    }
    out
}

/// Whether C code opens a file for writing (`fopen(p, "w")`, `"a"`): such
/// a function may call the runtime's `rt_` functions. Generous on purpose.
pub fn writes_files(source: &str) -> bool {
    source.split("fopen(").skip(1).any(|rest| {
        let call = rest.split(')').next().unwrap_or("");
        call.split('"')
            .skip(1)
            .step_by(2)
            .any(|lit| lit.starts_with('w') || lit.starts_with('a'))
    })
}

impl<'p> Gen<'p> {
    /// The Rust type of a value of `ty` (a field, a return, a parameter
    /// passed by value), when the rules can write it.
    fn value_ty(&self, ty: &Type) -> Option<String> {
        match ty {
            Type::CInt { bits, signed, name } => Some(int_name(*bits, *signed, name)),
            Type::CFloat { bits: 32 } => Some("f32".into()),
            Type::CFloat { bits: 64 } => Some("f64".into()),
            Type::Boolean => Some("bool".into()),
            Type::Named { name, file, .. } => self
                .declared
                .get(&(file.clone(), name.clone()))
                .map(|d| d.rust.clone()),
            Type::CArray {
                element,
                len: Some(n),
            } => self.value_ty(element).map(|e| format!("[{e}; {n}]")),
            Type::CPointer { target, .. } => match target.as_ref() {
                Type::Function {
                    params, returns, ..
                } => self
                    .fn_pointer(params, returns)
                    .ok()
                    .map(|t| format!("Option<{t}>")),
                _ => None,
            },
            _ => None,
        }
    }

    /// The item a type names.
    fn item(&self, file: &str, name: &str) -> Option<&Item> {
        self.items.get(&(file, name)).copied()
    }

    /// The type behind typedefs.
    fn plain<'t>(&'t self, ty: &'t Type) -> &'t Type {
        let mut ty = ty;
        // A typedef names an earlier one, so a chain ends.
        for _ in 0..MAX_TYPEDEFS {
            match ty {
                Type::Named { name, file, .. } => match self.item(file, name) {
                    Some(Item::TypeAlias(t)) => ty = &t.ty,
                    _ => break,
                },
                _ => break,
            }
        }
        ty
    }

    /// A type as C compares it: typedefs replaced by what they name, `char`
    /// and `unsigned char`, `long` and `long long` as one. `None` for one
    /// with a function pointer in it or nested deeper than `left`.
    fn c_type(&self, ty: &Type, left: usize) -> Option<String> {
        let left = left.checked_sub(1)?;
        Some(match self.plain(ty) {
            Type::CInt { bits, signed, .. } => format!("{}{bits}", if *signed { "i" } else { "u" }),
            Type::CPointer {
                target,
                const_target,
            } => {
                let kind = if *const_target { "const" } else { "mut" };
                format!("*{kind} {}", self.c_type(target, left)?)
            }
            Type::Named { name, file, .. } => format!("{file}:{name}"),
            Type::Function { .. } => return None,
            ty => format!("{ty:?}"),
        })
    }

    /// The C type of a function; `None` when function pointers are part of
    /// it.
    fn function_type(&self, params: &[Param], returns: &Type) -> Option<String> {
        let params: Option<Vec<String>> = params
            .iter()
            .map(|p| self.c_type(&p.ty, MAX_TYPEDEFS))
            .collect();
        let returns = self.c_type(returns, MAX_TYPEDEFS)?;
        Some(format!("{returns} ({})", params?.join(", ")))
    }

    /// `fn(&Job, &Job) -> i32` of a function with these parameters.
    fn fn_text(&self, params: &[String], returns: &Type) -> Option<String> {
        let returned = match self.plain(returns) {
            Type::Void => String::new(),
            ty => format!(" -> {}", self.value_ty(ty)?),
        };
        Some(format!("fn({}){returned}", params.join(", ")))
    }

    /// The Rust type of every function of the program but `main`, by its C
    /// type.
    fn functions_by_type(&self) -> BTreeMap<String, FunctionTypes> {
        let mut found: BTreeMap<String, FunctionTypes> = BTreeMap::new();
        for item in self.program.modules.iter().flat_map(|m| &m.items) {
            if let Item::Function(f) = item
                && f.name != "main"
                && let Some(ty) = self.function_type(&f.params, &f.returns)
            {
                let rust = self
                    .param_types(f, true)
                    .ok()
                    .and_then(|params| self.fn_text(&params, &f.returns));
                let types = found.entry(ty).or_default();
                types.entry(rust).or_insert_with(|| f.name.clone());
            }
        }
        found
    }

    /// `fn(&Job, &Job) -> i32` for a pointer to such a function, or why the
    /// rules do not write it.
    ///
    /// A pointer's type does not say what a function's body does: `const
    /// int *` is a slice in a function that indexes it and a reference in
    /// one that does not. So every function of the program with this C type
    /// must have this Rust type, or a body could not pass it.
    fn fn_pointer(&self, params: &[Param], returns: &Type) -> Result<String, String> {
        let Some(c_type) = self.function_type(params, returns) else {
            return Err("함수 포인터를 주고받는 함수 포인터".into());
        };
        let mut types = Vec::new();
        for (i, p) in params.iter().enumerate() {
            let ty = self
                .param_ty(self.plain(&p.ty), false, false)
                .map_err(|why| format!("함수 포인터의 인자 {}({}): {why}", i + 1, c_text(&p.ty)))?;
            types.push(ty);
        }
        let rust = self
            .fn_text(&types, returns)
            .ok_or_else(|| format!("함수 포인터의 반환 타입({})", c_text(returns)))?;
        let other = self.functions.get(&c_type).and_then(|types| {
            types
                .iter()
                .find(|(ty, _)| ty.as_deref() != Some(rust.as_str()))
        });
        match other {
            Some((_, name)) => Err(format!(
                "함수 포인터: 타입이 같은 함수 {name}의 매개변수가 {rust}와 맞지 않습니다"
            )),
            None => Ok(rust),
        }
    }

    /// What `write` gives within the values left for one variable
    /// ([`MAX_VALUES`]) and for the program, which it uses up.
    fn within_limits<T>(&self, write: impl FnOnce(&mut usize) -> Option<T>) -> Option<T> {
        let total = self.values_left.get();
        let most = MAX_VALUES.min(total);
        let mut left = most;
        let written = write(&mut left)?;
        self.values_left.set(total - (most - left));
        Some(written)
    }

    /// The Rust expression of a value of `ty` that literals give (`value`,
    /// as the frontend writes it), usable in a constant. `None` when the
    /// type is not the rules', the value does not fit it, or it takes more
    /// than `left` values to write (long names count too).
    fn value_text(&self, ty: &Type, value: &serde_json::Value, left: &mut usize) -> Option<String> {
        use serde_json::Value;
        *left = left.checked_sub(1)?;
        match ty {
            Type::CInt { bits, signed, name } => {
                integer(&int_name(*bits, *signed, name), value, is_byte(ty))
            }
            Type::CFloat { bits } => {
                let v = match value {
                    Value::Null => 0.0,
                    Value::Number(n) => n.as_f64()?,
                    _ => return None,
                };
                Some(if *bits == 32 {
                    format!("{:?}", v as f32)
                } else {
                    format!("{v:?}")
                })
            }
            Type::Boolean => match value {
                Value::Null => Some("false".into()),
                Value::Number(n) => Some((n.as_i64()? != 0).to_string()),
                _ => None,
            },
            Type::Named { name, file, .. } => {
                let rust = &self.declared.get(&(file.clone(), name.clone()))?.rust;
                match self.item(file, name)? {
                    Item::TypeAlias(t) => self.value_text(&t.ty, value, left),
                    Item::Enum(e) => {
                        let value = match value {
                            Value::Null => 0,
                            value => value.as_i64()?,
                        };
                        let (variant, _) = variants(e).into_iter().find(|(_, v)| *v == value)?;
                        *left = left.checked_sub((rust.len() + variant.len()) / 64)?;
                        Some(format!("{rust}::{variant}"))
                    }
                    Item::Interface(s) => {
                        let given: &[Value] = match value {
                            Value::Array(values) if values.len() <= s.fields.len() => values,
                            value if is_zero(value) => &[],
                            _ => return None,
                        };
                        let names: usize = s.fields.iter().map(|f| f.name.len()).sum();
                        *left = left.checked_sub((rust.len() + names) / 64)?;
                        let mut fields = Vec::new();
                        let names = &self.fields[&(file.as_str(), name.as_str())];
                        for (i, (f, name)) in s.fields.iter().zip(names).enumerate() {
                            let value = given.get(i).unwrap_or(&Value::Null);
                            let text = self.value_text(&f.ty, value, left)?;
                            fields.push(format!("{name}: {text}"));
                        }
                        Some(format!("{rust} {{ {} }}", fields.join(", ")))
                    }
                    _ => None,
                }
            }
            Type::CArray {
                element,
                len: Some(len),
            } => {
                if let Value::String(text) = value {
                    if !is_byte(element) {
                        return None;
                    }
                    let mut bytes = text.as_bytes().to_vec();
                    let len = usize::try_from(*len).ok()?;
                    // The NULs are written out too.
                    *left = left.checked_sub(len / 16)?;
                    if bytes.len() > len {
                        return None;
                    }
                    if !bytes.is_empty() {
                        bytes.resize(len, 0);
                        return Some(format!("*{}", byte_literal(&bytes)));
                    }
                }
                if is_zero(value) {
                    let zero = self.value_text(element, &Value::Null, left)?;
                    return Some(format!("[{zero}; {len}]"));
                }
                let texts = self.elements(element, *len, value, left)?;
                Some(format!("[{}]", texts.join(", ")))
            }
            Type::CPointer { target, .. } if matches!(**target, Type::Function { .. }) => {
                is_zero(value).then(|| "None".to_string())
            }
            _ => None,
        }
    }

    /// The Rust expressions of the elements of an array that is not all
    /// zero, those left out included.
    fn elements(
        &self,
        element: &Type,
        len: u64,
        value: &serde_json::Value,
        left: &mut usize,
    ) -> Option<Vec<String>> {
        let values = value.as_array()?;
        let len = usize::try_from(len).ok()?;
        if values.len() > len || len > MAX_VALUES {
            return None;
        }
        (0..len)
            .map(|i| {
                let value = values.get(i).unwrap_or(&serde_json::Value::Null);
                self.value_text(element, value, left)
            })
            .collect()
    }

    /// The bytes a value of a rules type takes, not counting the padding of
    /// a struct. An element of no bytes (`int T[50000000][0]`) counts as one,
    /// so that every array has a limit.
    fn bytes(&self, ty: &Type) -> Option<u64> {
        match ty {
            Type::CInt { bits, .. } | Type::CFloat { bits } => Some(u64::from(*bits) / 8),
            Type::Boolean => Some(1),
            Type::CArray {
                element,
                len: Some(len),
            } => self.bytes(element)?.max(1).checked_mul(*len),
            Type::Named { name, file, .. } => self
                .declared
                .get(&(file.clone(), name.clone()))
                .map(|d| d.bytes),
            _ => Some(8),
        }
    }

    /// The Rust type of a variable the rules give its C type: not a table
    /// of texts, which has reasons of its own, and not too big for
    /// [`MAX_STATE`].
    fn variable_ty(&self, c: &ir::Const) -> Option<String> {
        let ty = self.value_ty(&c.ty)?;
        (self.bytes(&c.ty)? <= MAX_STATE).then_some(ty)
    }

    fn has_default(&self, ty: &Type) -> bool {
        match ty {
            Type::Named { name, file, .. } => self
                .declared
                .get(&(file.clone(), name.clone()))
                .is_some_and(|d| d.default),
            Type::CArray {
                element,
                len: Some(n),
            } => *n <= 32 && self.has_default(element),
            _ => true,
        }
    }

    /// Which structs, enums and typedefs the rules declare: enums with
    /// distinct values, then structs and typedefs whose types the rules
    /// can write, until nothing more can be added.
    fn declare_types(&mut self) {
        let program = self.program;
        // A module has one place for a name, so the types it has get
        // different ones: `typedef struct point Point;` of a header and the
        // `struct point` of another file (issue #316).
        let seen_by = seen_by(program, &self.items);
        let mut taken = vec![BTreeSet::from(["Arg".to_string()]); program.modules.len()];
        let mut numbers = names::Numbers::default();
        let mut rust_name = |file: &'p str, name: &'p str| {
            // Every module imports `crate::c::Arg`: a C type `arg` must not
            // take that name (issue #28). Nor may `option`, `vec` or
            // `string` hide Rust's: a table with `NULL` is of `Option`,
            // `main` takes a `Vec`, and bodies use the rest of the prelude
            // (PR #174 review).
            let seen_by = &seen_by[&(file, name)];
            let n = numbers.unique(names::pascal(name), seen_by, |n| {
                RESERVED_TYPE_NAMES.contains(&n) || seen_by.iter().any(|at| taken[*at].contains(n))
            });
            for at in seen_by {
                taken[*at].insert(n.clone());
            }
            n
        };
        for module in &program.modules {
            for item in &module.items {
                if let Item::Enum(e) = item {
                    let values: Vec<i64> = e
                        .members
                        .iter()
                        .filter_map(|m| m.value.as_ref().and_then(|v| v.as_i64()))
                        .collect();
                    let distinct: BTreeSet<i64> = values.iter().copied().collect();
                    let key = (module.file.clone(), e.name.clone());
                    if e.members.is_empty() || distinct.len() != e.members.len() {
                        let rust = rust_name(&module.file, &e.name);
                        let why = "값이 겹치거나 비어 있는 enum";
                        self.notes
                            .push(model_type_note(&module.file, &e.name, &rust, why));
                        self.model_types.insert(key, (rust, why.into()));
                    } else {
                        self.declared.insert(
                            key,
                            Declared {
                                rust: rust_name(&module.file, &e.name),
                                default: false,
                                // `#[repr(i32)]` when the values fit.
                                bytes: if values.iter().all(|v| i32::try_from(*v).is_ok()) {
                                    4
                                } else {
                                    8
                                },
                            },
                        );
                    }
                }
            }
        }
        let mut names_of: BTreeMap<(String, String), String> = BTreeMap::new();
        for module in &program.modules {
            for item in &module.items {
                if matches!(item, Item::Interface(_) | Item::TypeAlias(_)) {
                    names_of.insert(
                        (module.file.clone(), item.name().to_string()),
                        rust_name(&module.file, item.name()),
                    );
                }
            }
        }
        for _ in 0..MAX_ROUNDS {
            self.functions = self.functions_by_type();
            let mut added = false;
            for module in &program.modules {
                for item in &module.items {
                    let key = (module.file.clone(), item.name().to_string());
                    if self.declared.contains_key(&key) {
                        continue;
                    }
                    let (ok, default, bytes) = match item {
                        Item::Interface(s) => (
                            !s.fields.is_empty()
                                && s.fields.iter().all(|f| self.value_ty(&f.ty).is_some()),
                            s.fields.iter().all(|f| self.has_default(&f.ty)),
                            s.fields
                                .iter()
                                .try_fold(0u64, |sum, f| sum.checked_add(self.bytes(&f.ty)?)),
                        ),
                        Item::TypeAlias(t) => (
                            self.value_ty(&t.ty).is_some(),
                            self.has_default(&t.ty),
                            self.bytes(&t.ty),
                        ),
                        _ => continue,
                    };
                    if ok {
                        self.declared.insert(
                            key.clone(),
                            Declared {
                                rust: names_of[&key].clone(),
                                default,
                                // Past 64 bits is past every limit.
                                bytes: bytes.unwrap_or(u64::MAX),
                            },
                        );
                        added = true;
                    }
                }
            }
            if !added {
                break;
            }
        }
        self.functions = self.functions_by_type();
        for module in &program.modules {
            for item in &module.items {
                let key = (module.file.clone(), item.name().to_string());
                if self.declared.contains_key(&key) || self.model_types.contains_key(&key) {
                    continue;
                }
                let why = match item {
                    Item::Interface(s) => {
                        let fields: Vec<String> = s
                            .fields
                            .iter()
                            .filter(|f| self.value_ty(&f.ty).is_none())
                            .map(|f| format!("{}: {}", f.name, c_text(&f.ty)))
                            .collect();
                        if fields.is_empty() {
                            "필드가 없는 구조체".to_string()
                        } else {
                            format!("포인터나 크기 없는 배열 필드({})", fields.join(", "))
                        }
                    }
                    Item::TypeAlias(t) => format!("규칙으로 옮기지 못하는 타입({})", c_text(&t.ty)),
                    _ => continue,
                };
                self.notes.push(model_type_note(
                    &module.file,
                    item.name(),
                    &names_of[&key],
                    &why,
                ));
                self.model_types
                    .insert(key.clone(), (names_of[&key].clone(), why));
            }
        }
    }

    /// Rust names of functions and constants. C's `isEmpty` and `is_empty`
    /// are both `is_empty`: they get two names where one file can use both
    /// (issue #242).
    ///
    /// A file can use what any other file defines but its `static` names: it
    /// may read the declaration in a header another header reads, or write
    /// it itself (`extern int count;`), which the program here does not say
    /// (issue #316). So such a name is told apart from all of the program's,
    /// and a file's own from those and the file's others.
    fn name_values(&mut self) {
        let program = self.program;
        let items = || {
            let modules = program.modules.iter().enumerate();
            modules.flat_map(|(at, m)| m.items.iter().map(move |item| (at, m, item)))
        };
        // The Rust names given, with the C names each is for: those of every
        // file, those other files can use, and those of one file alone.
        // Functions and constants live in the value namespace, the declared
        // types in the type namespace: only values can clash.
        let mut all: BTreeMap<String, BTreeSet<&str>> = BTreeMap::new();
        let mut shared: BTreeMap<String, &str> = BTreeMap::new();
        let mut alone: BTreeMap<(usize, String), &str> = BTreeMap::new();
        let mut numbers = names::Numbers::default();
        // The model reads calls of `is_empty` in the C code: the function C
        // calls so keeps the name, and `isEmpty` is `is_empty2`.
        for as_written in [true, false] {
            for (at, module, item) in items() {
                let (name, rust, own) = match item {
                    Item::Function(f) => {
                        // A header's is for all its readers.
                        let copied = f.decorators.iter().any(|d| d == "static");
                        (f.name.as_str(), value_name(&f.name), !f.exported && !copied)
                    }
                    Item::Const(c) => (
                        c.name.as_str(),
                        names::screaming(&c.name),
                        !c.exported && !module.file.ends_with(".h"),
                    ),
                    _ => continue,
                };
                if (names::bare(&rust) == name) != as_written {
                    continue;
                }
                // A changed variable has a thread-local too.
                let changed = matches!(item, Item::Const(c) if c.mutated);
                let state = |n: &str| changed.then(|| super::c_state_name(n));
                // One C name twice is no clash: a file's own function hides
                // the one of another file, and is not imported over.
                let taken = |n: &str| {
                    let other = |of: &&str| *of != name;
                    if own {
                        let here = alone.get(&(at, n.to_string()));
                        here.is_some_and(other) || shared.get(n).is_some_and(other)
                    } else {
                        all.get(n).is_some_and(|of| of.iter().any(other))
                    }
                };
                let taken = |n: &str| taken(n) || state(n).is_some_and(|state| taken(&state));
                let rust = numbers.unique(rust, (own.then_some(at), changed), taken);
                for given in state(&rust).into_iter().chain([rust.clone()]) {
                    all.entry(given.clone()).or_default().insert(name);
                    if own {
                        alone.insert((at, given), name);
                    } else {
                        shared.insert(given, name);
                    }
                }
                self.values
                    .insert((module.file.clone(), name.to_string()), rust);
            }
        }
    }
}

impl Gen<'_> {
    /// The thread-local of a changed variable.
    fn state(&self, file: &str, name: &str) -> String {
        super::c_state_name(&self.values[&(file.to_string(), name.to_string())])
    }

    /// The Rust module of a C module and its slots.
    fn module(&mut self, module: &ir::Module) -> (RustModule, Vec<Slot>) {
        let rust_mod = self.modules[&module.file].clone();
        let mut header = format!(
            "//! Converted from C `{}` by rustport.\n\n",
            escape_controls(&module.file)
        );
        header.push_str("use crate::c;\nuse crate::c::Arg;\n");
        let own: BTreeSet<&String> = self
            .values
            .iter()
            .filter(|((file, _), _)| *file == module.file)
            .map(|(_, rust)| rust)
            .collect();
        let own_states: BTreeSet<String> = module
            .items
            .iter()
            .filter(|i| matches!(i, Item::Const(c) if c.mutated))
            .map(|i| self.state(&module.file, i.name()))
            .collect();
        let mut imported = BTreeSet::new();
        for import in &module.imports {
            let Some(target) = &import.file else { continue };
            let Some(target_mod) = self.modules.get(target) else {
                continue;
            };
            let mut names: Vec<String> = import
                .names
                .iter()
                .filter_map(|n| {
                    let key = (target.clone(), n.name.clone());
                    // Code reads and changes a variable through its
                    // thread-local, not the function that starts it.
                    if let Some(Item::Const(c)) = self.item(target, &n.name)
                        && c.mutated
                        && self.variable_ty(c).is_some()
                    {
                        return Some(self.state(target, &c.name));
                    }
                    self.declared
                        .get(&key)
                        .map(|d| d.rust.clone())
                        .or_else(|| self.values.get(&key).cloned())
                })
                .filter(|n| !own.contains(n) && !own_states.contains(n))
                .collect();
            names.sort();
            names.dedup();
            if !names.is_empty() {
                let _ = writeln!(header, "use crate::{target_mod}::{{{}}};", names.join(", "));
            }
            imported.extend(
                import
                    .names
                    .iter()
                    .map(|n| (target.as_str(), n.name.as_str())),
            );
        }
        // Types of files no `#include` line leads to (`struct list;` in a
        // header, its fields in another file's `.c`).
        let mut more: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
        for (file, name) in used_types(module, &self.items) {
            if file != module.file
                && !imported.contains(&(file, name))
                && let Some(target_mod) = self.modules.get(file)
                && let Some(d) = self.declared.get(&(file.to_string(), name.to_string()))
            {
                more.entry(target_mod).or_default().insert(&d.rust);
            }
        }
        for (target_mod, names) in more {
            let names: Vec<&str> = names.into_iter().collect();
            let _ = writeln!(header, "use crate::{target_mod}::{{{}}};", names.join(", "));
        }
        let mut slots = Vec::new();
        for item in &module.items {
            let key = (module.file.clone(), item.name().to_string());
            if let Some((rust, why)) = self.model_types.get(&key) {
                let _ = write!(
                    header,
                    "\n// C `{} {}` (Rust `{rust}`) is written with the functions: {}\n",
                    if matches!(item, Item::Enum(_)) {
                        "enum"
                    } else if matches!(item, Item::TypeAlias(_)) {
                        "typedef"
                    } else {
                        "struct"
                    },
                    escape_controls(item.name()),
                    escape_controls(why)
                );
                continue;
            }
            match item {
                Item::Interface(s) => {
                    let d = &self.declared[&key];
                    let derive = if d.default {
                        "Debug, Clone, Copy, Default, PartialEq"
                    } else {
                        "Debug, Clone, Copy, PartialEq"
                    };
                    let _ = write!(
                        header,
                        "\n/// C `struct {}`.\n#[derive({derive})]\npub struct {} {{\n",
                        escape_controls(&s.name),
                        d.rust
                    );
                    let names = &self.fields[&(module.file.as_str(), s.name.as_str())];
                    for (f, name) in s.fields.iter().zip(names) {
                        let ty = self
                            .value_ty(&f.ty)
                            .expect("declared structs have value fields");
                        if *name != value_name(&f.name) {
                            let _ = writeln!(header, "    /// C `{}`.", escape_controls(&f.name));
                        }
                        let _ = writeln!(header, "    pub {name}: {ty},");
                    }
                    header.push_str("}\n");
                }
                Item::Enum(e) => {
                    let d = &self.declared[&key];
                    let variants = variants(e);
                    let repr = if variants.iter().all(|(_, v)| i32::try_from(*v).is_ok()) {
                        "i32"
                    } else {
                        "i64"
                    };
                    let _ = write!(
                        header,
                        "\n/// C `enum {}`.\n#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]\n#[repr({repr})]\npub enum {} {{\n",
                        escape_controls(&e.name),
                        d.rust
                    );
                    for (m, (variant, v)) in e.members.iter().zip(&variants) {
                        let _ = writeln!(
                            header,
                            "    /// C `{}`.\n    {variant} = {v},",
                            escape_controls(&m.name)
                        );
                    }
                    header.push_str("}\n");
                }
                Item::TypeAlias(t) => {
                    let d = &self.declared[&key];
                    let ty = self
                        .value_ty(&t.ty)
                        .expect("declared aliases have a value type");
                    // The frontend gives an enum as an integer type when a
                    // Rust enum cannot hold what the program puts in it.
                    let (what, about) = if !t.snippet.source.starts_with("enum") {
                        ("typedef", "")
                    } else if t.name == "bool" {
                        (
                            "enum",
                            ", an integer as in C: a comparison or any other number may be put in it",
                        )
                    } else {
                        (
                            "enum",
                            ", an integer as in C: a Rust enum cannot hold combined or equal values",
                        )
                    };
                    let _ = write!(
                        header,
                        "\n/// C `{what} {}`{about}.\npub type {} = {ty};\n",
                        escape_controls(&t.name),
                        d.rust
                    );
                }
                Item::Const(c) => match self.constant(c) {
                    Some(Constant { about, ty, value }) => {
                        let rust = &self.values[&key];
                        let _ = write!(
                            header,
                            "\n/// C `{}`{about}.\npub const {rust}: {ty} = {value};\n",
                            escape_controls(&c.name)
                        );
                    }
                    None => {
                        let slot = self.constant_slot(module, &rust_mod, c);
                        if c.mutated
                            && let Some(ty) = self.variable_ty(c)
                        {
                            let state = slot.state_name();
                            let state = super::shared_state_decl(&c.name, &state, &slot.name, &ty);
                            let _ = write!(header, "\n{state}\n");
                        }
                        if let Some(why) = &slot.unmapped {
                            self.notes.push(format!(
                                "{}: 전역 변수 {}의 타입과 초기값은 모델이 정합니다: {why}",
                                module.file, c.name
                            ));
                        }
                        slots.push(slot);
                    }
                },
                Item::Function(f) => {
                    let slot = self.function_slot(module, &rust_mod, f);
                    if let Some(why) = &slot.unmapped {
                        self.notes.push(format!(
                            "{}: {}의 시그니처를 규칙으로 정하지 못해 모델이 함수 전체를 씁니다: {why}",
                            module.file, f.name
                        ));
                    }
                    slots.push(slot);
                }
                Item::Class(_) => {}
            }
        }
        (
            RustModule {
                name: rust_mod,
                ts_file: module.file.clone(),
                header,
                inits: Vec::new(),
            },
            slots,
        )
    }

    /// A constant the rules write: its Rust type and value, for an
    /// unchanged variable whose value literals give.
    fn constant(&self, c: &ir::Const) -> Option<Constant> {
        if c.mutated {
            return None;
        }
        let literal = c.literal.as_ref()?;
        let (ty, value) = match (&c.ty, literal) {
            (Type::CArray { element, .. }, serde_json::Value::Array(entries))
                if is_string_table(&c.ty) && entries.iter().any(serde_json::Value::is_string) =>
            {
                return string_table(element, entries);
            }
            (
                Type::CArray { element, .. }
                | Type::CPointer {
                    target: element, ..
                },
                serde_json::Value::String(s),
            ) if is_byte(element) => ("&[u8]".into(), byte_literal(s.as_bytes())),
            (
                Type::CArray {
                    element,
                    len: Some(len),
                },
                value,
            ) if !is_zero(value) => {
                let ty = self.value_ty(element)?;
                let texts = self.within_limits(|left| self.elements(element, *len, value, left))?;
                // Numbers in rows, a struct or a row of an array on a line.
                let row = if texts.iter().any(|t| t.contains(['{', '['])) {
                    1
                } else {
                    16
                };
                let lines: String = texts
                    .chunks(row)
                    .map(|row| format!("    {},\n", row.join(", ")))
                    .collect();
                (format!("&[{ty}]"), format!("&[\n{lines}]"))
            }
            (ty, value) => (
                self.variable_ty(c)?,
                self.within_limits(|left| self.value_text(ty, value, left))?,
            ),
        };
        Some(Constant {
            about: "",
            ty,
            value,
        })
    }

    fn constant_slot(&self, module: &ir::Module, rust_mod: &str, c: &ir::Const) -> Slot {
        let rust = self.values[&(module.file.clone(), c.name.clone())].clone();
        let (kind, why) = if c.mutated {
            (SlotKind::SharedConstant, "바뀌는 전역 변수")
        } else {
            (SlotKind::Constant, "리터럴이 아닌 초기값")
        };
        // A type the rules can write is written; the model gives the value
        // only when literals do not.
        if let Some(ty) = self.variable_ty(c) {
            let value =
                c.literal.as_ref().filter(|_| c.mutated).and_then(|value| {
                    self.within_limits(|left| self.value_text(&c.ty, value, left))
                });
            return Slot {
                state: None,
                id: format!("{rust_mod}::{rust}"),
                module: rust_mod.to_string(),
                ts_file: module.file.clone(),
                owner: None,
                signature: Some(format!("pub fn {rust}() -> {ty}")),
                name: rust,
                ts_name: c.name.clone(),
                kind,
                unmapped: None,
                ts_source: c.snippet.source.clone(),
                writes_files: false,
                file_modes: Vec::new(),
                rule_body: value.map(|value| format!("{{\n    {value}\n}}")),
                regex_helper: false,
                hints: Vec::new(),
            };
        }
        // What keeps a string table from being a constant: a table of
        // literals is `mutated` for what the code does with it, not for a
        // missing `const`.
        let why = match (c.mutated, &c.literal) {
            (true, Some(_)) if is_string_table(&c.ty) => {
                "코드가 바꾸거나 바꿀 수 있는 포인터로 넘기는 문자열 표"
            }
            (false, _) if is_string_table(&c.ty) => {
                "문자열 리터럴과 NULL로만 된 표가 아니거나, 문자열 안에 NUL이나 UTF-8이 아닌 바이트가 있거나, 너무 큰 표"
            }
            _ if self.value_ty(&c.ty).is_some() => "64KiB가 넘어 모델이 타입을 정하는 전역 변수",
            (false, Some(_)) => "규칙이 정하지 못하는 타입의 초기값",
            _ => why,
        };
        Slot {
            state: None,
            id: format!("{rust_mod}::{rust}"),
            module: rust_mod.to_string(),
            ts_file: module.file.clone(),
            owner: None,
            name: rust,
            ts_name: c.name.clone(),
            kind,
            signature: None,
            unmapped: Some(format!("{why}({})", c_text(&c.ty))),
            ts_source: c.snippet.source.clone(),
            writes_files: false,
            file_modes: Vec::new(),
            rule_body: None,
            regex_helper: false,
            hints: Vec::new(),
        }
    }

    fn function_slot(&self, module: &ir::Module, rust_mod: &str, f: &ir::Function) -> Slot {
        let rust = self.values[&(module.file.clone(), f.name.clone())].clone();
        let entry = f.name == "main" && self.program.entry.as_deref() == Some(module.file.as_str());
        let (signature, unmapped) = if entry {
            (Some(self.main_signature(f)), None)
        } else {
            self.signature(f, &rust)
        };
        Slot {
            state: None,
            id: format!("{rust_mod}::{rust}"),
            module: rust_mod.to_string(),
            ts_file: module.file.clone(),
            owner: None,
            name: rust,
            ts_name: f.name.clone(),
            kind: SlotKind::Function,
            signature,
            unmapped,
            ts_source: f.snippet.source.clone(),
            writes_files: writes_files(&f.snippet.source),
            file_modes: Vec::new(),
            rule_body: None,
            regex_helper: false,
            hints: Vec::new(),
        }
    }

    /// `main(argc, argv)`: the arguments as bytes, the status back.
    fn main_signature(&self, f: &ir::Function) -> String {
        match value_names(f.params.iter().map(|p| p.name.as_str())).as_slice() {
            [] => "pub fn main() -> i32".into(),
            [argc, argv, ..] => {
                format!("pub fn main(mut {argc}: i32, mut {argv}: &[Vec<u8>]) -> i32")
            }
            [argc] => format!("pub fn main(mut {argc}: i32) -> i32"),
        }
    }

    /// The signature the rules write, or why the model writes it.
    fn signature(&self, f: &ir::Function, rust: &str) -> (Option<String>, Option<String>) {
        let params = match self.param_types(f, false) {
            Ok(types) => value_names(f.params.iter().map(|p| p.name.as_str()))
                .into_iter()
                .zip(types)
                .map(|(name, ty)| format!("mut {name}: {ty}"))
                .collect::<Vec<String>>(),
            Err(why) => return (None, Some(why)),
        };
        let returns = match &f.returns {
            Type::Void => String::new(),
            Type::CPointer { .. } => {
                return (
                    None,
                    Some(format!(
                        "포인터({})를 돌려주는 함수: 소유권을 모델이 정합니다",
                        c_text(&f.returns)
                    )),
                );
            }
            ty => match self.value_ty(ty) {
                Some(t) => format!(" -> {t}"),
                None => {
                    return (
                        None,
                        Some(format!("반환 타입 {}: {}", c_text(ty), self.why_not(ty))),
                    );
                }
            },
        };
        // A static function of a header or one that `src/main.rs` calls
        // ([`ir::Function::decorators`]): visible in the crate, not public.
        let vis = if f.exported {
            "pub "
        } else if !f.decorators.is_empty() {
            "pub(crate) "
        } else {
            ""
        };
        (
            Some(format!("{vis}fn {rust}({}){returns}", params.join(", "))),
            None,
        )
    }

    /// The Rust types of a function's parameters, or why the model writes
    /// them. `plain`: with every typedef replaced by what it names.
    fn param_types(&self, f: &ir::Function, plain: bool) -> Result<Vec<String>, String> {
        let mut types = Vec::new();
        for (i, p) in f.params.iter().enumerate() {
            let next_is_len = f.params.get(i + 1).is_some_and(|n: &Param| {
                matches!(n.ty, Type::CInt { .. }) && is_length_name(&n.name)
            });
            // A pointer the body compares with NULL may be absent: a
            // reference or a slice cannot say so (issue #35).
            if p.null_checked {
                return Err(format!(
                    "매개변수 {}({}): 본문이 NULL과 비교하므로 없을 수 있습니다(`Option`). 시그니처를 모델이 정합니다",
                    p.name,
                    c_text(&p.ty)
                ));
            }
            // A pointer used only as `*p` / `p->` is one value, whatever
            // follows it (`int *total, int n`).
            let next_is_len = next_is_len && !p.deref_only;
            let ty = if plain { self.plain(&p.ty) } else { &p.ty };
            let ty = self
                .param_ty(ty, next_is_len, p.indexed)
                .map_err(|why| format!("매개변수 {}({}): {why}", p.name, c_text(&p.ty)))?;
            types.push(ty);
        }
        Ok(types)
    }

    /// A parameter's Rust type. A pointer followed by a length parameter
    /// (`int *a, int n`) is a slice, `&mut [T]` when the function may change
    /// it, unless the body uses it only as `*p` / `p->` (then `&mut T`); a
    /// pointer the body uses as an array (`p[i]`, `p + 1`, `p++`, passed to
    /// `memset` or a slice parameter) without a length is the model's to
    /// type (issue #28).
    fn param_ty(&self, ty: &Type, next_is_len: bool, indexed: bool) -> Result<String, String> {
        if let Type::CPointer { target, .. } = ty
            && let Type::Function {
                params, returns, ..
            } = target.as_ref()
        {
            return self.fn_pointer(params, returns);
        }
        if let Some(t) = self.value_ty(ty) {
            return Ok(t);
        }
        let Type::CPointer {
            target,
            const_target,
        } = ty
        else {
            return Err(self.why_not(ty));
        };
        if is_byte(target) && *const_target {
            return Ok("&[u8]".into());
        }
        if matches!(target.as_ref(), Type::Runtime { name, .. } if name == "FILE") {
            return Ok("&c::File".into());
        }
        match self.value_ty(target) {
            Some(t) if *const_target && next_is_len => Ok(format!("&[{t}]")),
            Some(t) if next_is_len => Ok(format!("&mut [{t}]")),
            Some(_) if indexed => Err(
                "배열처럼 쓰는(첨자, 포인터 연산, ++/--, 배열을 받는 함수에 넘김, 지역 포인터에 담음) 포인터인데 길이 매개변수가 뒤따르지 않습니다: 길이를 모델이 정합니다"
                    .into(),
            ),
            Some(t) if *const_target => Ok(format!("&{t}")),
            Some(_) if is_byte(target) => {
                Err("쓰는 버퍼인지 가진 문자열인지 타입만으로 알 수 없는 char *".into())
            }
            Some(t) => Ok(format!("&mut {t}")),
            None => Err(self.why_not(target)),
        }
    }

    fn why_not(&self, ty: &Type) -> String {
        match ty {
            Type::Named { name, file, .. } => {
                match self.model_types.get(&(file.clone(), name.clone())) {
                    Some((rust, _)) => format!("모델이 정하는 타입 {rust}(C {name})를 가리킵니다"),
                    None => format!("규칙으로 옮기지 못하는 타입 {name}"),
                }
            }
            Type::CPointer { .. } | Type::Void => {
                "포인터의 포인터나 void 포인터: 소유권을 모델이 정합니다".into()
            }
            Type::CArray { len: None, .. } => "크기 없는 배열".into(),
            Type::Function { .. } => "함수 포인터".into(),
            other => format!("규칙으로 옮기지 못하는 타입 {}", c_text(other)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writing_is_an_fopen_with_w_or_a() {
        assert!(writes_files("FILE *fp = fopen(path, \"w\");"));
        assert!(writes_files("f = fopen(p, \"ab\")"));
        assert!(!writes_files("fp = fopen(name, \"rb\");"));
        assert!(!writes_files("fprintf(stderr, \"w\");"));
    }

    #[test]
    fn length_names_and_byte_literals() {
        for name in ["n", "len", "count", "nfiles", "size", "nbytes"] {
            assert!(is_length_name(name), "{name}");
        }
        for name in ["top", "fp", "nested_value", "i"] {
            assert!(!is_length_name(name), "{name}");
        }
        assert_eq!(byte_literal(b"a\"b\\\n\x80"), "b\"a\\\"b\\\\\\n\\x80\"");
        assert_eq!(int_name(64, false, "size_t"), "usize");
        assert_eq!(int_name(64, true, "long"), "i64");
        assert_eq!(int_name(8, false, "char"), "u8");
    }

    #[test]
    fn array_lengths_are_shown_outer_first() {
        let array = |element: Type, len| Type::CArray {
            element: Box::new(element),
            len,
        };
        let char = Type::CInt {
            bits: 8,
            signed: false,
            name: "char".into(),
        };
        let pointer = Type::CPointer {
            target: Box::new(char.clone()),
            const_target: true,
        };
        assert_eq!(c_text(&array(array(char, Some(6)), Some(3))), "char[3][6]");
        assert_eq!(c_text(&array(pointer, None)), "const char *[]");
    }
}
