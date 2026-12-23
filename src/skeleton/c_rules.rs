//! The skeleton rules for C (stage 3 decision 3, `docs/convert-c.md`).
//!
//! - Integers keep their x86_64 Linux width (`int` is `i32`, `long` is
//!   `i64`, `size_t` is `usize`, `char` is `u8`), `double` is `f64`.
//! - A struct whose fields are all values (numbers, `bool`, fixed arrays,
//!   other such structs, enums) is declared by the rules; a struct with a
//!   pointer or flexible array field is the model's to write (who owns
//!   what is not in the types). An enum gets its C values.
//! - A table of string literals the program only reads is a constant:
//!   `&[&[u8]]` for `char *T[]` (`&[Option<&[u8]>]` when an entry is
//!   `NULL`), `&[[u8; m]]` for `char T[n][m]` (issue #160).
//! - Parameters: values as values, `const char *` as `&[u8]` (no NUL),
//!   `FILE *` as `&c::File`, `const T *` as `&T` (or `&[T]` when a length
//!   follows), `T *` as `&mut T` for a rules type `T`. Any other pointer,
//!   and a pointer return, leaves the signature to the model, with the
//!   reason in the report. Parameters are `mut`: C parameters are local
//!   variables the body may change.
//! - `main(argc, argv)` is `pub fn main(argc: i32, argv: &[Vec<u8>]) ->
//!   i32`; `src/main.rs` calls it with the arguments from [`c::args`] and
//!   exits with what it returns.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use super::types::RESERVED_TYPE_NAMES;
use super::{CEntry, RESERVED_MODULES, RustModule, Skeleton, Slot, SlotKind, module_order, names};
use crate::ir::{self, Item, Param, Program, Type, is_length_name};
use crate::text::escape_controls;

/// A type the rules declare: its Rust name, and whether it has a
/// `Default` (zero) value.
#[derive(Debug, Clone)]
struct Declared {
    rust: String,
    default: bool,
}

struct Gen<'p> {
    program: &'p Program,
    /// Module file to Rust module name.
    modules: BTreeMap<String, String>,
    /// (module file, item name) of every type the rules declare.
    declared: BTreeMap<(String, String), Declared>,
    /// (module file, item name) of structs the model writes, with why.
    model_types: BTreeMap<(String, String), (String, String)>,
    /// (module file, C name) to the Rust name of functions and constants.
    values: BTreeMap<(String, String), String>,
    notes: Vec<String>,
}

