//! What crosses the C boundary and how (docs/partial.md "C"): a function's
//! parameters and return, read from the C types the frontend gives and
//! the core signature the rules wrote, side by side.
//!
//! - A number or `bool` crosses as itself, in the C type's ABI width and
//!   sign (`char` is `i8` on x86_64 Linux; the core's `u8` gets its bits).
//! - A struct whose fields are numbers, `bool` or such structs crosses by
//!   value as a `#[repr(C)]` mirror whose layout rustport computes and the
//!   linking code checks against the compiler (`_Static_assert`).
//! - `const T *` + length is `&[T]`, `T *` + length `&mut [T]` (the
//!   program's own memory), `const char *` without a length a
//!   NUL-terminated string read as `&[u8]` without the NUL, a pointer to
//!   one number `&T` or `&mut T`, a `const` pointer to one such struct
//!   `&S`. What the rules wrote as `&mut` reaches a chosen function as
//!   `MaybeUninit` (`convert::uninit_outputs`): the program's memory may
//!   not be initialized, so the core only writes it.
//! - Everything else is left out of the candidates, with the reason:
//!   pointers to pointers, unions, function pointers, enums, a returned
//!   pointer (owned or not), a struct reached through a `T *`, arrays of
//!   structs or of `bool`.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::ir::{self, Item, Program, Type};
use crate::partial::bind_py::CORE_LIB;
use crate::partial::c::facts::CParamFacts;
use crate::partial::c::uses;
use crate::partial::rust_ident;

/// A C number or `bool` as the ABI passes it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Scalar {
    I8,
    U8,
    I16,
    U16,
    I32,
    U32,
    I64,
    U64,
    Isize,
    Usize,
    F32,
    F64,
    Bool,
}

impl Scalar {
    pub fn rust(self) -> &'static str {
        match self {
            Scalar::I8 => "i8",
            Scalar::U8 => "u8",
            Scalar::I16 => "i16",
            Scalar::U16 => "u16",
            Scalar::I32 => "i32",
            Scalar::U32 => "u32",
            Scalar::I64 => "i64",
            Scalar::U64 => "u64",
            Scalar::Isize => "isize",
            Scalar::Usize => "usize",
            Scalar::F32 => "f32",
            Scalar::F64 => "f64",
            Scalar::Bool => "bool",
        }
    }

    pub fn from_rust(name: &str) -> Option<Scalar> {
        [
            Scalar::I8,
            Scalar::U8,
            Scalar::I16,
            Scalar::U16,
            Scalar::I32,
            Scalar::U32,
            Scalar::I64,
            Scalar::U64,
            Scalar::Isize,
            Scalar::Usize,
            Scalar::F32,
            Scalar::F64,
            Scalar::Bool,
        ]
        .into_iter()
        .find(|s| s.rust() == name)
    }

    /// Bytes, which is also the alignment on x86_64.
    pub fn size(self) -> u64 {
        match self {
            Scalar::I8 | Scalar::U8 | Scalar::Bool => 1,
            Scalar::I16 | Scalar::U16 => 2,
            Scalar::I32 | Scalar::U32 | Scalar::F32 => 4,
            _ => 8,
        }
    }

    pub fn is_integer(self) -> bool {
        !matches!(self, Scalar::F32 | Scalar::F64 | Scalar::Bool)
    }

    pub fn signed(self) -> bool {
        matches!(
            self,
            Scalar::I8 | Scalar::I16 | Scalar::I32 | Scalar::I64 | Scalar::Isize
        )
    }

    /// Whether a C value of this type may become a core value of `core`:
    /// the same type, or a byte read with the other sign (`char`).
    pub fn converts_to(self, core: Scalar) -> bool {
        self == core
            || matches!(
                (self, core),
                (Scalar::I8, Scalar::U8) | (Scalar::U8, Scalar::I8)
            )
    }
}

/// How one parameter crosses.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum CPass {
    /// A number or `bool` by value.
    Value { c: Scalar, core: Scalar },
    /// A struct by value (index into the plan's structs).
    Struct { index: usize },
    /// A pointer and the length that follows it (parameter `len`).
    Slice {
        c: Scalar,
        core: Scalar,
        len: usize,
        mutable: bool,
    },
    /// A NUL-terminated string, read-only, without its NUL.
    Str,
    /// A pointer to one number.
    Ref {
        c: Scalar,
        core: Scalar,
        mutable: bool,
    },
    /// A `const` pointer to one struct.
    StructRef { index: usize },
}

