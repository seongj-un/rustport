//! The `bind` crate of a Python partial conversion (`docs/partial.md`): a
//! PyO3 (abi3, Python 3.12 and newer) extension module the rules write
//! from the selection, never the model. `src/conv.rs` is the same fixed
//! file for every conversion; `src/lib.rs` has one wrapper per selected
//! function, made from the core function's signature. `unsafe` code lives
//! only here (inside PyO3's macros); the core crate forbids it.
//!
//! A wrapper takes every argument as a Python object, turns each into the
//! Rust type of the core parameter only when its Python type is exactly
//! the one expected ([`conv`'s `FromPy`]), calls the core function with
//! panics caught, and answers a status tuple the linking code reads:
//! `(0, value)`, `(1, (class, message))` for an exception, `(2, why)` to
//! go back to the original Python function (an `int` beyond i64 on the
//! way in or during the call, another type), `(3, message)` for another
//! panic.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use serde::{Deserialize, Serialize};
use syn::{FnArg, GenericArgument, PathArguments, ReturnType, Type};

use crate::skeleton::names;

/// The fixed conversion file, `bind/src/conv.rs`.
pub const CONV_RS: &str = include_str!("bind_py/conv.rs");

/// `bind/Cargo.lock`: the bind crate with the core's rule dependencies,
/// every registry package pinned with its checksum (issue #86). Made once
/// with `cargo generate-lockfile` on the bind and core crates `convert
/// --partial` writes; `compare --partial` fetches and builds with it
/// unchanged (`--locked`, `--frozen`), so pyo3's dependencies (build
/// scripts and proc-macros among them) are the same on every run.
/// Changing `cargo_toml` or the core's dependencies means making it again.
pub const CARGO_LOCK: &str = include_str!("bind_py/Cargo.lock");

/// The PyO3 version every bind crate pins (the allowlist's only version).
pub const PYO3_VERSION: &str = "0.30.1";

/// The core crate's library name, as the bind crate names it.
pub const CORE_LIB: &str = "partial_core";

/// The runtime's message for an `int` operation that leaves i64; the bind
/// crate goes back to the original function on it (`conv.rs`
/// `INT_OVERFLOW`, pinned to `src/py.rs` by a test).
pub const INT_OVERFLOW: &str =
    "integer overflow (Python int beyond 64 bits is outside rustport v1)";

/// How a converted argument is handed to the core function.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Pass {
    /// By value (`a0`).
    Value,
    /// Borrowed (`&a0`): `&str`, `&[T]`, `&T`.
    Ref,
    /// `a0.as_deref()`: `Option<&str>`, `Option<&[T]>`.
    AsDeref,
    /// `a0.as_ref()`: `Option<&T>`.
    AsRef,
}

/// How the Python function takes a parameter. The extension module takes
/// every one by position (in the function's order: positional, then
/// keyword-only); the linking code calls the original Python function
/// with the keyword-only ones by name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ParamKind {
    /// Positional or keyword (positional-only too).
    Positional,
    /// After `*`: only by name.
    KeywordOnly,
    /// A method's or property's own object (`self`): the record, handed
    /// to the core as its receiver.
    Receiver,
    /// A class method's class (`cls`): checked to be the record's class
    /// itself (a subclass goes back to the original), not handed to the
    /// core.
    Cls,
}

/// How Python reaches a selected function.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FnKind {
    /// A module-level function.
    #[default]
    Function,
    /// A method of a record (`self` first).
    Method,
    /// A `@staticmethod`.
    Static,
    /// A `@classmethod` (`cls` first).
    Class,
    /// A `@property` getter (`self` only).
    Property,
}

impl FnKind {
    /// The kind `partial_facts.py` writes (`method_kind`), or None for one
    /// that does not cross (a setter).
    pub fn of_method(kind: Option<&str>) -> Option<FnKind> {
        match kind {
            None => Some(FnKind::Function),
            Some("method") => Some(FnKind::Method),
            Some("static") => Some(FnKind::Static),
            Some("class") => Some(FnKind::Class),
            Some("property") => Some(FnKind::Property),
            Some(_) => None,
        }
    }
}

/// How a record's class makes an instance from its fields.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RecordKind {
    /// `object.__new__`, then `object.__setattr__` per field (frozen and
    /// slots dataclasses too; `__init__` does not run).
    Dataclass,
    /// The class called with the fields in order.
    NamedTuple,
}

/// One field of a record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BoundField {
    /// The Python field name.
    pub name: String,
    /// The core struct's field name.
    pub rust_name: String,
    /// Its owned type, with the bind crate's paths.
    pub owned: String,
}

/// A record: a dataclass or NamedTuple of the program whose instances are
/// their fields alone (`partial_facts.py` and [`crate::partial::records`]
/// decide), which crosses the boundary as the core struct of its fields.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BoundRecord {
    /// `geom.py:Point`: the key the linking code registers the class under
    /// (`sys._rustport_classes`).
    pub id: String,
    pub file: String,
    /// The Python class name.
    pub name: String,
    /// `geom.Point`: the module and name of the type as the hooks write it.
    pub python_type: String,
    /// `partial_core::geom::Point`.
    pub rust_path: String,
    pub kind: RecordKind,
    pub fields: Vec<BoundField>,
}

/// What the project types of a core signature name: the records.
#[derive(Debug, Clone, Copy)]
pub struct Resolver<'a> {
    /// The Rust module of the signature (`geom`).
    pub module: &'a str,
    /// A method's struct, which `Self` names.
    pub owner: Option<&'a str>,
    /// Record structs, `module::Name` to the bind crate's path
    /// (`partial_core::geom::Point`).
    pub records: &'a BTreeMap<String, String>,
}

static NO_RECORDS: BTreeMap<String, String> = BTreeMap::new();

impl<'a> Resolver<'a> {
    /// A module-level function of a program without records.
    pub fn plain(module: &'a str) -> Resolver<'a> {
        Resolver {
            module,
            owner: None,
            records: &NO_RECORDS,
        }
    }

    /// The `module::Name` key of a type path the core writes (`Point`,
    /// `crate::geom::Point`, `Self`), or None for another path.
    pub fn key(&self, path: &str) -> Option<String> {
        if path == "Self" {
            return Some(format!("{}::{}", self.module, self.owner?));
        }
        if let Some(rest) = path.strip_prefix("crate::") {
            return (rest.matches("::").count() == 1).then(|| rest.to_string());
        }
        (!path.contains("::")).then(|| format!("{}::{path}", self.module))
    }

    fn record(&self, path: &str) -> Option<&'a String> {
        self.records.get(&self.key(path)?)
    }
}

