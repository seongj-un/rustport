//! Which TypeScript values cross into a partial conversion's core and
//! back (docs/partial.md "TypeScript 경계"): the shape of each parameter
//! and of the value, read from the program's TypeScript types and checked
//! against the Rust types the rules wrote.
//!
//! - `number` is `f64` both ways, bit for bit (`-0`, `NaN`, `Infinity`,
//!   integers past 2^53): JavaScript has one number type, and the rules
//!   write `number` as `f64` everywhere, so no value is told apart as an
//!   integer and none goes back for its range.
//! - `string` is `String`, read as UTF-16; a lone surrogate cannot be a
//!   Rust `String` and goes back (`surrogate`).
//! - `boolean`, `T | null`, `T | undefined` (and `x?: T`), `T[]`, a
//!   declared interface or object type alias (a plain object with exactly
//!   those properties, made back in declaration order), `Map<string, T>`,
//!   and `Map<number, T>` as `IndexMap<js::NumKey, T>`: the runtime's key
//!   compares as `Map` does (SameValueZero: `-0` is `+0`, `NaN` is one
//!   key), keys keep their bits and the map its insertion order.
//! - Nothing else crosses: class instances, tuples, `Record`, unions
//!   besides the nullable ones, functions, `Set`, literal types, a `Map`
//!   with other keys.

use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::ir::{self, Item, Program, Type};
use crate::partial::bind_py::CORE_LIB;

/// What a missing value is on the TypeScript side.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NoneKind {
    Null,
    Undefined,
}

/// The shape of a value at the boundary.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Shape {
    Number,
    String,
    Boolean,
    /// `void`: `undefined` back.
    Unit,
    Option {
        inner: Box<Shape>,
        none: NoneKind,
    },
    Array {
        item: Box<Shape>,
    },
    /// `Map<string, T>`, or `Map<number, T>` (`key: number`; plans of
    /// string maps read and write as before).
    Map {
        #[serde(default, skip_serializing_if = "MapKey::is_string")]
        key: MapKey,
        value: Box<Shape>,
    },
    /// A declared interface or object type: `rust` is the core struct's
    /// path, `fields` in declaration order.
    Object {
        ts: String,
        rust: String,
        fields: Vec<ShapeField>,
    },
}

/// The key of a `Map` that crosses.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MapKey {
    /// `String` in the core.
    #[default]
    String,
    /// `js::NumKey` in the core (the runtime's SameValueZero key).
    Number,
}

impl MapKey {
    fn is_string(&self) -> bool {
        *self == MapKey::String
    }