pub(super) fn generate(program: &Program, package: &str) -> Skeleton {
    let mut modules = BTreeMap::new();
    let mut used = BTreeSet::new();
    for module in &program.modules {
        let stem = module
            .file
            .strip_suffix(".c")
            .or_else(|| module.file.strip_suffix(".h"))
            .unwrap_or(&module.file)
            .replace('/', "_");
        let mut name = names::snake_plain(&stem);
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
    let mut g = Gen {
        program,
        modules,
        declared: BTreeMap::new(),
        model_types: BTreeMap::new(),
        values: BTreeMap::new(),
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
    if entry.is_none() {
        g.notes
            .push("main 함수가 없습니다: src/main.rs는 아무것도 하지 않고 끝납니다".into());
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
        go: None,
        c: Some(CEntry {
            module: entry.as_ref().map(|(m, _)| m.clone()),
            argv: entry.is_some_and(|(_, argv)| argv),
        }),
        references,
        includes,
        // C's file functions take no permission records: no caps.
        mode_caps: super::ModeCaps::default(),
        mode_caps_widened: Vec::new(),
        classes: Default::default(),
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

/// The types a module's declarations name, by module file and item name.
fn used_types(module: &ir::Module) -> BTreeSet<(&str, &str)> {
    fn add<'t>(ty: &'t Type, out: &mut BTreeSet<(&'t str, &'t str)>) {
        match ty {
            Type::Named { name, file, .. } => {
                out.insert((file, name));
            }
            Type::CPointer { target, .. } => add(target, out),
            Type::CArray { element, .. } => add(element, out),
            Type::Function { params, returns } => {
                params.iter().for_each(|p| add(&p.ty, out));
                add(returns, out);
            }
            _ => {}
        }
    }
    let mut out = BTreeSet::new();
    for item in &module.items {
        match item {
            Item::Interface(s) => s.fields.iter().for_each(|f| add(&f.ty, &mut out)),
            Item::TypeAlias(t) => add(&t.ty, &mut out),
            Item::Const(c) => add(&c.ty, &mut out),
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

impl Gen<'_> {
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
            _ => None,
        }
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
        let mut taken: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        let mut rust_name = |file: &str, name: &str| {
            // Every module imports `crate::c::Arg`: a C type `arg` must not
            // take that name (issue #28). Nor may `option`, `vec` or
            // `string` hide Rust's: a table with `NULL` is of `Option`,
            // `main` takes a `Vec`, and bodies use the rest of the prelude
            // (PR #174 review).
            let used = taken
                .entry(file.to_string())
                .or_insert_with(|| BTreeSet::from(["Arg".to_string()]));
            let n = names::unique(names::pascal(name), |n| {
                RESERVED_TYPE_NAMES.contains(&n) || used.contains(n)
            });
            used.insert(n.clone());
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
        loop {
            let mut added = false;
            for module in &program.modules {
                for item in &module.items {
                    let key = (module.file.clone(), item.name().to_string());
                    if self.declared.contains_key(&key) {
                        continue;
                    }
                    let (ok, default) = match item {
                        Item::Interface(s) => (
                            !s.fields.is_empty()
                                && s.fields.iter().all(|f| self.value_ty(&f.ty).is_some()),
                            s.fields.iter().all(|f| self.has_default(&f.ty)),
                        ),
                        Item::TypeAlias(t) => {
                            (self.value_ty(&t.ty).is_some(), self.has_default(&t.ty))
                        }
                        _ => continue,
                    };
                    if ok {
                        self.declared.insert(
                            key.clone(),
                            Declared {
                                rust: names_of[&key].clone(),
                                default,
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

    /// Rust names of functions and constants.
    fn name_values(&mut self) {
        for module in &self.program.modules {
            // Functions and constants live in the value namespace, the
            // declared types in the type namespace: only values can clash.
            let mut used: BTreeSet<String> = BTreeSet::new();
            for item in &module.items {
                let rust = match item {
                    Item::Function(f) => names::value(names::snake(&f.name)),
                    Item::Const(c) => names::screaming(&c.name),
                    _ => continue,
                };
                let rust = names::unique(rust, |n| used.contains(n));
                used.insert(rust.clone());
                self.values
                    .insert((module.file.clone(), item.name().to_string()), rust);
            }
        }
    }
}

impl Gen<'_> {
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
                    self.declared
                        .get(&key)
                        .map(|d| d.rust.clone())
                        .or_else(|| self.values.get(&key).cloned())
                })
                .filter(|n| !own.contains(n))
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
        for (file, name) in used_types(module) {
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
                    for f in &s.fields {
                        let ty = self
                            .value_ty(&f.ty)
                            .expect("declared structs have value fields");
                        let _ = writeln!(
                            header,
                            "    pub {}: {ty},",
                            names::value(names::snake(&f.name))
                        );
                    }
                    header.push_str("}\n");
                }
                Item::Enum(e) => {
                    let d = &self.declared[&key];
                    let values: Vec<i64> = e
                        .members
                        .iter()
                        .filter_map(|m| m.value.as_ref().and_then(serde_json::Value::as_i64))
                        .collect();
                    let repr = if values.iter().all(|v| i32::try_from(*v).is_ok()) {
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
                    let mut used = BTreeSet::new();
                    for (m, v) in e.members.iter().zip(&values) {
                        let variant = names::unique(names::pascal(&m.name), |n| used.contains(n));
                        used.insert(variant.clone());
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
                    let (what, about) = if t.snippet.source.starts_with("enum") {
                        (
                            "enum",
                            ", an integer as in C: a Rust enum cannot hold combined or equal values",
                        )
                    } else {
                        ("typedef", "")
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
                has_init: false,
            },
            slots,
        )
    }

    /// A constant the rules write: its Rust type and value, for an
    /// unchanged string, integer or floating literal, or an unchanged
    /// table of string literals.
    fn constant(&self, c: &ir::Const) -> Option<Constant> {
        if c.mutated {
            return None;
        }
        let literal = c.literal.as_ref()?;
        if let (Type::CArray { element, .. }, serde_json::Value::Array(entries)) = (&c.ty, literal)
        {
            return string_table(element, entries);
        }
        let (ty, value) = match (&c.ty, literal) {
            (
                Type::CArray { element, .. }
                | Type::CPointer {
                    target: element, ..
                },
                serde_json::Value::String(s),
            ) if is_byte(element) => ("&[u8]".into(), byte_literal(s.as_bytes())),
            (ty, serde_json::Value::Number(n)) => {
                let rust = self.value_ty(ty)?;
                if rust.starts_with('f') {
                    let v = n.as_f64()?;
                    (rust, format!("{v:?}"))
                } else {
                    let value = integer(&rust, literal, is_byte(ty))?;
                    (rust, value)
                }
            }
            _ => return None,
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
            _ => why,
        };
        Slot {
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
        }
    }

    /// `main(argc, argv)`: the arguments as bytes, the status back.
    fn main_signature(&self, f: &ir::Function) -> String {
        match f.params.as_slice() {
            [] => "pub fn main() -> i32".into(),
            [argc, argv, ..] => format!(
                "pub fn main(mut {}: i32, mut {}: &[Vec<u8>]) -> i32",
                names::value(names::snake(&argc.name)),
                names::value(names::snake(&argv.name))
            ),
            [argc] => format!(
                "pub fn main(mut {}: i32) -> i32",
                names::value(names::snake(&argc.name))
            ),
        }
    }

    /// The signature the rules write, or why the model writes it.
    fn signature(&self, f: &ir::Function, rust: &str) -> (Option<String>, Option<String>) {
        let mut params = Vec::new();
        for (i, p) in f.params.iter().enumerate() {
            let next_is_len = f.params.get(i + 1).is_some_and(|n: &Param| {
                matches!(n.ty, Type::CInt { .. }) && is_length_name(&n.name)
            });
            // A pointer the body compares with NULL may be absent: a
            // reference or a slice cannot say so (issue #35).
            if p.null_checked {
                return (
                    None,
                    Some(format!(
                        "매개변수 {}({}): 본문이 NULL과 비교하므로 없을 수 있습니다(`Option`). 시그니처를 모델이 정합니다",
                        p.name,
                        c_text(&p.ty)
                    )),
                );
            }
            // A pointer used only as `*p` / `p->` is one value, whatever
            // follows it (`int *total, int n`).
            let next_is_len = next_is_len && !p.deref_only;
            match self.param_ty(&p.ty, next_is_len, p.indexed) {
                Ok(ty) => params.push(format!("mut {}: {ty}", names::value(names::snake(&p.name)))),
                Err(why) => {
                    return (
                        None,
                        Some(format!("매개변수 {}({}): {why}", p.name, c_text(&p.ty))),
                    );
                }
            }
        }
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
        // A header's static function is called by every module that
        // includes the header: visible in the crate, not public.
        let vis = if f.exported {
            "pub "
        } else if f.decorators.iter().any(|d| d == "static") {
            "pub(crate) "
        } else {
            ""
        };
        (
            Some(format!("{vis}fn {rust}({}){returns}", params.join(", "))),
            None,
        )
    }

    /// A parameter's Rust type. A pointer followed by a length parameter
    /// (`int *a, int n`) is a slice, `&mut [T]` when the function may change
    /// it, unless the body uses it only as `*p` / `p->` (then `&mut T`); a
    /// pointer the body uses as an array (`p[i]`, `p + 1`, `p++`, passed to
    /// `memset` or a slice parameter) without a length is the model's to
    /// type (issue #28).
    fn param_ty(&self, ty: &Type, next_is_len: bool, indexed: bool) -> Result<String, String> {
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