impl CPass {
    /// The shape names what the rules could write: a slice's length is the
    /// next parameter and an integer; struct indexes exist.
    pub fn valid(
        &self,
        at: usize,
        params: &[crate::partial::c::CParam],
        structs: &[CStruct],
    ) -> bool {
        match self {
            CPass::Value { c, core } => c.converts_to(*core),
            CPass::Struct { index } | CPass::StructRef { index } => *index < structs.len(),
            CPass::Slice { c, core, len, .. } => {
                *len == at + 1
                    && c.converts_to(*core)
                    && *c != Scalar::Bool
                    && matches!(
                        params.get(*len).map(|p| &p.pass),
                        Some(CPass::Value { c, .. }) if c.is_integer()
                    )
            }
            CPass::Str => true,
            CPass::Ref { c, core, .. } => c.converts_to(*core) && *c != Scalar::Bool,
        }
    }
}

/// How the return crosses.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum CRet {
    Void,
    Value { c: Scalar, core: Scalar },
    Struct { index: usize },
}

impl CRet {
    pub fn valid(&self, structs: &[CStruct]) -> bool {
        match self {
            CRet::Void => true,
            CRet::Value { c, core } => c.converts_to(*core),
            CRet::Struct { index } => *index < structs.len(),
        }
    }
}