    /// The key type in the bind crate.
    fn owned(self) -> String {
        match self {
            MapKey::String => "String".into(),
            MapKey::Number => format!("{CORE_LIB}::js::NumKey"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ShapeField {
    /// The property name in TypeScript.
    pub ts: String,
    /// The struct field in Rust.
    pub rust: String,
    pub shape: Shape,
    /// `name?:`: may be absent (its shape is an `undefined` option).
    pub optional: bool,
}

/// How the core function takes a parameter.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Pass {
    /// By value (`f64`, `bool`, `Option<f64>`).
    Value,
    /// Borrowed (`&str`, `&[T]`, `&Struct`, `&IndexMap<..>`).
    Ref,
    /// `Option<&str>`, `Option<&[T]>`: `.as_deref()`.
    OptDeref,
    /// `Option<&Struct>`: `.as_ref()`.
    OptRef,
}

impl Shape {
    /// The owned Rust type, as the bind crate names it.
    pub fn owned(&self) -> String {
        match self {
            Shape::Number => "f64".into(),
            Shape::String => "String".into(),
            Shape::Boolean => "bool".into(),
            Shape::Unit => "()".into(),
            Shape::Option { inner, .. } => format!("Option<{}>", inner.owned()),
            Shape::Array { item } => format!("Vec<{}>", item.owned()),
            Shape::Map { key, value } => {
                format!("indexmap::IndexMap<{}, {}>", key.owned(), value.owned())
            }
            Shape::Object { rust, .. } => rust.clone(),
        }
    }

    /// TypeScript's spelling, for messages.
    pub fn ts(&self) -> String {
        match self {
            Shape::Number => "number".into(),
            Shape::String => "string".into(),
            Shape::Boolean => "boolean".into(),
            Shape::Unit => "void".into(),
            Shape::Option { inner, none } => format!(
                "{} | {}",
                inner.ts(),
                if *none == NoneKind::Null {
                    "null"
                } else {
                    "undefined"
                }
            ),
            Shape::Array { item } => format!("{}[]", item.ts()),
            Shape::Map { key, value } => format!(
                "Map<{}, {}>",
                match key {
                    MapKey::String => "string",
                    MapKey::Number => "number",
                },
                value.ts()
            ),
            Shape::Object { ts, .. } => ts.clone(),
        }
    }
}

/// A Rust struct of the core, as the rules rendered it.
#[derive(Clone)]
pub struct RustStruct {
    /// `(Rust field, TypeScript property, type)` in order.
    pub fields: Vec<(String, String, syn::Type)>,
}

/// The structs of the core's modules: `(module, name)` to fields. Read
/// once per program from the rendered files (`src/<module>.rs`).
pub fn structs_of(files: &BTreeMap<String, String>) -> BTreeMap<(String, String), RustStruct> {
    let mut out = BTreeMap::new();
    for (path, text) in files {
        let Some(module) = path
            .strip_prefix("src/")
            .and_then(|p| p.strip_suffix(".rs"))
            .filter(|m| !m.contains('/'))
        else {
            continue;
        };
        let Ok(parsed) = syn::parse_file(text) else {
            continue;
        };
        for item in parsed.items {
            let syn::Item::Struct(s) = item else { continue };
            let syn::Fields::Named(named) = &s.fields else {
                continue;
            };
            let mut fields = Vec::new();
            for f in &named.named {
                let Some(ident) = &f.ident else { continue };
                let rust = ident.to_string();
                let mut ts = rust.trim_start_matches("r#").to_string();
                for attr in &f.attrs {
                    if !attr.path().is_ident("serde") {
                        continue;
                    }
                    let _ = attr.parse_nested_meta(|meta| {
                        if meta.path.is_ident("rename") {
                            let value: syn::LitStr = meta.value()?.parse()?;
                            ts = value.value();
                        } else if meta.input.peek(syn::Token![=]) {
                            let _: syn::Expr = meta.value()?.parse()?;
                        }
                        Ok(())
                    });
                }
                fields.push((rust, ts, f.ty.clone()));
            }
            out.insert(
                (module.to_string(), s.ident.to_string()),
                RustStruct { fields },
            );
        }
    }
    out
}

/// What the shapes are read from: the program's declarations, the
/// TypeScript file of each Rust module, and the rendered structs.
pub struct Reader<'a> {
    /// [`Program::items_by_name`].
    items: BTreeMap<(&'a str, &'a str), (&'a str, &'a Item)>,
    /// TypeScript file to Rust module.
    modules: &'a BTreeMap<String, String>,
    structs: &'a BTreeMap<(String, String), RustStruct>,
    /// How many types were read for all shapes so far ([`PROGRAM_PARTS`]).
    read: Cell<usize>,
}

/// The way to the type [`Reader::shape`] reads.
#[derive(Default)]
struct Way {
    /// The declared types it is inside of, by (file, name).
    inside: BTreeSet<(String, String)>,
    /// How many types were read for this value ([`VALUE_PARTS`]).
    read: usize,
}

/// One function's boundary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Boundary {
    pub params: Vec<(String, Shape, Pass)>,
    pub returns: Shape,
    pub throws: bool,
}

/// Depth past which a type is not followed (a declared type naming
/// itself through others).
pub const MAX_DEPTH: usize = 16;

/// How many types the shape of one value may be read from. A shape has the
/// fields of a declared type at every place that names it, so interfaces
/// that hold the next one in five fields take five times as many each: 14 of
/// them, a source of 736 bytes, took all memory (issue #170).
const VALUE_PARTS: usize = 4096;

/// The same for all functions of a program together: its plan keeps the
/// shape of every one. Those of a function that does not cross are dropped
/// and count no more ([`Reader::boundary`]).
const PROGRAM_PARTS: usize = 1 << 19;

impl<'a> Reader<'a> {
    pub fn new(
        program: &'a Program,
        modules: &'a BTreeMap<String, String>,
        structs: &'a BTreeMap<(String, String), RustStruct>,
    ) -> Reader<'a> {
        Reader {
            items: program.items_by_name(),
            modules,
            structs,
            read: Cell::new(0),
        }
    }