/// One parameter across the boundary.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BoundParam {
    /// The Python parameter name.
    pub name: String,
    pub kind: ParamKind,
    /// The owned Rust type the Python value becomes (`Vec<String>`).
    pub owned: String,
    pub pass: Pass,
}

/// One selected function, as the bind crate wraps it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BoundFn {
    /// `textcore.py:near_pairs`.
    pub id: String,
    /// The Python file and function name.
    pub file: String,
    pub name: String,
    /// The extension module beside the file (`_rustport_textcore`), one
    /// of [`extensions`].
    pub extension: String,
    /// The core function's path (`partial_core::textcore::near_pairs`).
    pub rust_path: String,
    /// Every parameter Python passes, in order: a method's `self` (or a
    /// class method's `cls`) first.
    pub params: Vec<BoundParam>,
    /// The owned return type (`()` for none).
    pub returns: String,
    /// The core function returns `Result<_, Exception>`.
    pub throws: bool,
    /// A method's class: a record's id (`geom.py:Point`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner: Option<String>,
    #[serde(default)]
    pub kind: FnKind,
}

impl BoundFn {
    /// The keyword-only parameters' names, in order.
    pub fn keyword_only(&self) -> Vec<String> {
        self.params
            .iter()
            .filter(|p| p.kind == ParamKind::KeywordOnly)
            .map(|p| p.name.clone())
            .collect()
    }

    /// Its name in the extension module: the function's own name, or
    /// `_rustport_m<n>_<Class>_<method>` for a method, `n` the class
    /// name's length in characters (so `A__b.c` and `A.b__c` differ; no
    /// project name starts with `_rustport_`, and a class body does not
    /// mangle a name that starts with one underscore).
    pub fn ext_name(&self) -> String {
        match self.class_name() {
            Some(class) => format!("_rustport_m{}_{class}_{}", class.chars().count(), self.name),
            None => self.name.clone(),
        }
    }

    /// The module global the linking code keeps the original Python
    /// function under: `_rustport_orig_<name>`, or
    /// `_rustport_morig_<n>_<Class>_<method>` for a method (taken out of
    /// its class again after the class statement).
    pub fn original_name(&self) -> String {
        match self.class_name() {
            Some(class) => format!(
                "_rustport_morig_{}_{class}_{}",
                class.chars().count(),
                self.name
            ),
            None => format!("_rustport_orig_{}", self.name),
        }
    }

    /// The Python class of a method (`Point`).
    pub fn class_name(&self) -> Option<&str> {
        self.owner.as_deref().and_then(|o| o.rsplit(':').next())
    }
}

/// A core function's types as they cross the boundary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Boundary {
    /// A method's receiver (`&self`): the record's owned type and how it
    /// is handed over.
    pub receiver: Option<(String, Pass)>,
    /// Per parameter, the owned type and how it is handed over.
    pub params: Vec<(String, Pass)>,
    pub returns: String,
    pub throws: bool,
}

/// The parameter and return types of a core function's signature
/// (`pub fn near_pairs(names: &[String], max_distance: i64) -> ...`) as
/// they cross the boundary, or why one cannot: a type outside
/// `docs/partial.md`'s list (a class that is not a record, `&mut`, a
/// callable, a runtime type). `types` says which project types are
/// records and what `Self` is.
pub fn boundary_of(signature: &str, types: &Resolver) -> Result<Boundary, String> {
    let text = signature.trim();
    let text = text
        .strip_prefix("pub(crate) ")
        .or_else(|| text.strip_prefix("pub "))
        .unwrap_or(text);
    let sig: syn::Signature =
        syn::parse_str(text).map_err(|e| format!("시그니처를 읽지 못했습니다: {e}"))?;
    if !sig.generics.params.is_empty() {
        return Err("제네릭 함수입니다".to_string());
    }
    let mut receiver = None;
    let mut params = Vec::new();
    for input in &sig.inputs {
        let typed = match input {
            FnArg::Receiver(r) => {
                let Some(owner) = types.record("Self") else {
                    return Err("self를 받는 함수입니다".to_string());
                };
                if r.reference.is_some() && r.mutability.is_some() {
                    return Err("&mut self (자기 객체를 바꾸는 메서드)".to_string());
                }
                let pass = if r.reference.is_some() {
                    Pass::Ref
                } else {
                    Pass::Value
                };
                receiver = Some((owner.clone(), pass));
                continue;
            }
            FnArg::Typed(typed) => typed,
        };
        let name = quote::ToTokens::to_token_stream(&typed.pat).to_string();
        let (owned, pass) = param_type(&typed.ty, types).map_err(|ty| format!("{name}: {ty}"))?;
        params.push((owned, pass));
    }
    let (returns, throws) = match &sig.output {
        ReturnType::Default => ("()".to_string(), false),
        ReturnType::Type(_, ty) => match result_ok(ty) {
            Some(ok) => (leaf(ok, types).map_err(|ty| format!("반환값: {ty}"))?, true),
            None => (
                leaf(ty, types).map_err(|ty| format!("반환값: {ty}"))?,
                false,
            ),
        },
    };
    Ok(Boundary {
        receiver,
        params,
        returns,
        throws,
    })
}

fn shown(ty: &Type) -> String {
    tidy(&quote::ToTokens::to_token_stream(ty).to_string())
}

/// Token text as Rust is written: `&mut Vec<String>`, not
/// `& mut Vec < String >`.
fn tidy(text: &str) -> String {
    let mut out = text.to_string();
    for (from, to) in [
        (" :: ", "::"),
        (":: ", "::"),
        (" ::", "::"),
        ("& ", "&"),
        (" <", "<"),
        ("< ", "<"),
        (" >", ">"),
        (" ,", ","),
        ("( ", "("),
        (" )", ")"),
    ] {
        out = out.replace(from, to);
    }
    out
}

/// `T` of `Result<T, Exception>`.
fn result_ok(ty: &Type) -> Option<&Type> {
    let (name, args) = path_parts(ty)?;
    if name != "Result" || args.len() != 2 || shown(args[1]).replace(' ', "") != "Exception" {
        return None;
    }
    Some(args[0])
}