/// A struct that crosses by value, with the layout rustport computed for
/// x86_64 (the linking code asserts it against the compiler).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CStruct {
    /// How C spells it where a function passes or returns it (`struct
    /// block_stats`, a typedef name); None for a struct only another
    /// struct holds. The linking code asserts the layout of spelled ones.
    pub c_type: Option<String>,
    /// `partial_core::pack::BlockStats`.
    pub rust_path: String,
    pub fields: Vec<CField>,
    pub size: u64,
    pub align: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CField {
    pub c_name: String,
    /// The core struct's field.
    pub rust_name: String,
    pub ty: CFieldTy,
    pub offset: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum CFieldTy {
    Value { c: Scalar, core: Scalar },
    Struct { index: usize },
}

fn ident(s: &str) -> bool {
    !s.is_empty()
        && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        && !s.starts_with(|c: char| c.is_ascii_digit())
}

impl CStruct {
    /// Its fields name what the rules write, nested structs come before
    /// it, and the layout is the one [`layout`] computes.
    pub fn valid(&self, at: usize, structs: &[CStruct]) -> bool {
        let fields_ok = !self.fields.is_empty()
            && self.fields.iter().all(|f| {
                ident(&f.c_name)
                    && rust_ident(&f.rust_name)
                    && match &f.ty {
                        CFieldTy::Value { c, core } => c.converts_to(*core),
                        CFieldTy::Struct { index } => *index < at,
                    }
            });
        let path_ok = self
            .rust_path
            .strip_prefix(&format!("{CORE_LIB}::"))
            .is_some_and(|rest| rest.split("::").count() == 2 && rest.split("::").all(rust_ident));
        fields_ok
            && path_ok
            && self
                .c_type
                .as_deref()
                .is_none_or(crate::partial::c::c_type_text)
            && layout(
                &self.fields.iter().map(|f| f.ty.clone()).collect::<Vec<_>>(),
                &structs[..at],
            )
            .is_some_and(|(offsets, size, align)| {
                size == self.size
                    && align == self.align
                    && offsets
                        .iter()
                        .zip(&self.fields)
                        .all(|(o, f)| *o == f.offset)
            })
    }
}

/// A struct type as C spells it where it is passed (`const struct s *`
/// gives `struct s`): without qualifiers and the pointer.
pub fn struct_spelling(text: &str) -> String {
    text.split(|c: char| c.is_whitespace() || c == '*')
        .filter(|w| !w.is_empty() && !matches!(*w, "const" | "volatile" | "restrict"))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Adds a function's structs (`local`, as [`Reader::boundary`] made them)
/// to the plan's (`global`, one per core struct) and gives each local
/// index its global one.
pub fn merge_structs(global: &mut Vec<CStruct>, local: &[CStruct]) -> Vec<usize> {
    let mut map = Vec::with_capacity(local.len());
    for s in local {
        let mut s = s.clone();
        for f in &mut s.fields {
            if let CFieldTy::Struct { index } = &mut f.ty {
                *index = map[*index];
            }
        }
        let at = match global.iter().position(|g| g.rust_path == s.rust_path) {
            Some(at) => {
                if global[at].c_type.is_none() {
                    global[at].c_type = s.c_type;
                }
                at
            }
            None => {
                global.push(s);
                global.len() - 1
            }
        };
        map.push(at);
    }
    map
}

impl Boundary {
    /// Its structs merged into `global`, its indexes moved to theirs.
    pub fn merged(mut self, global: &mut Vec<CStruct>) -> Boundary {
        let map = merge_structs(global, &self.structs);
        for (_, pass) in &mut self.params {
            if let CPass::Struct { index } | CPass::StructRef { index } = pass {
                *index = map[*index];
            }
        }
        if let CRet::Struct { index } = &mut self.returns {
            *index = map[*index];
        }
        self.structs.clear();
        self
    }
}

/// The x86_64 System V layout of fields in order: each at the next offset
/// its alignment allows, the size rounded up to the largest alignment.
pub fn layout(fields: &[CFieldTy], structs: &[CStruct]) -> Option<(Vec<u64>, u64, u64)> {
    let mut offset = 0u64;
    let mut align = 1u64;
    let mut offsets = Vec::with_capacity(fields.len());
    for f in fields {
        let (size, a) = match f {
            CFieldTy::Value { c, .. } => (c.size(), c.size()),
            CFieldTy::Struct { index } => {
                let s = structs.get(*index)?;
                (s.size, s.align)
            }
        };
        offset = offset.div_ceil(a) * a;
        offsets.push(offset);
        offset = offset.checked_add(size)?;
        align = align.max(a);
    }
    Some((offsets, offset.div_ceil(align) * align, align))
}

/// The ABI type of a C number or `bool` (`char` is signed on x86_64).
pub fn scalar_of(ty: &Type) -> Option<Scalar> {
    match ty {
        Type::CInt { bits, signed, name } => Some(match (bits, name.as_str()) {
            (_, "size_t" | "uintptr_t") => Scalar::Usize,
            (_, "ssize_t" | "ptrdiff_t" | "intptr_t") => Scalar::Isize,
            (8, "char" | "signed char") => Scalar::I8,
            (8, _) => {
                if *signed {
                    Scalar::I8
                } else {
                    Scalar::U8
                }
            }
            (16, _) => {
                if *signed {
                    Scalar::I16
                } else {
                    Scalar::U16
                }
            }
            (32, _) => {
                if *signed {
                    Scalar::I32
                } else {
                    Scalar::U32
                }
            }
            (64, _) => {
                if *signed {
                    Scalar::I64
                } else {
                    Scalar::U64
                }
            }
            _ => return None,
        }),
        Type::CFloat { bits: 32 } => Some(Scalar::F32),
        Type::CFloat { bits: 64 } => Some(Scalar::F64),
        Type::Boolean => Some(Scalar::Bool),
        _ => None,
    }
}

/// A function's boundary, or why it has none.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Boundary {
    pub params: Vec<(String, CPass)>,
    pub returns: CRet,
    /// The structs it names, made with [`Structs`].
    pub structs: Vec<CStruct>,
}

/// The core's types, by parsing the rules' signature.
fn signature_types(signature: &str) -> Option<(Vec<String>, Option<String>)> {
    let item: syn::ItemFn = syn::parse_str(&format!("{signature} {{}}")).ok()?;
    let squash = |t: &syn::Type| {
        quote::quote!(#t)
            .to_string()
            .chars()
            .filter(|c| !c.is_whitespace())
            .collect::<String>()
    };
    let mut params = Vec::new();
    for input in &item.sig.inputs {
        match input {
            syn::FnArg::Typed(t) => params.push(squash(&t.ty)),
            syn::FnArg::Receiver(_) => return None,
        }
    }
    let ret = match &item.sig.output {
        syn::ReturnType::Default => None,
        syn::ReturnType::Type(_, t) => Some(squash(t)),
    };
    Some((params, ret))
}

/// A struct's fields: (name, type without spaces), in order.
pub type FieldList = Vec<(String, String)>;

/// The structs a rendered core crate declares: Rust name to (module,
/// fields).
pub fn core_structs(
    files: &BTreeMap<String, String>,
) -> BTreeMap<String, Vec<(String, FieldList)>> {
    let mut out: BTreeMap<String, Vec<(String, FieldList)>> = BTreeMap::new();
    for (path, text) in files {
        let Some(module) = path
            .strip_prefix("src/")
            .and_then(|p| p.strip_suffix(".rs"))
            .filter(|m| !m.contains('/') && *m != "lib" && *m != "main")
        else {
            continue;
        };
        let Ok(file) = syn::parse_file(text) else {
            continue;
        };
        for item in &file.items {
            if let syn::Item::Struct(s) = item
                && let syn::Fields::Named(named) = &s.fields
            {
                let fields = named
                    .named
                    .iter()
                    .filter_map(|f| {
                        let ty = &f.ty;
                        let ty: String = quote::quote!(#ty)
                            .to_string()
                            .chars()
                            .filter(|c| !c.is_whitespace())
                            .collect();
                        f.ident.as_ref().map(|i| (i.to_string(), ty))
                    })
                    .collect();
                out.entry(s.ident.to_string())
                    .or_default()
                    .push((module.to_string(), fields));
            }
        }
    }
    out
}

/// Reads one function's boundary: the program (its C types and structs),
/// the facts' C spellings, the rules' signature and module, and the core
/// crate's structs.
pub struct Reader<'a> {
    pub program: &'a Program,
    pub core_structs: &'a BTreeMap<String, Vec<(String, FieldList)>>,
}

/// What the body shows about a pointer parameter ([`crate::partial::c::uses`]).
struct PointerUse<'a> {
    /// The next parameter is an integer named like a length.
    next_is_len: bool,
    /// The body uses it as this pointer's length.
    length: bool,
    /// The body's own evidence shows it, which fixes its unit (not only a
    /// project function the pair is handed to).
    in_items: bool,
    next_name: &'a str,
    /// The body reads the pointer as a NUL-terminated string.
    string: bool,
}

/// Why the parameter after a pointer is not taken as its length.
fn unproven_length(next: &str) -> String {
    format!(
        "다음 매개변수 {next}을 본문이 이 포인터의 길이로 쓰는지 확인하지 못했습니다(받는 모양: 원소를 검사하지 않는 반복 조건의 첨자 상한 i < n, n이나 n - 1에서 0까지 하나씩 내려가는 첨자, 끝 포인터 p + n, n을 하나씩 줄이며 포인터를 한 번씩 넘기는 반복, memcpy·memset 류의 크기, 길이를 받는 프로젝트 함수에 함께 넘김). 이름만으로는 단위(비트, 바이트, 횟수)를 알 수 없고, 버퍼보다 긴 슬라이스는 그 끝을 넘어 읽고 씁니다"
    )
}

/// A name that may count bytes (`nbytes`, `size`, `buf_size`): after a
/// pointer to wider items its unit is not clear from the name.
fn byte_unit(next: &str) -> bool {
    let name = next.to_ascii_lowercase();
    name.contains("byte") || name.contains("size")
}

/// A pointer spelled `char` (not `unsigned char`, `uint8_t`, `int8_t` or
/// `signed char`): only it may be a string.
fn plain_char(c_type: &str) -> bool {
    uses::pointee(c_type) == "char"
}

impl Reader<'_> {
    /// `f` (its IR), `c_params`: each parameter's C spelling and uses and
    /// `c_return` the return's, from the facts; `signature`: the rules'
    /// Rust signature; `rust_module`: the core module the function is in.
    pub fn boundary(
        &self,
        f: &ir::Function,
        c_params: &[CParamFacts],
        c_return: &str,
        signature: &str,
        rust_module: &str,
    ) -> Result<Boundary, String> {
        let (rust_params, rust_ret) =
            signature_types(signature).ok_or("규칙의 시그니처를 읽지 못했습니다")?;
        if rust_params.len() != f.params.len() || c_params.len() != f.params.len() {
            return Err("규칙의 시그니처와 C 매개변수의 수가 다릅니다".into());
        }
        let mut structs: Vec<CStruct> = Vec::new();
        let mut params = Vec::new();
        for (i, (p, rust)) in f.params.iter().zip(&rust_params).enumerate() {
            let next = f.params.get(i + 1);
            let next_is_len = next
                .is_some_and(|n| matches!(n.ty, Type::CInt { .. }) && ir::is_length_name(&n.name))
                && !p.deref_only;
            let uses = PointerUse {
                next_is_len,
                length: c_params[i].length,
                in_items: c_params[i].length_in_items,
                next_name: next.map_or("", |n| n.name.as_str()),
                string: c_params[i].string,
            };
            let pass = self
                .param(
                    &p.ty,
                    rust,
                    &uses,
                    rust_module,
                    &c_params[i].c_type,
                    &mut structs,
                )
                .map_err(|why| format!("매개변수 {}: {why}", p.name))?;
            // A slice's length is the next parameter, an integer.
            let pass = match pass {
                CPass::Slice {
                    c, core, mutable, ..
                } => CPass::Slice {
                    c,
                    core,
                    len: i + 1,
                    mutable,
                },
                other => other,
            };
            if let CPass::Slice { len, .. } = &pass
                && !matches!(
                    f.params.get(*len).and_then(|n| scalar_of(&n.ty)),
                    Some(s) if s.is_integer()
                )
            {
                return Err(format!("매개변수 {}: 길이가 정수가 아닙니다", p.name));
            }
            params.push((p.name.clone(), pass));
        }
        let returns = match (&f.returns, rust_ret.as_deref()) {
            (Type::Void, None) => CRet::Void,
            (ty, Some(rust)) => match (scalar_of(ty), Scalar::from_rust(rust)) {
                (Some(c), Some(core)) if c.converts_to(core) => CRet::Value { c, core },
                _ => match self.struct_of(ty, rust, rust_module, Some(c_return), &mut structs)? {
                    Some(index) => CRet::Struct { index },
                    None => return Err(format!("돌려주는 타입 {rust}이 경계를 넘지 못합니다")),
                },
            },
            _ => return Err("돌려주는 타입이 규칙의 시그니처와 다릅니다".into()),
        };
        Ok(Boundary {
            params,
            returns,
            structs,
        })
    }

    fn param(
        &self,
        ty: &Type,
        rust: &str,
        uses: &PointerUse,
        rust_module: &str,
        c_type: &str,
        structs: &mut Vec<CStruct>,
    ) -> Result<CPass, String> {
        // A slice's length must be one by the body, in items. Only a length
        // learned from a callee leaves the unit to the name.
        let length = |c: Scalar| -> Result<(), String> {
            if !uses.length {
                return Err(unproven_length(uses.next_name));
            }
            if !uses.in_items && c.size() > 1 && byte_unit(uses.next_name) {
                return Err(format!(
                    "원소가 {}바이트인 포인터 뒤의 {}은 바이트 수일 수 있어 원소 수와 단위가 다를 수 있습니다",
                    c.size(),
                    uses.next_name
                ));
            }
            Ok(())
        };
        if let (Some(c), Some(core)) = (scalar_of(ty), Scalar::from_rust(rust)) {
            return if c.converts_to(core) {
                Ok(CPass::Value { c, core })
            } else {
                Err(format!("C 타입과 core 타입 {rust}이 맞지 않습니다"))
            };
        }
        if let Type::CPointer {
            target,
            const_target,
        } = ty
        {
            let inner = |prefix: &str| -> Option<&str> { rust.strip_prefix(prefix) };
            if let Some(elem) = inner("&[").and_then(|r| r.strip_suffix(']')) {
                let c = scalar_of(target).ok_or("숫자가 아닌 배열(구조체 배열 등)")?;
                let core = Scalar::from_rust(elem).ok_or("숫자가 아닌 배열")?;
                if c == Scalar::Bool {
                    return Err("bool 배열(C의 바이트가 0·1이 아닐 수 있음)".into());
                }
                if !c.converts_to(core) || !*const_target {
                    return Err("배열의 타입이 맞지 않습니다".into());
                }
                return if uses.next_is_len {
                    length(c)?;
                    Ok(CPass::Slice {
                        c,
                        core,
                        len: 0,
                        mutable: false,
                    })
                } else if c.size() == 1 && plain_char(c_type) && uses.string {
                    Ok(CPass::Str)
                } else if c.size() == 1 {
                    Err("길이 매개변수가 없는 바이트 포인터입니다. unsigned char·uint8_t·int8_t·signed char 포인터와, 문자열로 쓴다는 근거(그 포인터의 원소 검사만으로 NUL에서 끝나는 반복 조건, strlen·strcmp 류에 넘김)가 없는 char 포인터는 버퍼 끝을 알 수 없어 넘기지 않습니다".into())
                } else {
                    Err("길이 매개변수가 뒤따르지 않는 배열".into())
                };
            }
            if let Some(elem) = inner("&mut[").and_then(|r| r.strip_suffix(']')) {
                let c = scalar_of(target).ok_or("숫자가 아닌 배열(구조체 배열 등)")?;
                let core = Scalar::from_rust(elem).ok_or("숫자가 아닌 배열")?;
                if c == Scalar::Bool {
                    return Err("bool 배열(C의 바이트가 0·1이 아닐 수 있음)".into());
                }
                if !c.converts_to(core) || !uses.next_is_len {
                    return Err("배열의 타입이나 길이가 맞지 않습니다".into());
                }
                length(c)?;
                return Ok(CPass::Slice {
                    c,
                    core,
                    len: 0,
                    mutable: true,
                });
            }
            if let Some(elem) = inner("&mut") {
                let c = scalar_of(target).ok_or("구조체나 다른 값을 바꾸는 포인터")?;
                let core = Scalar::from_rust(elem).ok_or("숫자가 아닌 값을 바꾸는 포인터")?;
                if !c.converts_to(core) || c == Scalar::Bool {
                    return Err("가리키는 타입이 맞지 않습니다".into());
                }
                return Ok(CPass::Ref {
                    c,
                    core,
                    mutable: true,
                });
            }
            if let Some(elem) = inner("&") {
                if let (Some(c), Some(core)) = (scalar_of(target), Scalar::from_rust(elem)) {
                    if !c.converts_to(core) || c == Scalar::Bool {
                        return Err("가리키는 타입이 맞지 않습니다".into());
                    }
                    return Ok(CPass::Ref {
                        c,
                        core,
                        mutable: false,
                    });
                }
                if *const_target
                    && let Some(index) =
                        self.struct_of(target, elem, rust_module, Some(c_type), structs)?
                {
                    return Ok(CPass::StructRef { index });
                }
            }
            return Err(
                "이 포인터는 경계를 넘지 못합니다(포인터의 포인터, void, 함수 포인터, FILE 등)"
                    .into(),
            );
        }
        match self.struct_of(ty, rust, rust_module, Some(c_type), structs)? {
            Some(index) => Ok(CPass::Struct { index }),
            None => Err(format!(
                "타입 {rust}은 경계를 넘지 못합니다(enum, 공용체, 배열 등)"
            )),
        }
    }

    /// The index of `ty` (a C struct the rules declared as `rust`) in
    /// `structs`, adding it and the structs its fields hold; None when it
    /// is no such struct.
    fn struct_of(
        &self,
        ty: &Type,
        rust: &str,
        rust_module: &str,
        spelled: Option<&str>,
        structs: &mut Vec<CStruct>,
    ) -> Result<Option<usize>, String> {
        let spelled = spelled.map(struct_spelling);
        self.struct_in(ty, rust, rust_module, spelled, structs, 0)
    }

    fn struct_in(
        &self,
        ty: &Type,
        rust: &str,
        rust_module: &str,
        spelled: Option<String>,
        structs: &mut Vec<CStruct>,
        depth: usize,
    ) -> Result<Option<usize>, String> {
        if depth > 8 {
            return Err("구조체가 너무 깊이 겹쳐 있습니다".into());
        }
        let Type::Named { name, file, .. } = ty else {
            return Ok(None);
        };
        let Some(Item::Interface(s)) = self
            .program
            .module(file)
            .and_then(|m| m.items.iter().find(|i| i.name() == name))
        else {
            return Ok(None);
        };
        let rust = rust.rsplit("::").next().unwrap_or(rust);
        let found = self
            .core_structs
            .get(rust)
            .ok_or_else(|| format!("core에 구조체 {rust}이 없습니다"))?;
        let (module, rust_fields) = found
            .iter()
            .find(|(m, _)| m == rust_module)
            .or_else(|| (found.len() == 1).then(|| &found[0]))
            .ok_or_else(|| format!("core에 구조체 {rust}이 여러 모듈에 있습니다"))?;
        if rust_fields.len() != s.fields.len() {
            return Err(format!("core 구조체 {rust}의 필드 수가 C와 다릅니다"));
        }
        let rust_path = format!("{CORE_LIB}::{module}::{rust}");
        if let Some(at) = structs.iter().position(|x| x.rust_path == rust_path) {
            if structs[at].c_type.is_none() {
                structs[at].c_type = spelled;
            }
            return Ok(Some(at));
        }
        let mut fields = Vec::new();
        for (f, (rust_name, rust_ty)) in s.fields.iter().zip(rust_fields) {
            let fty = match scalar_of(&f.ty) {
                Some(c) => {
                    let core = Scalar::from_rust(rust_ty)
                        .filter(|core| c.converts_to(*core))
                        .ok_or_else(|| {
                            format!(
                                "구조체 {}의 필드 {}: core 타입 {rust_ty}이 맞지 않습니다",
                                s.name, f.name
                            )
                        })?;
                    CFieldTy::Value { c, core }
                }
                None => match &f.ty {
                    Type::Named { .. } => {
                        match self.struct_in(&f.ty, rust_ty, module, None, structs, depth + 1)? {
                            Some(index) => CFieldTy::Struct { index },
                            None => {
                                return Err(format!(
                                    "구조체 {}의 필드 {}: 숫자나 구조체가 아닙니다",
                                    s.name, f.name
                                ));
                            }
                        }
                    }
                    _ => {
                        return Err(format!(
                            "구조체 {}의 필드 {}: 숫자나 구조체가 아닙니다(배열, 포인터 등)",
                            s.name, f.name
                        ));
                    }
                },
            };
            fields.push((f.name.clone(), rust_name.clone(), fty));
        }
        let types: Vec<CFieldTy> = fields.iter().map(|(_, _, t)| t.clone()).collect();
        let (offsets, size, align) =
            layout(&types, structs).ok_or("구조체 배치를 계산하지 못했습니다")?;
        structs.push(CStruct {
            c_type: spelled,
            rust_path,
            fields: fields
                .into_iter()
                .zip(offsets)
                .map(|((c_name, rust_name, ty), offset)| CField {
                    c_name,
                    rust_name,
                    ty,
                    offset,
                })
                .collect(),
            size,
            align,
        });
        Ok(Some(structs.len() - 1))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layouts_follow_the_x86_64_rules() {
        let v = |c| CFieldTy::Value { c, core: c };
        let (offsets, size, align) =
            layout(&[v(Scalar::U8), v(Scalar::I32), v(Scalar::U8)], &[]).unwrap();
        assert_eq!((offsets, size, align), (vec![0, 4, 8], 12, 4));
        let (offsets, size, align) = layout(
            &[
                v(Scalar::U32),
                v(Scalar::U32),
                v(Scalar::U32),
                v(Scalar::U32),
            ],
            &[],
        )
        .unwrap();
        assert_eq!((offsets, size, align), (vec![0, 4, 8, 12], 16, 4));
        let (offsets, size, _) = layout(&[v(Scalar::Bool), v(Scalar::F64)], &[]).unwrap();
        assert_eq!((offsets, size), (vec![0, 8], 16));
    }

    #[test]
    fn signatures_read_back_as_types() {
        let (params, ret) = signature_types(
            "pub fn rle_encode(mut src: &[u8], mut src_len: usize, mut dst: &mut [u8], mut dst_size: usize) -> usize",
        )
        .unwrap();
        assert_eq!(params, ["&[u8]", "usize", "&mut[u8]", "usize"]);
        assert_eq!(ret.as_deref(), Some("usize"));
    }

    #[test]
    fn a_char_is_a_signed_byte_that_becomes_the_cores_u8() {
        let char_ty = Type::CInt {
            bits: 8,
            signed: false,
            name: "char".into(),
        };
        assert_eq!(scalar_of(&char_ty), Some(Scalar::I8));
        assert!(Scalar::I8.converts_to(Scalar::U8));
        assert!(!Scalar::I32.converts_to(Scalar::U32));
        assert!(!Scalar::Bool.converts_to(Scalar::U8));
    }
}