    fn item(&self, file: &str, name: &str) -> Option<&'a Item> {
        self.items.get(&(file, name)).map(|(_, item)| *item)
    }

    /// The shape of a value of the TypeScript type `ty`.
    fn shape_of(&self, ty: &Type) -> Result<Shape, String> {
        self.shape(ty, 0, &mut Way::default())
    }

    fn shape(&self, ty: &Type, depth: usize, way: &mut Way) -> Result<Shape, String> {
        if depth > MAX_DEPTH {
            return Err("너무 깊게 중첩된 타입".into());
        }
        way.read += 1;
        self.read.set(self.read.get() + 1);
        if way.read > VALUE_PARTS {
            return Err(format!(
                "안에 든 타입이 너무 많습니다(값 하나에 {VALUE_PARTS}개까지)"
            ));
        }
        if self.read.get() > PROGRAM_PARTS {
            return Err(format!(
                "함수들이 주고받는 값에 든 타입이 너무 많습니다(모두 합쳐 {PROGRAM_PARTS}개까지)"
            ));
        }
        Ok(match ty {
            Type::Number => Shape::Number,
            Type::String => Shape::String,
            Type::Boolean => Shape::Boolean,
            Type::Void => Shape::Unit,
            Type::Array { element } => Shape::Array {
                item: Box::new(self.shape(element, depth + 1, way)?),
            },
            Type::Map { key, value } => Shape::Map {
                key: match key.as_ref() {
                    Type::String => MapKey::String,
                    Type::Number => MapKey::Number,
                    _ => return Err("문자열·숫자 키가 아닌 Map".into()),
                },
                value: Box::new(self.shape(value, depth + 1, way)?),
            },
            Type::Union { types } => {
                let null = types.iter().any(|t| matches!(t, Type::Null));
                let undefined = types
                    .iter()
                    .any(|t| matches!(t, Type::Undefined | Type::Void));
                let rest: Vec<&Type> = types
                    .iter()
                    .filter(|t| !matches!(t, Type::Null | Type::Undefined | Type::Void))
                    .collect();
                if rest.len() != 1 || null == undefined {
                    return Err("null 하나나 undefined 하나와 묶인 타입 하나가 아닌 유니온".into());
                }
                Shape::Option {
                    inner: Box::new(self.shape(rest[0], depth + 1, way)?),
                    none: if null {
                        NoneKind::Null
                    } else {
                        NoneKind::Undefined
                    },
                }
            }
            Type::Named { name, file, args } => {
                if !args.is_empty() {
                    return Err(format!("타입 인자가 있는 타입 {name}"));
                }
                self.object(name, file, depth, way)?
            }
            Type::Set { .. } => return Err("Set".into()),
            Type::Record { .. } => return Err("Record(일반 객체 사전)".into()),
            Type::Tuple { .. } => return Err("튜플".into()),
            Type::Object { .. } => {
                return Err("이름 없는 객체 타입(interface나 type으로 선언해 주세요)".into());
            }
            Type::Literal { .. } => return Err("리터럴 타입".into()),
            Type::Function { .. } => return Err("함수".into()),
            Type::Any | Type::Unknown => return Err("any나 unknown(타입을 정해 주세요)".into()),
            Type::Never => return Err("never".into()),
            Type::Bigint => return Err("bigint".into()),
            Type::TypeParam { name } => return Err(format!("타입 매개변수 {name}")),
            Type::Intersection { .. } => return Err("교차 타입(&)".into()),
            Type::Error => {
                return Err("Error 객체(예외로 던지면 이름과 메시지로 넘어갑니다)".into());
            }
            Type::Regexp => return Err("RegExp".into()),
            Type::Other { text } => {
                return Err(format!(
                    "타입 {}",
                    text.chars().take(60).collect::<String>()
                ));
            }
            _ => return Err("경계 타입이 아닙니다".into()),
        })
    }

    fn object(&self, name: &str, file: &str, depth: usize, way: &mut Way) -> Result<Shape, String> {
        let key = (file.to_string(), name.to_string());
        if !way.inside.insert(key.clone()) {
            return Err(format!("자기 자신을 담는 타입 {name}"));
        }
        let fields: &[ir::Field] = match self.item(file, name) {
            Some(Item::Interface(i)) if i.type_params.is_empty() && i.methods.is_empty() => {
                &i.fields
            }
            Some(Item::TypeAlias(a)) if a.type_params.is_empty() => match &a.ty {
                Type::Object { fields } => fields,
                _ => return Err(format!("객체 타입이 아닌 별칭 {name}")),
            },
            Some(Item::Class(_)) => {
                return Err(format!("클래스 {name}(인스턴스는 경계를 넘지 않습니다)"));
            }
            _ => return Err(format!("선언을 찾지 못한 타입 {name}")),
        };
        let module = self
            .modules
            .get(file)
            .ok_or_else(|| format!("{name}의 Rust 모듈이 없습니다"))?;
        let rust = self
            .structs
            .get(&(module.clone(), name.to_string()))
            .ok_or_else(|| format!("{name}의 Rust 구조체가 없습니다"))?;
        if rust.fields.len() != fields.len() {
            return Err(format!(
                "{name}의 Rust 구조체 필드가 TypeScript 속성과 다릅니다"
            ));
        }
        let mut out = Vec::with_capacity(fields.len());
        for (field, (rust_name, ts_name, rust_ty)) in fields.iter().zip(&rust.fields) {
            if &field.name != ts_name {
                return Err(format!(
                    "{name}의 Rust 구조체 필드가 TypeScript 속성과 다릅니다"
                ));
            }
            let mut shape = self.shape(&field.ty, depth + 1, way)?;
            if field.optional
                && !matches!(
                    shape,
                    Shape::Option {
                        none: NoneKind::Undefined,
                        ..
                    }
                )
            {
                if matches!(shape, Shape::Option { .. }) {
                    return Err(format!("{name}.{ts_name}: 선택 속성에 null까지"));
                }
                shape = Shape::Option {
                    inner: Box::new(shape),
                    none: NoneKind::Undefined,
                };
            }
            if !owned_matches(&shape, rust_ty, module) {
                return Err(format!(
                    "{name}.{ts_name}: Rust 필드 타입이 경계 모양과 다릅니다"
                ));
            }
            out.push(ShapeField {
                ts: ts_name.clone(),
                rust: rust_name.clone(),
                shape,
                optional: field.optional,
            });
        }
        way.inside.remove(&key);
        Ok(Shape::Object {
            ts: name.to_string(),
            rust: format!("{CORE_LIB}::{module}::{name}"),
            fields: out,
        })
    }

    /// The boundary of `function` (of `file`), whose core signature the
    /// rules wrote in `module` as `signature`.
    pub fn boundary(
        &self,
        function: &ir::Function,
        module: &str,
        signature: &str,
    ) -> Result<Boundary, String> {
        let before = self.read.get();
        let found = self.boundary_of(function, module, signature);
        if found.is_err() {
            self.read.set(before);
        }
        found
    }

    fn boundary_of(
        &self,
        function: &ir::Function,
        module: &str,
        signature: &str,
    ) -> Result<Boundary, String> {
        let parsed: syn::Signature = syn::parse_str(signature.trim_start_matches("pub "))
            .map_err(|e| format!("시그니처를 읽지 못했습니다: {e}"))?;
        let inputs: Vec<&syn::Type> = parsed
            .inputs
            .iter()
            .filter_map(|a| match a {
                syn::FnArg::Typed(t) => Some(t.ty.as_ref()),
                syn::FnArg::Receiver(_) => None,
            })
            .collect();
        if inputs.len() != function.params.len() || !parsed.generics.params.is_empty() {
            return Err("core 시그니처의 매개변수가 TypeScript와 다릅니다".into());
        }
        let mut params = Vec::with_capacity(inputs.len());
        for (p, ty) in function.params.iter().zip(inputs) {
            if p.rest {
                return Err(format!("...{} 매개변수", p.name));
            }
            if p.pattern.is_some() {
                return Err(format!("구조 분해 매개변수 {}", p.name));
            }
            let mut shape = self
                .shape_of(&p.ty)
                .map_err(|e| format!("매개변수 {}: {e}", p.name))?;
            if p.optional && !matches!(shape, Shape::Option { .. }) {
                shape = Shape::Option {
                    inner: Box::new(shape),
                    none: NoneKind::Undefined,
                };
            }
            let pass = param_pass(&shape, ty, module).ok_or_else(|| {
                format!(
                    "매개변수 {}: core 시그니처의 타입이 경계 모양({})과 다릅니다",
                    p.name,
                    shape.ts()
                )
            })?;
            params.push((p.name.clone(), shape, pass));
        }
        let (returns_ty, throws) = match &parsed.output {
            syn::ReturnType::Default => (None, false),
            syn::ReturnType::Type(_, ty) => match result_ok(ty) {
                Some(inner) => (Some(inner), true),
                None => (Some(ty.as_ref()), false),
            },
        };
        let returns = self
            .shape_of(&function.returns)
            .map_err(|e| format!("반환값: {e}"))?;
        let fits = match returns_ty {
            None => returns == Shape::Unit,
            Some(ty) => owned_matches(&returns, ty, module),
        };
        if !fits {
            return Err(format!(
                "반환값: core 시그니처의 타입이 경계 모양({})과 다릅니다",
                returns.ts()
            ));
        }
        Ok(Boundary {
            params,
            returns,
            throws,
        })
    }
}