/// The last segment's name and its type arguments.
fn path_parts(ty: &Type) -> Option<(String, Vec<&Type>)> {
    let Type::Path(path) = ty else {
        return None;
    };
    if path.qself.is_some() {
        return None;
    }
    let segments: Vec<String> = path
        .path
        .segments
        .iter()
        .map(|s| s.ident.to_string())
        .collect();
    let last = path.path.segments.last()?;
    let args = match &last.arguments {
        PathArguments::None => Vec::new(),
        PathArguments::AngleBracketed(a) => a
            .args
            .iter()
            .map(|arg| match arg {
                GenericArgument::Type(t) => Some(t),
                _ => None,
            })
            .collect::<Option<Vec<_>>>()?,
        PathArguments::Parenthesized(_) => return None,
    };
    Some((segments.join("::"), args))
}

fn param_type(ty: &Type, types: &Resolver) -> Result<(String, Pass), String> {
    if let Type::Reference(r) = ty {
        if r.mutability.is_some() {
            return Err(format!("{} (함수가 바꾸는 인자)", shown(ty)));
        }
        return Ok((
            borrowed(&r.elem, types).ok_or_else(|| shown(ty))?,
            Pass::Ref,
        ));
    }
    if let Some((name, args)) = path_parts(ty)
        && name == "Option"
        && args.len() == 1
        && let Type::Reference(r) = args[0]
    {
        if r.mutability.is_some() {
            return Err(shown(ty));
        }
        let inner = borrowed(&r.elem, types).ok_or_else(|| shown(ty))?;
        let pass = match &*r.elem {
            Type::Slice(_) => Pass::AsDeref,
            Type::Path(p) if p.path.is_ident("str") => Pass::AsDeref,
            _ => Pass::AsRef,
        };
        return Ok((format!("Option<{inner}>"), pass));
    }
    Ok((leaf(ty, types)?, Pass::Value))
}

/// The owned form of what a `&` borrows: `str` is `String`, `[T]` is
/// `Vec<T>`.
fn borrowed(ty: &Type, types: &Resolver) -> Option<String> {
    match ty {
        Type::Slice(s) => leaf(&s.elem, types).ok().map(|t| format!("Vec<{t}>")),
        Type::Path(p) if p.path.is_ident("str") => Some("String".to_string()),
        other => leaf(other, types).ok(),
    }
}

/// A boundary type in its owned form, with the bind crate's paths, or the
/// type as written when it is none. A record (`Point`, `Self`) is its
/// core struct; it is no key of a dict or set (the struct has no `Hash`).
pub fn leaf(ty: &Type, types: &Resolver) -> Result<String, String> {
    if let Type::Tuple(t) = ty {
        if t.elems.is_empty() {
            return Ok("()".to_string());
        }
        if t.elems.len() > 6 {
            return Err(shown(ty));
        }
        let parts = t
            .elems
            .iter()
            .map(|t| leaf(t, types))
            .collect::<Result<Vec<_>, _>>()?;
        return Ok(if parts.len() == 1 {
            format!("({},)", parts[0])
        } else {
            format!("({})", parts.join(", "))
        });
    }
    let Some((name, args)) = path_parts(ty) else {
        return Err(shown(ty));
    };
    let hashable = |t: &Type| -> Result<String, String> {
        let text = leaf(t, types)?;
        if text.contains("f64")
            || text.contains(CORE_LIB)
            || text.contains("Vec<")
            || text.contains("Index")
        {
            Err(shown(ty))
        } else {
            Ok(text)
        }
    };
    match (name.as_str(), args.as_slice()) {
        ("i64", []) | ("f64", []) | ("bool", []) | ("String", []) => Ok(name),
        ("py::Num", []) => Ok(format!("{CORE_LIB}::py::Num")),
        ("Vec", [t]) => Ok(format!("Vec<{}>", leaf(t, types)?)),
        ("Option", [t]) => Ok(format!("Option<{}>", leaf(t, types)?)),
        ("IndexMap", [k, v]) | ("indexmap::IndexMap", [k, v]) => Ok(format!(
            "indexmap::IndexMap<{}, {}>",
            hashable(k)?,
            leaf(v, types)?
        )),
        ("IndexSet", [t]) | ("indexmap::IndexSet", [t]) => {
            Ok(format!("indexmap::IndexSet<{}>", hashable(t)?))
        }
        (path, []) => types.record(path).cloned().ok_or_else(|| shown(ty)),
        _ => Err(shown(ty)),
    }
}

/// Whether a Python value of `shape` becomes the owned boundary type
/// `owned` (`Vec<f64>`) in the bind crate, by the rules of `conv.rs`'s
/// `FromPy`: exact types only, so an `int` is no `f64` and a `bool` no
/// `i64`. `shape` is what `partial_hooks.py ints` wrote for an argument:
/// `"int"`, `"float"`, `"str"`, `"bool"`, `"none"`, `"bytes"`, `["list",
/// [distinct item shapes]]`, `["tuple", [shape per item]]` (six items at
/// most), `["tuple*", [..]]`, `["set" | "frozenset", [..]]`, `["dict",
/// [key shapes], [value shapes]]`, `["object", "module.Class", [[field,
/// shape], ...]]` for an instance of a dataclass or NamedTuple,
/// `["class", "module.Class"]` for a class, `["other", "module.Class"]`.
/// A record (`records`, by its bind path) takes an instance of exactly its
/// class whose fields' shapes its fields take. An `"unknown"` shape (too
/// large to write) and a type this does not know are taken as crossing:
/// suggest leaves a function out only on what it saw.
pub fn accepts(
    owned: &str,
    shape: &serde_json::Value,
    records: &BTreeMap<String, BoundRecord>,
) -> bool {
    match syn::parse_str::<Type>(owned) {
        Ok(ty) => accepts_type(&ty, shape, records),
        Err(_) => true,
    }
}

