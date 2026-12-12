//! The `bind` crate of a TypeScript partial conversion (docs/partial.md):
//! a Node native addon (napi-rs) whose functions take a linked function's
//! arguments, call the core and answer `[status, value]` (`bind/conv.rs`).
//! Every file is the rules' template of the plan, compared byte for byte
//! before a build; `build.rs` (code that runs at build time) is also
//! checked against [`BUILD_RS_SHA256`], and `Cargo.lock` is the template
//! [`CARGO_LOCK`], fetched with `--locked` and built with `--frozen`.
//!
//! napi-rs registers the module (`napi-derive`'s `module_exports`) and
//! links it (`napi-build`); the values cross through raw N-API calls in
//! `conv.rs` rather than napi's own conversions, which read a string as
//! UTF-8 (a lone surrogate becomes U+FFFD), take any object for a declared
//! type and run getters and proxy traps.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use crate::partial::ts::TsBoundFn;
use crate::partial::ts::shape::{MapKey, NoneKind, Pass, Shape};

/// `bind/src/conv.rs`.
pub const CONV_RS: &str = include_str!("bind/conv.rs");

/// `bind/Cargo.lock`: the bind crate with napi, napi-derive, napi-build
/// and the core's rule dependencies, every registry package pinned with
/// its checksum. Made once with `cargo generate-lockfile` on the crates
/// `convert --partial` writes; changing [`cargo_toml`] or the core's
/// dependencies means making it again.
pub const CARGO_LOCK: &str = include_str!("bind/Cargo.lock");

/// `bind/build.rs`: napi-build's link setup.
pub const BUILD_RS: &str = "// Written by rustport (docs/partial.md); do not edit.\nfn main() {\n    napi_build::setup();\n}\n";

/// SHA-256 of [`BUILD_RS`]: the build script runs at build time, so the
/// one in the folder must be exactly this (checked with the other files,
/// and by its hash, before `cargo` starts).
pub const BUILD_RS_SHA256: &str =
    "3f8793450f59fbdf337353c0668bdcf9d5f9f856b412d826d8529898fcf18f18";

/// The pinned napi-rs versions.
pub const NAPI_VERSION: &str = "3.17.0";
pub const NAPI_DERIVE_VERSION: &str = "3.8.0";
pub const NAPI_BUILD_VERSION: &str = "2.7.0";

/// The core crate's library name.
pub use crate::partial::bind_py::CORE_LIB;

/// `bind/Cargo.toml`.
pub fn cargo_toml() -> String {
    format!(
        "# Written by rustport (docs/partial.md); do not edit.\n[package]\nname = \"rustport_bind\"\nversion = \"0.1.0\"\nedition = \"2021\"\npublish = false\nbuild = \"build.rs\"\n\n[lib]\nname = \"rustport_bind\"\ncrate-type = [\"cdylib\"]\npath = \"src/lib.rs\"\n\n[dependencies]\nindexmap = \"2\"\n{CORE_LIB} = {{ path = \"../core\" }}\nnapi = {{ version = \"={NAPI_VERSION}\", default-features = false, features = [\"napi6\"] }}\nnapi-derive = {{ version = \"={NAPI_DERIVE_VERSION}\", default-features = false }}\n\n[build-dependencies]\nnapi-build = \"={NAPI_BUILD_VERSION}\"\n\n# Arithmetic that overflows panics, as in the full conversion: the call\n# goes back to the original function, and the comparison counts it.\n[profile.release]\noverflow-checks = true\n\n[workspace]\n"
    )
}

/// Every file of the bind crate for `functions`.
pub fn files(functions: &[TsBoundFn]) -> BTreeMap<String, String> {
    BTreeMap::from([
        ("Cargo.toml".to_string(), cargo_toml()),
        ("Cargo.lock".to_string(), CARGO_LOCK.to_string()),
        ("build.rs".to_string(), BUILD_RS.to_string()),
        ("src/conv.rs".to_string(), CONV_RS.to_string()),
        ("src/lib.rs".to_string(), lib_rs(functions)),
    ])
}

/// Makes the Rust expressions that read and make one shape. Each name it
/// introduces is fresh (`v1`, `v2`, ...).
struct Gen {
    n: usize,
}

impl Gen {
    fn var(&mut self) -> String {
        self.n += 1;
        format!("v{}", self.n)
    }