/// `T` of `Result<T, Exception>`.
fn result_ok(ty: &syn::Type) -> Option<&syn::Type> {
    let (name, args) = path_of(ty)?;
    if name != "Result" || args.len() != 2 {
        return None;
    }
    let (err, _) = path_of(args[1])?;
    (err == "Exception").then_some(args[0])
}

/// The last segment's name and its type arguments.
fn path_of(ty: &syn::Type) -> Option<(String, Vec<&syn::Type>)> {
    let syn::Type::Path(p) = ty else { return None };
    if p.qself.is_some() {
        return None;
    }
    let last = p.path.segments.last()?;
    let args = match &last.arguments {
        syn::PathArguments::None => Vec::new(),
        syn::PathArguments::AngleBracketed(a) => a
            .args
            .iter()
            .map(|g| match g {
                syn::GenericArgument::Type(t) => Some(t),
                _ => None,
            })
            .collect::<Option<Vec<_>>>()?,
        syn::PathArguments::Parenthesized(_) => return None,
    };
    Some((last.ident.to_string(), args))
}

/// Whether a struct path names `rust` (`Match` in its own module,
/// `crate::m::Match` elsewhere).
fn names_struct(ty: &syn::Type, rust: &str, module: &str) -> bool {
    let syn::Type::Path(p) = ty else { return false };
    let segments: Vec<String> = p
        .path
        .segments
        .iter()
        .map(|s| s.ident.to_string())
        .collect();
    let Some((want_module, want_name)) = rust
        .strip_prefix(&format!("{CORE_LIB}::"))
        .and_then(|r| r.split_once("::"))
    else {
        return false;
    };
    match segments.as_slice() {
        [name] => name == want_name && module == want_module,
        [c, m, name] => c == "crate" && m == want_module && name == want_name,
        _ => false,
    }
}