fn accepts_type(
    ty: &Type,
    shape: &serde_json::Value,
    records: &BTreeMap<String, BoundRecord>,
) -> bool {
    use serde_json::Value;
    if shape == "unknown" {
        return true;
    }
    let parts = shape.as_array().map(Vec::as_slice).unwrap_or_default();
    let kind = parts.first().and_then(Value::as_str).unwrap_or_default();
    let items = |i: usize| -> &[Value] {
        parts
            .get(i)
            .and_then(Value::as_array)
            .map_or(&[], Vec::as_slice)
    };
    let all = |t: &Type, i: usize| items(i).iter().all(|s| accepts_type(t, s, records));
    if let Type::Tuple(t) = ty {
        return kind == "tuple"
            && items(1).len() == t.elems.len()
            && t.elems
                .iter()
                .zip(items(1))
                .all(|(t, s)| accepts_type(t, s, records));
    }
    let Some((name, args)) = path_parts(ty) else {
        return true;
    };
    if let Some(record) = records.get(&name) {
        let fields = items(2);
        return kind == "object"
            && parts.get(1).and_then(Value::as_str) == Some(record.python_type.as_str())
            && fields.len() == record.fields.len()
            && record.fields.iter().zip(fields).all(|(field, given)| {
                let pair = given.as_array().map(Vec::as_slice).unwrap_or_default();
                pair.first().and_then(Value::as_str) == Some(field.name.as_str())
                    && pair.get(1).is_some_and(|s| {
                        syn::parse_str::<Type>(&field.owned)
                            .map_or(true, |t| accepts_type(&t, s, records))
                    })
            });
    }
    match (
        name.rsplit("::").next().unwrap_or_default(),
        args.as_slice(),
    ) {
        ("i64", []) => shape == "int",
        ("f64", []) => shape == "float",
        ("bool", []) => shape == "bool",
        ("String", []) => shape == "str",
        ("Num", []) => shape == "int" || shape == "float",
        ("Option", [t]) => shape == "none" || accepts_type(t, shape, records),
        ("Vec", [t]) => matches!(kind, "list" | "tuple" | "tuple*") && all(t, 1),
        ("IndexMap", [k, v]) => kind == "dict" && all(k, 1) && all(v, 2),
        ("IndexSet", [t]) => matches!(kind, "set" | "frozenset") && all(t, 1),
        _ => true,
    }
}

/// A shape as Python writes the type: `list[int | float]`, `tuple[int,
/// str]`, `dict[str, int]`, a class by its module and name.
pub fn shape_text(shape: &serde_json::Value) -> String {
    use serde_json::Value;
    if let Some(text) = shape.as_str() {
        return if text == "none" {
            "None".to_string()
        } else {
            text.to_string()
        };
    }
    let parts = shape.as_array().map(Vec::as_slice).unwrap_or_default();
    let kind = parts.first().and_then(Value::as_str).unwrap_or_default();
    let texts = |i: usize| -> Vec<String> {
        parts
            .get(i)
            .and_then(Value::as_array)
            .map(|items| items.iter().map(shape_text).collect())
            .unwrap_or_default()
    };
    match kind {
        "tuple" => format!("tuple[{}]", texts(1).join(", ")),
        "tuple*" => format!("tuple[{}, ...]", texts(1).join(" | ")),
        "list" | "set" | "frozenset" => format!("{kind}[{}]", texts(1).join(" | ")),
        "dict" => format!("dict[{}, {}]", texts(1).join(" | "), texts(2).join(" | ")),
        "other" | "class" => parts
            .get(1)
            .and_then(Value::as_str)
            .unwrap_or("?")
            .to_string(),
        "object" => {
            let fields: Vec<String> = parts
                .get(2)
                .and_then(Value::as_array)
                .map(|fields| {
                    fields
                        .iter()
                        .map(|pair| {
                            let pair = pair.as_array().map(Vec::as_slice).unwrap_or_default();
                            format!(
                                "{}={}",
                                pair.first().and_then(Value::as_str).unwrap_or("?"),
                                pair.get(1).map_or("?".to_string(), shape_text)
                            )
                        })
                        .collect()
                })
                .unwrap_or_default();
            format!(
                "{}({})",
                parts.get(1).and_then(Value::as_str).unwrap_or("?"),
                fields.join(", ")
            )
        }
        _ => "?".to_string(),
    }
}

/// `bind/Cargo.toml`.
pub fn cargo_toml() -> String {
    format!(
        "# Written by rustport (docs/partial.md); do not edit.\n[package]\nname = \"rustport_bind\"\nversion = \"0.1.0\"\nedition = \"2021\"\npublish = false\n\n[lib]\nname = \"rustport_bind\"\ncrate-type = [\"cdylib\"]\npath = \"src/lib.rs\"\n\n[dependencies]\nindexmap = \"2\"\n{CORE_LIB} = {{ path = \"../core\" }}\npyo3 = {{ version = \"={PYO3_VERSION}\", default-features = false, features = [\"macros\", \"abi3-py312\", \"extension-module\"] }}\n\n# i64 arithmetic of the core that leaves i64 panics, and the call goes\n# back to the original Python function (Python ints have no limit).\n[profile.release]\noverflow-checks = true\n\n[workspace]\n"
    )
}

/// `bind/src/lib.rs`: a wrapper per function, the conversions of each
/// record, and a module per extension.
pub fn lib_rs(functions: &[BoundFn], records: &[BoundRecord]) -> String {
    let mut code = String::from(
        "//! Written by rustport from the selection (docs/partial.md); do not edit.\n\nmod conv;\n\nuse conv::FromPy;\nuse pyo3::prelude::*;\n",
    );
    let mut modules: BTreeMap<&str, Vec<(usize, &BoundFn)>> = BTreeMap::new();
    for (i, f) in functions.iter().enumerate() {
        modules.entry(&f.extension).or_default().push((i, f));
        let _ = write!(
            code,
            "\n/// `{}`\n#[pyfunction]\n#[pyo3(name = {:?})]\nfn f{i}<'py>(\n    py: Python<'py>,\n",
            f.id.escape_debug(),
            f.ext_name()
        );
        for (n, _) in f.params.iter().enumerate() {
            let _ = writeln!(code, "    a{n}: &Bound<'py, PyAny>,");
        }
        code.push_str(") -> PyResult<Bound<'py, PyAny>> {\n");
        // A call handing over or getting back a record looks the registry
        // up once (issue #92); others never need it.
        let names_record = |ty: &str| records.iter().any(|r| ty.contains(r.rust_path.as_str()));
        if f.owner.is_some()
            || f.params.iter().any(|p| names_record(&p.owned))
            || names_record(&f.returns)
        {
            code.push_str("    let _classes = conv::Classes::look_up(py);\n");
        }
        for (n, p) in f.params.iter().enumerate() {
            if p.kind == ParamKind::Cls {
                // The class itself (a subclass goes back to the original).
                let _ = write!(
                    code,
                    "    if let Err(why) = conv::is_class(a{n}, {:?}) {{\n        return conv::back(py, why);\n    }}\n",
                    f.owner.as_deref().unwrap_or_default()
                );
                continue;
            }
            let _ = write!(
                code,
                "    let a{n}: {} = match FromPy::from_py(a{n}) {{\n        Ok(value) => value,\n        Err(why) => return conv::back(py, why),\n    }};\n",
                p.owned
            );
        }
        let args: Vec<String> = f
            .params
            .iter()
            .enumerate()
            .filter(|(_, p)| p.kind != ParamKind::Cls)
            .map(|(n, p)| match p.pass {
                Pass::Value => format!("a{n}"),
                Pass::Ref => format!("&a{n}"),
                Pass::AsDeref => format!("a{n}.as_deref()"),
                Pass::AsRef => format!("a{n}.as_ref()"),
            })
            .collect();
        let call = format!("{}({})", f.rust_path, args.join(", "));
        let body = if f.throws {
            format!("{call}.map_err(|e| (e.class_name(), e.message()))")
        } else {
            format!("Ok({call})")
        };
        let _ = write!(code, "    conv::call::<{}>(py, || {body})\n}}\n", f.returns);
    }
    for record in records {
        record_code(&mut code, record);
    }
    for (extension, members) in modules {
        // Loading a module is the first thing that runs of the crate: the
        // runtime learns the Python it serves before any function of the
        // core can be called (issue #212).
        let _ = write!(
            code,
            "\n#[pymodule]\nfn {extension}(m: &Bound<'_, PyModule>) -> PyResult<()> {{\n    conv::quiet_panics();\n    conv::follow_python(m.py());\n"
        );
        for (i, _) in members {
            let _ = writeln!(code, "    m.add_function(wrap_pyfunction!(f{i}, m)?)?;");
        }
        code.push_str("    Ok(())\n}\n");
    }
    code
}

