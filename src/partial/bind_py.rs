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

use std::collections::BTreeMap;
use std::fmt::Write as _;

use serde::{Deserialize, Serialize};
use syn::{FnArg, GenericArgument, PathArguments, ReturnType, Type};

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
    /// The extension module beside the file (`_rustport_textcore`).
    pub extension: String,
    /// The core function's path (`partial_core::textcore::near_pairs`).
    pub rust_path: String,
    pub params: Vec<BoundParam>,
    /// The owned return type (`()` for none).
    pub returns: String,
    /// The core function returns `Result<_, Exception>`.
    pub throws: bool,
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
}

/// A core function's types as they cross the boundary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Boundary {
    /// Per parameter, the owned type and how it is handed over.
    pub params: Vec<(String, Pass)>,
    pub returns: String,
    pub throws: bool,
}

/// The parameter and return types of a core function's signature
/// (`pub fn near_pairs(names: &[String], max_distance: i64) -> ...`) as
/// they cross the boundary, or why one cannot: a type outside
/// `docs/partial.md`'s list (a project class, `&mut`, a callable, a
/// runtime type).
pub fn boundary_of(signature: &str) -> Result<Boundary, String> {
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
    let mut params = Vec::new();
    for input in &sig.inputs {
        let FnArg::Typed(typed) = input else {
            return Err("self를 받는 함수입니다".to_string());
        };
        let name = quote::ToTokens::to_token_stream(&typed.pat).to_string();
        let (owned, pass) = param_type(&typed.ty).map_err(|ty| format!("{name}: {ty}"))?;
        params.push((owned, pass));
    }
    let (returns, throws) = match &sig.output {
        ReturnType::Default => ("()".to_string(), false),
        ReturnType::Type(_, ty) => match result_ok(ty) {
            Some(ok) => (leaf(ok).map_err(|ty| format!("반환값: {ty}"))?, true),
            None => (leaf(ty).map_err(|ty| format!("반환값: {ty}"))?, false),
        },
    };
    Ok(Boundary {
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

fn param_type(ty: &Type) -> Result<(String, Pass), String> {
    if let Type::Reference(r) = ty {
        if r.mutability.is_some() {
            return Err(format!("{} (함수가 바꾸는 인자)", shown(ty)));
        }
        return Ok((borrowed(&r.elem).ok_or_else(|| shown(ty))?, Pass::Ref));
    }
    if let Some((name, args)) = path_parts(ty)
        && name == "Option"
        && args.len() == 1
        && let Type::Reference(r) = args[0]
    {
        if r.mutability.is_some() {
            return Err(shown(ty));
        }
        let inner = borrowed(&r.elem).ok_or_else(|| shown(ty))?;
        let pass = match &*r.elem {
            Type::Slice(_) => Pass::AsDeref,
            Type::Path(p) if p.path.is_ident("str") => Pass::AsDeref,
            _ => Pass::AsRef,
        };
        return Ok((format!("Option<{inner}>"), pass));
    }
    Ok((leaf(ty)?, Pass::Value))
}

/// The owned form of what a `&` borrows: `str` is `String`, `[T]` is
/// `Vec<T>`.
fn borrowed(ty: &Type) -> Option<String> {
    match ty {
        Type::Slice(s) => leaf(&s.elem).ok().map(|t| format!("Vec<{t}>")),
        Type::Path(p) if p.path.is_ident("str") => Some("String".to_string()),
        other => leaf(other).ok(),
    }
}

/// A boundary type in its owned form, with the bind crate's paths, or the
/// type as written when it is none.
fn leaf(ty: &Type) -> Result<String, String> {
    if let Type::Tuple(t) = ty {
        if t.elems.is_empty() {
            return Ok("()".to_string());
        }
        if t.elems.len() > 6 {
            return Err(shown(ty));
        }
        let parts = t.elems.iter().map(leaf).collect::<Result<Vec<_>, _>>()?;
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
        let text = leaf(t)?;
        if text.contains("f64")
            || text.contains("Num")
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
        ("Vec", [t]) => Ok(format!("Vec<{}>", leaf(t)?)),
        ("Option", [t]) => Ok(format!("Option<{}>", leaf(t)?)),
        ("IndexMap", [k, v]) | ("indexmap::IndexMap", [k, v]) => Ok(format!(
            "indexmap::IndexMap<{}, {}>",
            hashable(k)?,
            leaf(v)?
        )),
        ("IndexSet", [t]) | ("indexmap::IndexSet", [t]) => {
            Ok(format!("indexmap::IndexSet<{}>", hashable(t)?))
        }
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
/// [key shapes], [value shapes]]`, `["other", "module.Class"]`. An
/// `"unknown"` shape (too large to write) and a type this does not know
/// are taken as crossing: suggest leaves a function out only on what it
/// saw.
pub fn accepts(owned: &str, shape: &serde_json::Value) -> bool {
    match syn::parse_str::<Type>(owned) {
        Ok(ty) => accepts_type(&ty, shape),
        Err(_) => true,
    }
}

fn accepts_type(ty: &Type, shape: &serde_json::Value) -> bool {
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
    let all = |t: &Type, i: usize| items(i).iter().all(|s| accepts_type(t, s));
    if let Type::Tuple(t) = ty {
        return kind == "tuple"
            && items(1).len() == t.elems.len()
            && t.elems
                .iter()
                .zip(items(1))
                .all(|(t, s)| accepts_type(t, s));
    }
    let Some((name, args)) = path_parts(ty) else {
        return true;
    };
    match (
        name.rsplit("::").next().unwrap_or_default(),
        args.as_slice(),
    ) {
        ("i64", []) => shape == "int",
        ("f64", []) => shape == "float",
        ("bool", []) => shape == "bool",
        ("String", []) => shape == "str",
        ("Num", []) => shape == "int" || shape == "float",
        ("Option", [t]) => shape == "none" || accepts_type(t, shape),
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
        "other" => parts
            .get(1)
            .and_then(Value::as_str)
            .unwrap_or("?")
            .to_string(),
        _ => "?".to_string(),
    }
}

/// `bind/Cargo.toml`.
pub fn cargo_toml() -> String {
    format!(
        "# Written by rustport (docs/partial.md); do not edit.\n[package]\nname = \"rustport_bind\"\nversion = \"0.1.0\"\nedition = \"2021\"\npublish = false\n\n[lib]\nname = \"rustport_bind\"\ncrate-type = [\"cdylib\"]\npath = \"src/lib.rs\"\n\n[dependencies]\nindexmap = \"2\"\n{CORE_LIB} = {{ path = \"../core\" }}\npyo3 = {{ version = \"={PYO3_VERSION}\", default-features = false, features = [\"macros\", \"abi3-py312\", \"extension-module\"] }}\n\n# i64 arithmetic of the core that leaves i64 panics, and the call goes\n# back to the original Python function (Python ints have no limit).\n[profile.release]\noverflow-checks = true\n\n[workspace]\n"
    )
}

/// `bind/src/lib.rs`: a wrapper per function and a module per extension.
pub fn lib_rs(functions: &[BoundFn]) -> String {
    let mut code = String::from(
        "//! Written by rustport from the selection (docs/partial.md); do not edit.\n\nmod conv;\n\nuse conv::FromPy;\nuse pyo3::prelude::*;\n",
    );
    let mut modules: BTreeMap<&str, Vec<(usize, &BoundFn)>> = BTreeMap::new();
    for (i, f) in functions.iter().enumerate() {
        modules.entry(&f.extension).or_default().push((i, f));
        let _ = write!(
            code,
            "\n/// `{}`\n#[pyfunction]\n#[pyo3(name = \"{}\")]\nfn f{i}<'py>(\n    py: Python<'py>,\n",
            f.id, f.name
        );
        for (n, _) in f.params.iter().enumerate() {
            let _ = writeln!(code, "    a{n}: &Bound<'py, PyAny>,");
        }
        code.push_str(") -> PyResult<Bound<'py, PyAny>> {\n");
        for (n, p) in f.params.iter().enumerate() {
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
    for (extension, members) in modules {
        let _ = write!(
            code,
            "\n#[pymodule]\nfn {extension}(m: &Bound<'_, PyModule>) -> PyResult<()> {{\n    conv::quiet_panics();\n"
        );
        for (i, _) in members {
            let _ = writeln!(code, "    m.add_function(wrap_pyfunction!(f{i}, m)?)?;");
        }
        code.push_str("    Ok(())\n}\n");
    }
    code
}

/// Every file of the bind crate, by path relative to it.
pub fn files(functions: &[BoundFn]) -> BTreeMap<String, String> {
    BTreeMap::from([
        ("Cargo.toml".to_string(), cargo_toml()),
        ("Cargo.lock".to_string(), CARGO_LOCK.to_string()),
        ("src/lib.rs".to_string(), lib_rs(functions)),
        ("src/conv.rs".to_string(), CONV_RS.to_string()),
    ])
}

/// The extension module of a Python file: `_rustport_` and its path
/// without `.py`, `/` as `_` (`pkg/text.py` is `_rustport_pkg_text`), so
/// two files of one name in different folders get different modules.
pub fn extension_of(file: &str) -> String {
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

    #[test]
    fn boundary_types_cross_and_others_are_named() {
        let Boundary {
            params,
            returns,
            throws,
        } = boundary_of(
            "pub fn near_pairs(names: &[String], max_distance: i64) -> Result<Vec<(i64, i64, i64)>, Exception>",
        )
        .unwrap();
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
        } = boundary_of(
            "pub fn f(a: Option<&str>, b: &IndexMap<String, py::Num>, c: Option<&[f64]>, d: &(i64,)) -> IndexSet<String>",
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
            let error = boundary_of(signature).unwrap_err();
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
        };
        let code = lib_rs(&[f]);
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
        assert_eq!(extension_of("pkg/text-2.py"), "_rustport_pkg_text_2");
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
            assert_eq!(accepts(owned, &shape), crosses, "{owned} {shape}");
        }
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
        assert!(files(&[]).get("Cargo.lock").map(String::as_str) == Some(CARGO_LOCK));
    }
}