/// Whether the owned Rust type `ty` (written in `module`) is `shape`'s.
fn owned_matches(shape: &Shape, ty: &syn::Type, module: &str) -> bool {
    if let Shape::Unit = shape {
        return matches!(ty, syn::Type::Tuple(t) if t.elems.is_empty());
    }
    if let Shape::Object { rust, .. } = shape {
        return names_struct(ty, rust, module);
    }
    let Some((name, args)) = path_of(ty) else {
        return false;
    };
    match shape {
        Shape::Number => name == "f64" && args.is_empty(),
        Shape::String => name == "String" && args.is_empty(),
        Shape::Boolean => name == "bool" && args.is_empty(),
        Shape::Option { inner, .. } => {
            name == "Option" && args.len() == 1 && owned_matches(inner, args[0], module)
        }
        Shape::Array { item } => {
            name == "Vec" && args.len() == 1 && owned_matches(item, args[0], module)
        }
        Shape::Map { key, value } => {
            let key_name = match key {
                MapKey::String => "String",
                MapKey::Number => "NumKey",
            };
            name == "IndexMap"
                && args.len() == 2
                && path_of(args[0]).is_some_and(|(k, a)| k == key_name && a.is_empty())
                && owned_matches(value, args[1], module)
        }
        Shape::Unit | Shape::Object { .. } => false,
    }
}