/// A record's conversions: from a Python instance of exactly its class
/// (the class the linking code registered under its id), field by field,
/// and back to an instance made as its kind makes one. Each field's
/// conversion names the type the plan gives it (`<String as
/// FromPy>::from_py`): a core struct whose field has another type does not
/// compile, where an untyped conversion would follow the core's type and
/// every call would go back to the original as `type`, never judged a core
/// failure (Argus's review of PR #90, issue #92).
fn record_code(code: &mut String, record: &BoundRecord) {
    let path = &record.rust_path;
    let key = &record.id;
    let _ = write!(
        code,
        "\n/// `{}`\nimpl FromPy for {path} {{\n    fn from_py(o: &Bound<'_, PyAny>) -> Result<Self, conv::Why> {{\n        conv::record_of(o, {key:?})?;\n        Ok({path} {{\n",
        key.escape_debug()
    );
    for field in &record.fields {
        let _ = writeln!(
            code,
            "            {}: <{} as FromPy>::from_py(&conv::field(o, {:?})?)?,",
            field.rust_name, field.owned, field.name
        );
    }
    let _ = write!(
        code,
        "        }})\n    }}\n}}\n\nimpl conv::ToPy for {path} {{\n    fn to_py<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {{\n"
    );
    match record.kind {
        RecordKind::Dataclass => {
            let _ = writeln!(code, "        conv::dataclass(py, {key:?}, &[");
            for field in &record.fields {
                let _ = writeln!(
                    code,
                    "            ({:?}, <{} as conv::ToPy>::to_py(&self.{}, py)?),",
                    field.name, field.owned, field.rust_name
                );
            }
            code.push_str("        ])\n");
        }
        RecordKind::NamedTuple => {
            let _ = writeln!(code, "        conv::named_tuple(py, {key:?}, vec![");
            for field in &record.fields {
                let _ = writeln!(
                    code,
                    "            <{} as conv::ToPy>::to_py(&self.{}, py)?,",
                    field.owned, field.rust_name
                );
            }
            code.push_str("        ])\n");
        }
    }
    code.push_str("    }\n}\n");
}

/// Every file of the bind crate, by path relative to it.
pub fn files(functions: &[BoundFn], records: &[BoundRecord]) -> BTreeMap<String, String> {
    BTreeMap::from([
        ("Cargo.toml".to_string(), cargo_toml()),
        ("Cargo.lock".to_string(), CARGO_LOCK.to_string()),
        ("src/lib.rs".to_string(), lib_rs(functions, records)),
        ("src/conv.rs".to_string(), CONV_RS.to_string()),
    ])
}

/// The extension module of each file a plan chooses functions of. Two
/// paths can be spelled alike (`a_b.py` and `a/b.py`, `도구/계산.py` and
/// `도구/출력.py`): the first of them in the order of the paths keeps that
/// name and the others get a number that no other file has, since one
/// module for two files calls the function of one of them for both (issue
/// #233). Only this gives a file its name; the plan holds it.
pub fn extensions<'a>(files: impl IntoIterator<Item = &'a str>) -> BTreeMap<&'a str, String> {
    let files: BTreeSet<&str> = files.into_iter().collect();
    let mut extensions = BTreeMap::new();
    let mut plain = BTreeSet::new();
    let mut used = names::Given::default();
    let mut alike = Vec::new();
    for file in files {
        let name = extension_of(file);
        if plain.insert(name.clone()) {
            used.reserve(name.clone());
            extensions.insert(file, name);
        } else {
            alike.push((file, name));
        }
    }
    for (file, name) in alike {
        extensions.insert(file, used.give(name, |_| Vec::new()));
    }
    extensions
}