    /// An expression of type `Result<owned, Why>` reading the `Raw` in
    /// `raw` (a variable name).
    fn read(&mut self, shape: &Shape, raw: &str) -> String {
        match shape {
            Shape::Number => format!("conv::read_number(env, {raw})"),
            Shape::String => format!("conv::read_string(env, {raw})"),
            Shape::Boolean => format!("conv::read_bool(env, {raw})"),
            Shape::Unit => "Ok(())".to_string(),
            Shape::Option { inner, none } => {
                let test = match none {
                    NoneKind::Null => "is_null",
                    NoneKind::Undefined => "is_undefined",
                };
                let inner_read = self.read(inner, raw);
                format!(
                    "(|| -> Result<{}, Why> {{ if conv::{test}(env, {raw})? {{ return Ok(None); }} Ok(Some({inner_read}?)) }})()",
                    shape.owned()
                )
            }
            Shape::Array { item } => {
                let x = self.var();
                let item_read = self.read(item, &x);
                format!(
                    "conv::array_items(env, {raw}).and_then(|items| items.into_iter().map(|{x}| {item_read}).collect::<Result<Vec<_>, Why>>())"
                )
            }
            Shape::Map { key, value } => {
                let (out, k, v) = (self.var(), self.var(), self.var());
                let value_read = self.read(value, &v);
                // A `Map`'s keys are already apart under SameValueZero, and
                // `NumKey` compares the same way: no two keys merge, and
                // the order stays.
                let key_read = match key {
                    MapKey::String => format!("conv::read_string(env, {k})?"),
                    MapKey::Number => {
                        format!("{CORE_LIB}::js::NumKey::new(conv::read_number(env, {k})?)")
                    }
                };
                format!(
                    "(|| -> Result<{}, Why> {{ let mut {out} = indexmap::IndexMap::new(); conv::map_entries(env, {raw}, &mut |env: conv::Env, {k}: conv::Raw, {v}: conv::Raw| -> Result<(), Why> {{ let {k} = {key_read}; {out}.insert({k}, {value_read}?); Ok(()) }})?; Ok({out}) }})()",
                    shape.owned()
                )
            }
            Shape::Object { rust, fields, .. } => {
                let f = self.var();
                let names: Vec<String> = fields.iter().map(|x| format!("{:?}", x.ts)).collect();
                let required: Vec<&str> = fields
                    .iter()
                    .map(|x| if x.optional { "false" } else { "true" })
                    .collect();
                let mut inits = Vec::new();
                for (i, field) in fields.iter().enumerate() {
                    let x = self.var();
                    let value = if field.optional {
                        let present = self.read(&field.shape, &x);
                        format!("match {f}[{i}] {{ Some({x}) => {present}?, None => None }}")
                    } else {
                        let present = self.read(&field.shape, &x);
                        format!("{{ let {x} = {f}[{i}].ok_or(Why::Type)?; {present}? }}")
                    };
                    inits.push(format!("{}: {value}", field.rust));
                }
                format!(
                    "(|| -> Result<{rust}, Why> {{ let {f} = conv::object_fields(env, {raw}, &[{}], &[{}])?; Ok({rust} {{ {} }}) }})()",
                    names.join(", "),
                    required.join(", "),
                    inits.join(", ")
                )
            }
        }
    }

    /// An expression of type `Result<Raw, Why>` making a JavaScript value
    /// of the Rust value `value` (an expression of type `&owned`).
    fn make(&mut self, shape: &Shape, value: &str) -> String {
        match shape {
            Shape::Number => format!("conv::make_number(env, *{value})"),
            Shape::String => format!("conv::make_string(env, {value})"),
            Shape::Boolean => format!("conv::make_bool(env, *{value})"),
            Shape::Unit => "conv::make_undefined(env)".to_string(),
            Shape::Option { inner, none } => {
                let x = self.var();
                let inner_make = self.make(inner, &x);
                let missing = match none {
                    NoneKind::Null => "conv::make_null(env)",
                    NoneKind::Undefined => "conv::make_undefined(env)",
                };
                format!("match {value} {{ Some({x}) => {inner_make}, None => {missing} }}")
            }
            Shape::Array { item } => {
                let (arr, i, x) = (self.var(), self.var(), self.var());
                let item_make = self.make(item, &x);
                format!(
                    "(|| -> Result<conv::Raw, Why> {{ let {arr} = conv::new_array(env, {value}.len())?; for ({i}, {x}) in {value}.iter().enumerate() {{ conv::set_index(env, {arr}, {i}, {item_make}?)?; }} Ok({arr}) }})()"
                )
            }
            Shape::Map { key, value: item } => {
                let (map, k, x) = (self.var(), self.var(), self.var());
                let item_make = self.make(item, &x);
                let key_make = match key {
                    MapKey::String => format!("conv::make_string(env, {k})?"),
                    MapKey::Number => format!("conv::make_number(env, {k}.value())?"),
                };
                format!(
                    "(|| -> Result<conv::Raw, Why> {{ let {map} = conv::new_map(env)?; for ({k}, {x}) in {value}.iter() {{ conv::map_set(env, {map}, {key_make}, {item_make}?)?; }} Ok({map}) }})()"
                )
            }
            Shape::Object { fields, .. } => {
                let o = self.var();
                let mut sets = Vec::new();
                for field in fields {
                    let place = format!("&({value}).{}", field.rust);
                    // An optional property that is absent is left out, as
                    // `x?: T` reads; a present one is set.
                    if field.optional {
                        let Shape::Option { inner, .. } = &field.shape else {
                            unreachable!("an optional field's shape is an option")
                        };
                        let x = self.var();
                        let inner_make = self.make(inner, &x);
                        sets.push(format!(
                            "if let Some({x}) = {place} {{ conv::set_named(env, {o}, {:?}, {inner_make}?)?; }}",
                            field.ts
                        ));
                    } else {
                        let x = self.var();
                        let field_make = self.make(&field.shape, &x);
                        sets.push(format!(
                            "{{ let {x} = {place}; conv::set_named(env, {o}, {:?}, {field_make}?)?; }}",
                            field.ts
                        ));
                    }
                }
                format!(
                    "(|| -> Result<conv::Raw, Why> {{ let {o} = conv::new_object(env)?; {} Ok({o}) }})()",
                    sets.join(" ")
                )
            }
        }
    }
}