/// How the core takes a parameter of `shape` written as `ty`, or `None`
/// when they do not fit (`&mut`, an owned container).
fn param_pass(shape: &Shape, ty: &syn::Type, module: &str) -> Option<Pass> {
    let borrowed = |ty: &syn::Type| -> Option<syn::Type> {
        match ty {
            syn::Type::Reference(r) if r.mutability.is_none() => Some((*r.elem).clone()),
            _ => None,
        }
    };
    match shape {
        Shape::Number | Shape::Boolean => owned_matches(shape, ty, module).then_some(Pass::Value),
        Shape::String => {
            let inner = borrowed(ty)?;
            path_of(&inner)
                .is_some_and(|(n, a)| n == "str" && a.is_empty())
                .then_some(Pass::Ref)
        }
        Shape::Array { item } => {
            let inner = borrowed(ty)?;
            match inner {
                syn::Type::Slice(s) => owned_matches(item, &s.elem, module).then_some(Pass::Ref),
                _ => None,
            }
        }
        Shape::Map { .. } | Shape::Object { .. } => {
            let inner = borrowed(ty)?;
            owned_matches(shape, &inner, module).then_some(Pass::Ref)
        }
        Shape::Option { inner, .. } => {
            let (name, args) = path_of(ty)?;
            if name != "Option" || args.len() != 1 {
                return None;
            }
            match param_pass(inner, args[0], module)? {
                Pass::Value => Some(Pass::Value),
                Pass::Ref => Some(match inner.as_ref() {
                    Shape::String | Shape::Array { .. } => Pass::OptDeref,
                    _ => Pass::OptRef,
                }),
                Pass::OptDeref | Pass::OptRef => None,
            }
        }
        Shape::Unit => None,
    }
}

/// Whether a value of the observed `shape` (`partial_values.mjs`'s
/// `shape`) crosses as `expected`. An observed shape that says too little
/// (more than eight kinds of items) is taken to cross: only a value known
/// not to cross leaves a function out.
pub fn accepts(expected: &Shape, observed: &Value) -> bool {
    let tag = |s: &str| observed.as_str() == Some(s);
    let list = observed.as_array();
    let head = list.and_then(|l| l.first()).and_then(Value::as_str);
    let all = |items: &Value, shape: &Shape| -> bool {
        match items {
            Value::String(s) if s == "*" => true,
            Value::Array(items) => items.iter().all(|i| accepts(shape, i)),
            _ => false,
        }
    };
    match expected {
        Shape::Number => tag("number"),
        Shape::String => tag("string"),
        Shape::Boolean => tag("boolean"),
        Shape::Unit => tag("undefined"),
        Shape::Option { inner, none } => {
            tag(match none {
                NoneKind::Null => "null",
                NoneKind::Undefined => "undefined",
            }) || accepts(inner, observed)
        }
        Shape::Array { item } => {
            head == Some("array") && list.is_some_and(|l| l.len() == 2 && all(&l[1], item))
        }
        Shape::Map { key, value } => {
            let key_shape = match key {
                MapKey::String => Shape::String,
                MapKey::Number => Shape::Number,
            };
            head == Some("map")
                && list.is_some_and(|l| l.len() == 3 && all(&l[1], &key_shape) && all(&l[2], value))
        }
        Shape::Object { fields, .. } => {
            if head != Some("object") {
                return false;
            }
            let Some(given) = list.and_then(|l| l.get(1)).and_then(Value::as_array) else {
                return false;
            };
            let mut found: BTreeMap<&str, &Value> = BTreeMap::new();
            for pair in given {
                let (Some(k), Some(v)) = (pair.get(0).and_then(Value::as_str), pair.get(1)) else {
                    return false;
                };
                found.insert(k, v);
            }
            if found.keys().any(|k| !fields.iter().any(|f| f.ts == *k)) {
                return false;
            }
            fields.iter().all(|f| match found.get(f.ts.as_str()) {
                Some(v) => accepts(&f.shape, v),
                None => f.optional,
            })
        }
    }
}