/// `_rustport_` and the path of a Python file without `.py`, every
/// character but ASCII letters, digits and `_` as `_` (`pkg/text.py` is
/// `_rustport_pkg_text`).
fn extension_of(file: &str) -> String {
    let stem = file.trim_end_matches(".py").replace('/', "_");
    let stem: String = stem
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    format!("_rustport_{stem}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn geom_paths() -> BTreeMap<String, String> {
        BTreeMap::from([
            (
                "geom::Point".to_string(),
                format!("{CORE_LIB}::geom::Point"),
            ),
            ("geom::Pair".to_string(), format!("{CORE_LIB}::geom::Pair")),
        ])
    }

    fn point_record() -> BoundRecord {
        BoundRecord {
            id: "geom.py:Point".into(),
            file: "geom.py".into(),
            name: "Point".into(),
            python_type: "geom.Point".into(),
            rust_path: format!("{CORE_LIB}::geom::Point"),
            kind: RecordKind::Dataclass,
            fields: vec![
                BoundField {
                    name: "x".into(),
                    rust_name: "x".into(),
                    owned: "f64".into(),
                },
                BoundField {
                    name: "y".into(),
                    rust_name: "y".into(),
                    owned: "f64".into(),
                },
            ],
        }
    }

    /// Issue #233: files whose paths are spelled alike get modules of their
    /// own. A name that only one file has stays as it was, also one that
    /// looks like a numbered one, and the order the files come in changes
    /// nothing.
    #[test]
    fn files_spelled_alike_get_an_extension_each() {
        let cases: &[&[(&str, &str)]] = &[
            &[
                ("pkg/text-2.py", "_rustport_pkg_text_2"),
                ("pkg/text.py", "_rustport_pkg_text"),
                ("text.py", "_rustport_text"),
            ],
            &[("a/b.py", "_rustport_a_b"), ("a_b.py", "_rustport_a_b2")],
            &[
                ("a-b.py", "_rustport_a_b"),
                ("a/b.py", "_rustport_a_b3"),
                ("a_b.py", "_rustport_a_b4"),
                ("a_b2.py", "_rustport_a_b2"),
            ],
            &[
                ("도구/계산.py", "_rustport______"),
                ("도구/출력.py", "_rustport______2"),
            ],
            // Alone, such a file keeps the name it had.
            &[("도구/출력.py", "_rustport______")],
            &[],
        ];
        for case in cases {
            let want: BTreeMap<&str, String> = case
                .iter()
                .map(|(file, name)| (*file, name.to_string()))
                .collect();
            let files = || case.iter().map(|(file, _)| *file);
            assert_eq!(extensions(files()), want);
            assert_eq!(extensions(files().rev().chain(files())), want);
        }
    }

    /// Two files with a function of one name: a module for each, with its
    /// own wrapper. In one module the second `add_function` took the place
    /// of the first (issue #233).
    #[test]
    fn functions_of_one_name_stay_in_the_modules_of_their_files() {
        let files = ["a_b.py", "a/b.py"];
        let extensions = extensions(files);
        let functions = files.map(|file| BoundFn {
            id: format!("{file}:rate"),
            file: file.into(),
            name: "rate".into(),
            extension: extensions[file].clone(),
            rust_path: format!("{CORE_LIB}::m::rate"),
            params: Vec::new(),
            returns: "i64".into(),
            throws: false,
            owner: None,
            kind: FnKind::Function,
        });
        let code = lib_rs(&functions, &[]);
        // Each module and the wrappers it adds.
        let until = |text: &'_ str, end: char| text[..text.find(end).unwrap()].to_string();
        let modules: Vec<(String, Vec<String>)> = code
            .split("#[pymodule]\nfn ")
            .skip(1)
            .map(|module| {
                let added = module.split("m.add_function(wrap_pyfunction!(").skip(1);
                (until(module, '('), added.map(|f| until(f, ',')).collect())
            })
            .collect();
        assert_eq!(
            modules,
            [
                ("_rustport_a_b".to_string(), vec!["f1".to_string()]),
                ("_rustport_a_b2".to_string(), vec!["f0".to_string()]),
            ],
            "{code}"
        );
    }

    /// A record's methods: `&self` is the record, `Self` and the struct's
    /// name (bare or by `crate::` path) are its core struct; `&mut self`,
    /// another module's struct and a record as a dict key or set item do
    /// not cross.
    #[test]
    fn records_cross_as_their_core_structs() {
        let paths = geom_paths();
        let types = Resolver {
            module: "geom",
            owner: Some("Point"),
            records: &paths,
        };
        let point = format!("{CORE_LIB}::geom::Point");
        let b = boundary_of("pub fn dist2(&self, other: &Point) -> f64", &types).unwrap();
        assert_eq!(b.receiver, Some((point.clone(), Pass::Ref)));
        assert_eq!(b.params, vec![(point.clone(), Pass::Ref)]);
        assert_eq!(b.returns, "f64");
        let b = boundary_of("pub fn origin() -> Self", &types).unwrap();
        assert_eq!((b.receiver, b.returns), (None, point.clone()));
        let b = boundary_of(
            "pub fn f(c: &[crate::geom::Point], p: Option<&Pair>) -> Vec<Option<Point>>",
            &types,
        )
        .unwrap();
        assert_eq!(
            b.params,
            vec![
                (format!("Vec<{point}>"), Pass::Ref),
                (format!("Option<{CORE_LIB}::geom::Pair>"), Pass::AsRef),
            ]
        );
        assert_eq!(b.returns, format!("Vec<Option<{point}>>"));
        for (signature, why) in [
            ("pub fn add(&mut self, p: &Point)", "&mut self"),
            ("pub fn f(o: &Other) -> i64", "o: &Other"),
            (
                "pub fn f(o: &crate::other::Point)",
                "o: &crate::other::Point",
            ),
            (
                "pub fn f(m: &IndexMap<Point, i64>)",
                "m: &IndexMap<Point, i64>",
            ),
            ("pub fn f(s: &IndexSet<Pair>)", "s: &IndexSet<Pair>"),
        ] {
            let error = boundary_of(signature, &types).unwrap_err();
            assert!(error.starts_with(why), "{signature}: {error}");
        }
        // A module-level function has no `Self`.
        let plain = Resolver {
            module: "geom",
            owner: None,
            records: &paths,
        };
        assert!(boundary_of("pub fn f() -> Self", &plain).is_err());
        assert!(boundary_of("pub fn f(&self) -> i64", &plain).is_err());
    }

    #[test]
    fn boundary_types_cross_and_others_are_named() {
        let types = Resolver::plain("textcore");
        let types = &types;
        let Boundary {
            receiver,
            params,
            returns,
            throws,
        } = boundary_of(
            "pub fn near_pairs(names: &[String], max_distance: i64) -> Result<Vec<(i64, i64, i64)>, Exception>",
            types,
        )
        .unwrap();
        assert_eq!(receiver, None);
        assert_eq!(
            params,
            vec![
                ("Vec<String>".to_string(), Pass::Ref),
                ("i64".to_string(), Pass::Value)
            ]
        );
        assert_eq!(returns, "Vec<(i64, i64, i64)>");
        assert!(throws);
        let Boundary {
            params,
            returns,
            throws,
            ..
        } = boundary_of(
            "pub fn f(a: Option<&str>, b: &IndexMap<String, py::Num>, c: Option<&[f64]>, d: &(i64,)) -> IndexSet<String>",
            types,
        )
        .unwrap();
        assert_eq!(
            params,
            vec![
                ("Option<String>".to_string(), Pass::AsDeref),
                (
                    format!("indexmap::IndexMap<String, {CORE_LIB}::py::Num>"),
                    Pass::Ref
                ),
                ("Option<Vec<f64>>".to_string(), Pass::AsDeref),
                ("(i64,)".to_string(), Pass::Ref),
            ]
        );
        assert_eq!(returns, "indexmap::IndexSet<String>");
        assert!(!throws);
        for (signature, why) in [
            (
                "pub fn f(names: &mut Vec<String>)",
                "names: &mut Vec<String>",
            ),
            ("pub fn f(r: &Request) -> i64", "r: &Request"),
            ("pub fn f(p: &py::Path) -> i64", "p: &py::Path"),
            ("pub fn f(m: &IndexMap<f64, i64>)", "m: &IndexMap<f64, i64>"),
            ("pub fn f(c: &dyn Fn(i64) -> i64)", "c: &dyn Fn"),
            ("pub fn f() -> Ledger", "반환값: Ledger"),
            ("pub fn f(&self) -> i64", "self를 받는 함수입니다"),
            ("pub fn f<T>(x: T) -> T", "제네릭 함수입니다"),
        ] {
            let error = boundary_of(signature, types).unwrap_err();
            assert!(error.starts_with(why), "{signature}: {error}");
        }
    }

    #[test]
    fn the_wrapper_converts_calls_and_answers() {
        let f = BoundFn {
            id: "textcore.py:near_pairs".into(),
            file: "textcore.py".into(),
            name: "near_pairs".into(),
            extension: extension_of("textcore.py"),
            rust_path: format!("{CORE_LIB}::textcore::near_pairs"),
            params: vec![
                BoundParam {
                    name: "names".into(),
                    kind: ParamKind::Positional,
                    owned: "Vec<String>".into(),
                    pass: Pass::Ref,
                },
                BoundParam {
                    name: "max_distance".into(),
                    kind: ParamKind::KeywordOnly,
                    owned: "i64".into(),
                    pass: Pass::Value,
                },
            ],
            returns: "Vec<(i64, i64, i64)>".into(),
            throws: true,
            owner: None,
            kind: FnKind::Function,
        };
        let code = lib_rs(&[f], &[]);
        assert!(
            code.contains("let a0: Vec<String> = match FromPy::from_py(a0)"),
            "{code}"
        );
        assert!(code.contains(
            "conv::call::<Vec<(i64, i64, i64)>>(py, || partial_core::textcore::near_pairs(&a0, a1).map_err(|e| (e.class_name(), e.message())))"
        ), "{code}");
        assert!(
            code.contains("fn _rustport_textcore(m: &Bound<'_, PyModule>)"),
            "{code}"
        );
        assert!(
            code.contains("m.add_function(wrap_pyfunction!(f0, m)?)?;"),
            "{code}"
        );
        // Loading the module tells the runtime the Python it serves,
        // before a function of the core is there to call (issue #212).
        assert!(
            code.contains(
                "-> PyResult<()> {\n    conv::quiet_panics();\n    conv::follow_python(m.py());\n    m.add_function(wrap_pyfunction!(f0, m)?)?;\n    Ok(())\n}\n"
            ),
            "{code}"
        );
        assert_eq!(extension_of("pkg/text-2.py"), "_rustport_pkg_text_2");
    }

    /// Issue #212: a partial core has no `main` to say which Python the
    /// original runs with, and the runtime's `sum` adds an int among
    /// floats as 3.14 does until it is told. The bind crate says it with
    /// the runtime's own function, from the version of the Python that
    /// loads it.
    #[test]
    fn the_python_version_goes_to_the_runtimes_function() {
        let runtime = include_str!("../skeleton/runtime_py/mod.rs");
        assert!(runtime.contains("\npub fn set_python_minor(minor: u32) {\n"));
        assert!(CONV_RS.contains("\npub fn follow_python(py: Python<'_>) {\n"));
        assert!(CONV_RS.contains(".and_then(|sys| sys.getattr(\"version_info\").ok())"));
        assert!(CONV_RS.contains(&format!(
            "        {CORE_LIB}::py::set_python_minor(minor);\n"
        )));
    }

    /// A method's wrapper takes `self` (or checks `cls` is the record's
    /// class) first and calls the core method; a record converts field by
    /// field from an instance of exactly its class and back to a new one.
    #[test]
    fn methods_and_records_are_wrapped() {
        let point = format!("{CORE_LIB}::geom::Point");
        let param = |name: &str, kind, owned: &str, pass| BoundParam {
            name: name.into(),
            kind,
            owned: owned.into(),
            pass,
        };
        let method = BoundFn {
            id: "geom.py:Point.dist2".into(),
            file: "geom.py".into(),
            name: "dist2".into(),
            extension: extension_of("geom.py"),
            rust_path: format!("{point}::dist2"),
            params: vec![
                param("self", ParamKind::Receiver, &point, Pass::Ref),
                param("other", ParamKind::Positional, &point, Pass::Ref),
            ],
            returns: "f64".into(),
            throws: false,
            owner: Some("geom.py:Point".into()),
            kind: FnKind::Method,
        };
        let class_method = BoundFn {
            id: "geom.py:Point.origin".into(),
            name: "origin".into(),
            rust_path: format!("{point}::origin"),
            params: vec![param("cls", ParamKind::Cls, &point, Pass::Value)],
            returns: point.clone(),
            kind: FnKind::Class,
            ..method.clone()
        };
        assert_eq!(method.ext_name(), "_rustport_m5_Point_dist2");
        assert_eq!(method.original_name(), "_rustport_morig_5_Point_dist2");
        assert_eq!(class_method.class_name(), Some("Point"));
        let mut pair = point_record();
        pair.id = "geom.py:Pair".into();
        pair.name = "Pair".into();
        pair.rust_path = format!("{CORE_LIB}::geom::Pair");
        pair.kind = RecordKind::NamedTuple;
        pair.fields[1].name = "이름".into();
        pair.fields[1].rust_name = "r#type".into();
        let code = lib_rs(&[method, class_method], &[point_record(), pair]);
        for wanted in [
            "#[pyo3(name = \"_rustport_m5_Point_dist2\")]",
            "conv::call::<f64>(py, || Ok(partial_core::geom::Point::dist2(&a0, &a1)))",
            "    if let Err(why) = conv::is_class(a0, \"geom.py:Point\") {\n        return conv::back(py, why);\n    }\n",
            "conv::call::<partial_core::geom::Point>(py, || Ok(partial_core::geom::Point::origin()))",
            "impl FromPy for partial_core::geom::Point {",
            "        conv::record_of(o, \"geom.py:Point\")?;",
            // Each field converts as the plan's type: a core struct with
            // another field type does not compile.
            "            x: <f64 as FromPy>::from_py(&conv::field(o, \"x\")?)?,",
            "        conv::dataclass(py, \"geom.py:Point\", &[\n            (\"x\", <f64 as conv::ToPy>::to_py(&self.x, py)?),",
            "impl conv::ToPy for partial_core::geom::Pair {",
            "            r#type: <f64 as FromPy>::from_py(&conv::field(o, \"이름\")?)?,",
            "        conv::named_tuple(py, \"geom.py:Pair\", vec![\n            <f64 as conv::ToPy>::to_py(&self.x, py)?,\n            <f64 as conv::ToPy>::to_py(&self.r#type, py)?,\n        ])",
        ] {
            assert!(code.contains(wanted), "{wanted}\n{code}");
        }
        // A call handing over or getting back a record looks the registry
        // up once (issue #92), not per instance.
        assert_eq!(
            code.matches("    let _classes = conv::Classes::look_up(py);\n")
                .count(),
            2,
            "{code}"
        );
        // `self` converts; `cls` is only checked.
        assert_eq!(
            code.matches("let a0: partial_core::geom::Point = match FromPy::from_py(a0)")
                .count(),
            1,
            "{code}"
        );
    }

    /// The shapes `partial_hooks.py ints` writes cross as `conv.rs` lets
    /// them: exact types, every item of a container.
    #[test]
    fn shapes_cross_as_the_bind_crate_converts() {
        use serde_json::json;
        for (owned, shape, crosses) in [
            ("f64", json!("float"), true),
            ("f64", json!("int"), false),
            ("i64", json!("bool"), false),
            ("i64", json!("int"), true),
            ("partial_core::py::Num", json!("int"), true),
            ("String", json!(["other", "markup.Markup"]), false),
            ("Option<String>", json!("none"), true),
            ("Vec<f64>", json!(["list", ["int", "float"]]), false),
            ("Vec<f64>", json!(["list", ["float"]]), true),
            ("Vec<f64>", json!(["list", []]), true),
            ("Vec<String>", json!(["tuple*", ["str"]]), true),
            ("Vec<String>", json!(["tuple", ["str", "str"]]), true),
            ("(i64, String)", json!(["tuple", ["int", "str"]]), true),
            ("(i64, String)", json!(["tuple", ["int"]]), false),
            ("(i64, String)", json!(["list", ["int", "str"]]), false),
            (
                "indexmap::IndexMap<String, i64>",
                json!(["dict", ["str"], ["int", "bool"]]),
                false,
            ),
            (
                "indexmap::IndexSet<String>",
                json!(["frozenset", ["str"]]),
                true,
            ),
            ("Vec<Vec<i64>>", json!("unknown"), true),
        ] {
            assert_eq!(
                accepts(owned, &shape, &BTreeMap::new()),
                crosses,
                "{owned} {shape}"
            );
        }
        // A record: an instance of exactly its class whose fields cross.
        let point = point_record();
        let records = BTreeMap::from([(point.rust_path.clone(), point)]);
        let p = |x: &str, class: &str| json!(["object", class, [["x", x], ["y", "float"]]]);
        for (owned, shape, crosses) in [
            ("partial_core::geom::Point", p("float", "geom.Point"), true),
            ("partial_core::geom::Point", p("int", "geom.Point"), false),
            ("partial_core::geom::Point", p("float", "geom.Sub"), false),
            (
                "partial_core::geom::Point",
                json!(["other", "geom.Point"]),
                false,
            ),
            (
                "partial_core::geom::Point",
                json!(["object", "geom.Point", [["x", "float"]]]),
                false,
            ),
            (
                "Vec<partial_core::geom::Point>",
                json!(["list", [p("float", "geom.Point")]]),
                true,
            ),
            ("Option<partial_core::geom::Point>", json!("none"), true),
        ] {
            assert_eq!(accepts(owned, &shape, &records), crosses, "{owned} {shape}");
        }
        assert_eq!(
            shape_text(&p("int", "geom.Point")),
            "geom.Point(x=int, y=float)"
        );
        assert_eq!(
            shape_text(&json!(["dict", ["str"], [["list", ["int", "float"]]]])),
            "dict[str, list[int | float]]"
        );
        assert_eq!(
            shape_text(&json!(["tuple", ["int", "none"]])),
            "tuple[int, None]"
        );
    }

    /// The bind crate goes back to the original function on the runtime's
    /// overflow panic: its message must stay the runtime's.
    #[test]
    fn the_overflow_message_is_the_runtimes() {
        let runtime = include_str!("../skeleton/runtime_py/mod.rs");
        assert!(runtime.contains(&format!("const INT_OVERFLOW: &str = \"{INT_OVERFLOW}\";")));
        assert!(CONV_RS.contains(&format!(
            "pub const INT_OVERFLOW: &str = \"{INT_OVERFLOW}\";"
        )));
        assert!(cargo_toml().contains(&format!("version = \"={PYO3_VERSION}\"")));
        assert!(cargo_toml().contains("[profile.release]\noverflow-checks = true\n"));
    }

    /// The bind crate's lock (issue #86): the bind and core crates with
    /// the dependencies their manifests name, pyo3 at the pinned version,
    /// and a checksum for every registry package.
    #[test]
    fn the_lock_pins_every_registry_package() {
        assert!(CARGO_LOCK.contains(&format!(
            "name = \"rustport_bind\"\nversion = \"0.1.0\"\ndependencies = [\n \"indexmap\",\n \"{CORE_LIB}\",\n \"pyo3\",\n]\n"
        )));
        assert!(CARGO_LOCK.contains(&format!(
            "name = \"{CORE_LIB}\"\nversion = \"0.1.0\"\ndependencies = [\n \"indexmap\",\n \"regex\",\n \"serde\",\n \"serde_json\",\n]\n"
        )));
        assert!(CARGO_LOCK.contains(&format!("name = \"pyo3\"\nversion = \"{PYO3_VERSION}\"\n")));
        let packages: Vec<&str> = CARGO_LOCK.split("\n[[package]]\n").skip(1).collect();
        assert!(packages.len() > 20, "{}", packages.len());
        for package in packages {
            let path = package.starts_with("name = \"rustport_bind\"\n")
                || package.starts_with(&format!("name = \"{CORE_LIB}\"\n"));
            let registry = package
                .contains("\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\n");
            assert_ne!(path, registry, "{package}");
            assert_eq!(registry, package.contains("\nchecksum = \""), "{package}");
        }
        assert!(files(&[], &[]).get("Cargo.lock").map(String::as_str) == Some(CARGO_LOCK));
    }
}