/// `bind/src/lib.rs`: a wrapper per function, exported under its plan
/// name (`f0`, `f1`, ...), and the module registration.
pub fn lib_rs(functions: &[TsBoundFn]) -> String {
    let mut code = String::from(
        "//! Written by rustport from the selection (docs/partial.md); do not edit.\n\n#![allow(clippy::all, unused_parens, unused_variables)]\n\nmod conv;\n\nuse conv::{Answer, Why};\nuse napi::JsValue;\n",
    );
    let mut table = Vec::new();
    for f in functions {
        let mut g = Gen { n: 0 };
        let n = f.params.len();
        let _ = write!(
            code,
            "\n/// `{}`\nunsafe extern \"C\" fn {}(env: conv::Env, info: conv::Info) -> conv::Raw {{\n    conv::call::<{n}>(env, info, |env, args| {{\n",
            f.id.escape_debug(),
            f.export
        );
        let mut call_args = Vec::new();
        for (i, p) in f.params.iter().enumerate() {
            let raw = g.var();
            let read = g.read(&p.shape, &raw);
            let _ = write!(
                code,
                "        let {raw} = args[{i}];\n        let a{i}: {} = match {read} {{\n            Ok(v) => v,\n            Err(why) => return Answer::Back(why),\n        }};\n",
                p.shape.owned()
            );
            call_args.push(match p.pass {
                Pass::Value => format!("a{i}"),
                Pass::Ref => format!("&a{i}"),
                Pass::OptDeref => format!("a{i}.as_deref()"),
                Pass::OptRef => format!("a{i}.as_ref()"),
            });
        }
        let core_call = format!("{}({})", f.rust_path, call_args.join(", "));
        let result = if f.throws {
            format!("{core_call}.map_err(|e| (e.name(), e.message()))")
        } else {
            format!("Ok::<_, (String, String)>({core_call})")
        };
        let value = g.var();
        let make = g.make(&f.returns, &value);
        let _ = write!(
            code,
            "        let result = {result};\n        conv::answer(env, result, |env, {value}| {make})\n    }})\n}}\n"
        );
        table.push(format!("(c{:?}, {} as conv::Callback)", f.export, f.export));
    }
    let _ = write!(
        code,
        "\n#[napi_derive::napi(module_exports)]\npub fn register(exports: napi::bindgen_prelude::Object, env: napi::Env) -> napi::Result<()> {{\n    let table: [(&std::ffi::CStr, conv::Callback); {}] = [{}];\n    // SAFETY: the environment and the exports object come from Node for\n    // this module's registration.\n    unsafe {{ conv::export(env.raw(), exports.raw(), &table) }}\n        .map_err(|_| napi::Error::from_reason(\"rustport: the extension could not register its functions\"))\n}}\n",
        table.len(),
        table.join(", ")
    );
    code
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The hash rustport compares `build.rs` with is the template's.
    #[test]
    fn the_build_script_hash_is_the_templates() {
        use sha2::{Digest, Sha256};
        let hex: String = Sha256::digest(BUILD_RS.as_bytes())
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        assert_eq!(hex, BUILD_RS_SHA256);
    }

    /// The lock pins exactly the napi-rs versions the manifest asks for.
    #[test]
    fn the_lock_pins_the_manifest_versions() {
        let manifest = cargo_toml();
        for (name, version) in [
            ("napi", NAPI_VERSION),
            ("napi-derive", NAPI_DERIVE_VERSION),
            ("napi-build", NAPI_BUILD_VERSION),
        ] {
            assert!(
                CARGO_LOCK.contains(&format!("name = \"{name}\"\nversion = \"{version}\"\n")),
                "{name}"
            );
            assert!(manifest.contains(&format!("\"={version}\"")), "{name}");
        }
        assert!(CARGO_LOCK.contains("name = \"partial_core\""));
    }
}