/// An observed shape in words, for messages.
pub fn shape_text(observed: &Value) -> String {
    match observed {
        Value::String(s) => s.clone(),
        Value::Array(l) => match l.first().and_then(Value::as_str) {
            Some("array") => format!(
                "{}[]",
                l.get(1)
                    .and_then(Value::as_array)
                    .map(|items| items.iter().map(shape_text).collect::<Vec<_>>().join(" | "))
                    .unwrap_or_else(|| "?".into())
            ),
            Some("object") => "객체".into(),
            Some("map") => "Map".into(),
            Some("array-holes") => "구멍 있는 배열".into(),
            Some("other") => l.get(1).and_then(Value::as_str).unwrap_or("?").to_string(),
            _ => "?".into(),
        },
        _ => "?".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn shape_of(ty: &Type) -> Result<Shape, String> {
        let modules = BTreeMap::new();
        let structs = BTreeMap::new();
        let reader = Reader {
            items: BTreeMap::new(),
            modules: &modules,
            structs: &structs,
            read: Cell::new(0),
        };
        reader.shape_of(ty)
    }

    fn map(key: Type) -> Type {
        Type::Map {
            key: Box::new(key),
            value: Box::new(Type::Number),
        }
    }

    /// A Map crosses with string or number keys (`js::NumKey` in the
    /// core); a string map's plan reads and writes as before.
    #[test]
    fn maps_cross_with_string_and_number_keys() {
        assert_eq!(
            shape_of(&map(Type::String)),
            Ok(Shape::Map {
                key: MapKey::String,
                value: Box::new(Shape::Number)
            })
        );
        let numbers = shape_of(&map(Type::Number)).unwrap();
        assert_eq!(
            numbers,
            Shape::Map {
                key: MapKey::Number,
                value: Box::new(Shape::Number)
            }
        );
        assert_eq!(
            numbers.owned(),
            format!("indexmap::IndexMap<{CORE_LIB}::js::NumKey, f64>")
        );
        assert_eq!(numbers.ts(), "Map<number, number>");
        assert!(shape_of(&map(Type::Boolean)).is_err());
        let plain = serde_json::to_value(shape_of(&map(Type::String)).unwrap()).unwrap();
        assert_eq!(plain, json!({"kind": "map", "value": {"kind": "number"}}));
        let back: Shape = serde_json::from_value(plain).unwrap();
        assert_eq!(back, shape_of(&map(Type::String)).unwrap());
        let keyed = serde_json::to_value(&numbers).unwrap();
        assert_eq!(
            keyed,
            json!({"kind": "map", "key": "number", "value": {"kind": "number"}})
        );
        assert_eq!(serde_json::from_value::<Shape>(keyed).unwrap(), numbers);
    }

    /// Types with no boundary shape say which kind they are.
    #[test]
    fn other_types_do_not_cross() {
        for ty in [Type::Any, Type::Unknown, Type::Never, Type::Bigint] {
            assert!(shape_of(&ty).is_err(), "{ty:?}");
        }
        let nested = (0..=MAX_DEPTH + 1).fold(Type::Number, |t, _| Type::Array {
            element: Box::new(t),
        });
        assert!(shape_of(&nested).is_err());
    }

    /// The boundaries of the functions of a program of one file.
    fn boundaries_of(items: Vec<Value>) -> Vec<Result<Boundary, String>> {
        let program = json!({
            "schema_version": 2, "lang": "typescript", "frontend": "typescript",
            "modules": [{"file": "a.ts", "imports": [], "statements": [], "items": items}],
            "unsupported": []
        });
        let program = Program::from_json(&program.to_string()).unwrap();
        let skeleton = crate::skeleton::generate_partial(&program, "demo");
        let all = crate::partial::ts::suggest::boundaries(&program, &skeleton);
        all.into_values().map(|b| b.map(|(_, b)| b)).collect()
    }

    fn snippet(line: usize) -> Value {
        json!({"span": {"line": line, "column": 1, "end_line": line}, "source": "..."})
    }

    fn interface(name: &str, line: usize, fields: Vec<(String, Value)>) -> Value {
        let field =
            |(name, ty)| json!({"name": name, "ty": ty, "optional": false, "readonly": false});
        json!({"item": "interface", "name": name, "exported": true, "type_params": [],
            "fields": fields.into_iter().map(field).collect::<Vec<_>>(), "snippet": snippet(line)})
    }

    fn named(name: &str) -> Value {
        json!({"kind": "named", "name": name, "file": "a.ts", "args": []})
    }

    fn function(name: &str, line: usize, param: Value) -> Value {
        json!({"item": "function", "name": name, "exported": true, "type_params": [],
            "params": [{"name": "a", "ty": param, "optional": false, "rest": false, "default": null,
                "pattern": null, "mutated": false}],
            "returns": {"kind": "number"}, "generator": false, "is_async": false, "arrow": false,
            "throws": false, "snippet": snippet(line)})
    }

    /// Issue #170: a declared type has its fields at every place that names
    /// it, so interfaces that hold the next one in five fields take five
    /// times as many each, and 14 of them took all memory. The shape of one
    /// value has a limit, and all of a program together: held at both sides.
    #[test]
    fn a_shape_is_read_from_a_limited_number_of_types() {
        let number = || json!({"kind": "number"});
        let wide = |fields: usize| {
            let fields = (0..fields).map(|i| (format!("f{i}"), number())).collect();
            interface("Wide", 1, fields)
        };
        // The interface is a type itself.
        let found = |fields: usize| {
            boundaries_of(vec![wide(fields), function("f", 2, named("Wide"))]).remove(0)
        };
        let most = found(VALUE_PARTS - 1).unwrap();
        let Shape::Object { fields, .. } = &most.params[0].1 else {
            panic!("{most:?}");
        };
        assert_eq!(fields.len(), VALUE_PARTS - 1);
        assert_eq!(
            found(VALUE_PARTS),
            Err("경계를 넘을 수 없는 타입입니다: 매개변수 a: 안에 든 타입이 너무 많습니다(값 하나에 4096개까지)".into())
        );

        let mut levels: Vec<Value> = (0..14)
            .map(|i| {
                let next = |field| (String::from(field), named(&format!("T{}", i + 1)));
                interface(&format!("T{i}"), i + 1, ('a'..='e').map(next).collect())
            })
            .collect();
        levels.push(interface("T14", 15, vec![("v".into(), number())]));
        levels.push(function("f", 16, named("T0")));
        levels.push(function("g", 17, named("T13")));
        let found = boundaries_of(levels);
        assert!(found[0].as_ref().unwrap_err().contains("값 하나에"));
        assert!(found[1].is_ok(), "{:?}", found[1]);

        // The number each gives back is one more, so these take all of it.
        let count = PROGRAM_PARTS / VALUE_PARTS;
        let mut items = vec![wide(VALUE_PARTS - 2)];
        items.extend((0..=count).map(|i| function(&format!("f{i:03}"), i + 2, named("Wide"))));
        let found = boundaries_of(items);
        assert!(found[..count].iter().all(Result::is_ok));
        assert_eq!(
            found[count],
            Err("경계를 넘을 수 없는 타입입니다: 매개변수 a: 함수들이 주고받는 값에 든 타입이 너무 많습니다(모두 합쳐 524288개까지)".into())
        );

        // What a function that does not cross was read from is not kept, so
        // more of them than would fill the limit leave `plus` as it is
        // (review of PR #399): one whose first value is too large, and one
        // whose second is after a first that fits.
        let too_large = vec![wide(VALUE_PARTS), function("a", 2, named("Wide"))];
        let mut second = function("a", 2, named("Wide"));
        second["returns"] = json!({"kind": "set", "element": number()});
        for mut items in [too_large, vec![wide(VALUE_PARTS - 2), second]] {
            let one = items.pop().unwrap();
            items.extend((0..=count).map(|i| {
                let mut one = one.clone();
                one["name"] = format!("a{i:03}").into();
                one["snippet"] = snippet(i + 2);
                one
            }));
            items.push(function("plus", count + 3, number()));
            let found = boundaries_of(items);
            assert!(found[..=count].iter().all(Result::is_err));
            assert!(found[count + 1].is_ok(), "{:?}", found[count + 1]);
        }
    }

    /// An observed value crosses as its declared shape only.
    #[test]
    fn observed_shapes_cross_as_declared() {
        let map = Shape::Map {
            key: MapKey::String,
            value: Box::new(Shape::Number),
        };
        assert!(accepts(&map, &json!(["map", ["string"], ["number"]])));
        assert!(!accepts(&map, &json!(["map", ["number"], ["number"]])));
        let keyed = Shape::Map {
            key: MapKey::Number,
            value: Box::new(Shape::Number),
        };
        assert!(accepts(&keyed, &json!(["map", ["number"], ["number"]])));
        assert!(!accepts(&keyed, &json!(["map", ["string"], ["number"]])));
        assert!(!accepts(
            &keyed,
            &json!(["map", ["number", "string"], ["number"]])
        ));
        let nullable = Shape::Option {
            inner: Box::new(Shape::Number),
            none: NoneKind::Null,
        };
        assert!(accepts(&nullable, &json!("null")));
        assert!(!accepts(&nullable, &json!("undefined")));
        let numbers = Shape::Array {
            item: Box::new(Shape::Number),
        };
        assert!(accepts(&numbers, &json!(["array", ["number"]])));
        assert!(!accepts(&numbers, &json!(["array-holes"])));
    }
}
