//! The bind crate of a C partial conversion (docs/partial.md "C"): a
//! static library the rules write, the only crate with `unsafe`,
//! `extern "C"` and `#[unsafe(no_mangle)]`. Per chosen function `i` it
//! exports
//!
//! - `__rustport_c<i>(params...) -> int`: the checks alone, on the
//!   program's own pointers (the comparison asks it before copying);
//! - `__rustport_f<i>([out,] params...) -> int`: the checks, then the core
//!   function under `catch_unwind`, its value written to `out`.
//!
//! The status is 0 (a value), 1 (the core panicked), 2 (a null pointer
//! where items are), 3 (a length below 0, past the largest slice, or a
//! string without its NUL within 1 GiB), 4 (a pointer not aligned for its
//! type) or 5 (two pointers whose items overlap where one is written).
//! The checks run on the raw pointers before any reference is made, so a
//! refused call never touches the program's memory. A length of 0 is an
//! empty slice whatever the pointer.
//!
//! What the function writes through a pointer (`T *` + length, `T *`)
//! reaches the core as `&mut [MaybeUninit<T>]` / `&mut MaybeUninit<T>`,
//! over the program's own memory: it may be uninitialized (`malloc`),
//! which a `&mut [T]` may not hold, and the core can write it but not
//! read it. Nothing is copied, and the bytes the core does not write are
//! left as the program had them.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use crate::partial::c::shape::{CFieldTy, CPass, CRet, CStruct, Scalar};
use crate::partial::c::{CBoundFn, check_name, export_name};
use crate::text::escape_controls;

/// The bind crate's `Cargo.lock` (registry-free: std, the core and the
/// bind crate; kept as a template like the other bindings').
pub const CARGO_LOCK: &str = include_str!("bind/Cargo.lock");

/// The library `cargo build` makes.
pub const LIBRARY: &str = "librustport_bind.a";

/// What the static library needs from the system when the program links
/// it (`rustc --print native-static-libs` on x86_64 Linux).
pub const NATIVE_LIBS: &[&str] = &[
    "-lgcc_s",
    "-lutil",
    "-lrt",
    "-lpthread",
    "-lm",
    "-ldl",
    "-lc",
];

/// The statuses, as the linking code reads them.
pub const STATUSES: &[(i32, &str)] = &[
    (1, "panic"),
    (2, "null"),
    (3, "length"),
    (4, "align"),
    (5, "alias"),
];

/// The core crate's library name.
pub use crate::partial::bind_py::CORE_LIB;

/// `bind/Cargo.toml`.
pub fn cargo_toml() -> String {
    format!(
        "# Written by rustport (docs/partial.md); do not edit.\n[package]\nname = \"rustport_bind\"\nversion = \"0.1.0\"\nedition = \"2021\"\npublish = false\n\n[lib]\nname = \"rustport_bind\"\ncrate-type = [\"staticlib\"]\npath = \"src/lib.rs\"\n\n[dependencies]\n{CORE_LIB} = {{ path = \"../core\" }}\n\n# Arithmetic that overflows panics, as in the full conversion: the call\n# goes back to the original function, and the comparison counts it.\n[profile.release]\noverflow-checks = true\n\n[workspace]\n"
    )
}

/// Every file of the bind crate.
pub fn files(functions: &[CBoundFn], structs: &[CStruct]) -> BTreeMap<String, String> {
    BTreeMap::from([
        ("Cargo.toml".to_string(), cargo_toml()),
        ("Cargo.lock".to_string(), CARGO_LOCK.to_string()),
        ("src/lib.rs".to_string(), lib_rs(functions, structs)),
    ])
}

const HEAD: &str = r#"//! Written by rustport (docs/partial.md "C"); do not edit. The only crate
//! of the partial conversion with `unsafe`: it checks every pointer and
//! length the C program hands over before the core sees them.

#![allow(
    clippy::all,
    non_snake_case,
    non_camel_case_types,
    unused_unsafe,
    unused_variables,
    dead_code
)]

use std::mem::MaybeUninit;
use std::panic::{catch_unwind, AssertUnwindSafe};

const OK: i32 = 0;
const PANIC: i32 = 1;
const NULL: i32 = 2;
const LENGTH: i32 = 3;
const ALIGN: i32 = 4;
const ALIAS: i32 = 5;

/// The longest NUL-terminated string read.
const MAX_STRING: usize = 1 << 30;

static QUIET: std::sync::Once = std::sync::Once::new();

/// No panic message on stderr (the cases compare it): the status says it.
fn quiet() {
    QUIET.call_once(|| std::panic::set_hook(Box::new(|_| {})));
}

/// A length the C code passed, as a count of items.
fn count<N: TryInto<usize>>(n: N) -> Result<usize, i32> {
    n.try_into().map_err(|_| LENGTH)
}

/// The bytes `n` items at `p` take: (start, bytes), checked for null,
/// the largest slice and alignment. `n == 0` is always fine.
fn span<T>(p: *const T, n: usize) -> Result<(usize, usize), i32> {
    if n == 0 {
        return Ok((p as usize, 0));
    }
    if p.is_null() {
        return Err(NULL);
    }
    let size = std::mem::size_of::<T>().max(1);
    if n > isize::MAX as usize / size {
        return Err(LENGTH);
    }
    if (p as usize) % std::mem::align_of::<T>() != 0 {
        return Err(ALIGN);
    }
    if (p as usize).checked_add(n * size).is_none() {
        return Err(LENGTH);
    }
    Ok((p as usize, n * size))
}

/// The length of the NUL-terminated string at `p`.
///
/// # Safety
/// `p` is null or a string the C program passed: its bytes up to the NUL
/// are readable, as the original function would read them.
unsafe fn string(p: *const u8) -> Result<usize, i32> {
    if p.is_null() {
        return Err(NULL);
    }
    let mut n = 0;
    while n < MAX_STRING {
        if unsafe { *p.add(n) } == 0 {
            return Ok(n);
        }
        n += 1;
    }
    Err(LENGTH)
}

/// No written region overlaps another region.
fn apart(regions: &[(usize, usize, bool)]) -> Result<(), i32> {
    for (i, a) in regions.iter().enumerate() {
        for b in &regions[i + 1..] {
            if (a.2 || b.2)
                && a.1 > 0
                && b.1 > 0
                && a.0 < b.0.saturating_add(b.1)
                && b.0 < a.0.saturating_add(a.1)
            {
                return Err(ALIAS);
            }
        }
    }
    Ok(())
}

/// # Safety
/// [`span`] accepted `(p, n)`.
unsafe fn items<'a, T>(p: *const T, n: usize) -> &'a [T] {
    if n == 0 {
        &[]
    } else {
        unsafe { std::slice::from_raw_parts(p, n) }
    }
}

/// Items the function writes: the program's memory there may not be
/// initialized (`malloc`), so they are `MaybeUninit` (any bytes are
/// valid) and the core can only write them, never read them. Bytes it
/// does not write keep whatever the program had.
///
/// # Safety
/// [`span`] accepted `(p, n)` and [`apart`] the regions.
unsafe fn items_out<'a, T>(p: *mut T, n: usize) -> &'a mut [MaybeUninit<T>] {
    if n == 0 {
        &mut []
    } else {
        unsafe { std::slice::from_raw_parts_mut(p.cast::<MaybeUninit<T>>(), n) }
    }
}
"#;

/// One function's generated code.
struct Gen<'a> {
    f: &'a CBoundFn,
    index: usize,
}

/// The bind's Rust type of a C value.
fn c_rust(s: Scalar) -> &'static str {
    s.rust()
}

/// `expr` of C type `c` as the core's `core`.
fn to_core(expr: &str, c: Scalar, core: Scalar) -> String {
    if c == core {
        expr.to_string()
    } else {
        format!("({expr}) as {}", core.rust())
    }
}

impl Gen<'_> {
    fn struct_name(index: usize) -> String {
        format!("S{index}")
    }

    /// The `extern "C"` parameter list (without `out`).
    fn params(&self) -> Vec<String> {
        self.f
            .params
            .iter()
            .enumerate()
            .map(|(i, p)| {
                let ty = match &p.pass {
                    CPass::Value { c, .. } => c_rust(*c).to_string(),
                    CPass::Struct { index } => Self::struct_name(*index),
                    CPass::Slice { c, mutable, .. } | CPass::Ref { c, mutable, .. } => {
                        format!("*{} {}", if *mutable { "mut" } else { "const" }, c_rust(*c))
                    }
                    CPass::Str => "*const i8".to_string(),
                    CPass::StructRef { index } => format!("*const {}", Self::struct_name(*index)),
                };
                format!("a{i}: {ty}")
            })
            .collect()
    }

    fn args(&self) -> String {
        (0..self.f.params.len())
            .map(|i| format!("a{i}"))
            .collect::<Vec<_>>()
            .join(", ")
    }

    /// `check_<i>`: every pointer's checks and the regions, before any
    /// reference is made.
    fn check(&self, out: &mut String) {
        let _ = writeln!(
            out,
            "\n/// The checks of `{}`.\n///\n/// # Safety\n/// The arguments are the C program's.\nunsafe fn check_{}({}) -> Result<(), i32> {{",
            escape_controls(&self.f.id),
            self.index,
            self.params().join(", ")
        );
        let mut regions = Vec::new();
        for (i, p) in self.f.params.iter().enumerate() {
            match &p.pass {
                CPass::Slice {
                    c, len, mutable, ..
                } => {
                    let _ = writeln!(
                        out,
                        "    let r{i} = span(a{i} as *const {}, count(a{len})?)?;",
                        c.rust()
                    );
                    regions.push((i, *mutable));
                }
                CPass::Ref { c, mutable, .. } => {
                    let _ = writeln!(out, "    let r{i} = span(a{i} as *const {}, 1)?;", c.rust());
                    regions.push((i, *mutable));
                }
                CPass::StructRef { .. } => {
                    let _ = writeln!(out, "    let r{i} = span(a{i}, 1)?;");
                    regions.push((i, false));
                }
                CPass::Str => {
                    let _ = writeln!(
                        out,
                        "    let r{i} = (a{i} as usize, unsafe {{ string(a{i} as *const u8) }}? + 1);"
                    );
                    regions.push((i, false));
                }
                CPass::Value { .. } | CPass::Struct { .. } => {}
            }
        }
        let list: Vec<String> = regions
            .iter()
            .map(|(i, m)| format!("(r{i}.0, r{i}.1, {m})"))
            .collect();
        let _ = writeln!(out, "    apart(&[{}])\n}}", list.join(", "));
    }

    /// The core's argument for parameter `i`, made after the checks.
    fn core_arg(&self, i: usize, pass: &CPass, out: &mut String) -> String {
        match pass {
            CPass::Value { c, core } => to_core(&format!("a{i}"), *c, *core),
            CPass::Struct { index } => format!("to_core_{index}(a{i})"),
            CPass::Slice {
                core, len, mutable, ..
            } => {
                let n = format!("count(a{len}).unwrap_or(0)");
                if *mutable {
                    let _ = writeln!(
                        out,
                        "    let v{i} = unsafe {{ items_out(a{i} as *mut {}, {n}) }};",
                        core.rust()
                    );
                } else {
                    let _ = writeln!(
                        out,
                        "    let v{i} = unsafe {{ items(a{i} as *const {}, {n}) }};",
                        core.rust()
                    );
                }
                format!("v{i}")
            }
            CPass::Str => {
                let _ = writeln!(
                    out,
                    "    let v{i} = unsafe {{ items(a{i} as *const u8, string(a{i} as *const u8).unwrap_or(0)) }};"
                );
                format!("v{i}")
            }
            CPass::Ref { core, mutable, .. } => {
                if *mutable {
                    let _ = writeln!(
                        out,
                        "    let v{i} = unsafe {{ &mut *(a{i} as *mut MaybeUninit<{}>) }};",
                        core.rust()
                    );
                } else {
                    let _ = writeln!(
                        out,
                        "    let v{i} = unsafe {{ &*(a{i} as *const {}) }};",
                        core.rust()
                    );
                }
                format!("v{i}")
            }
            CPass::StructRef { index } => {
                let _ = writeln!(out, "    let v{i} = to_core_{index}(unsafe {{ *a{i} }});");
                format!("&v{i}")
            }
        }
    }

    fn function(&self, out: &mut String) {
        self.check(out);
        let params = self.params();
        let _ = writeln!(
            out,
            "\n/// `{}`: its checks alone.\n///\n/// # Safety\n/// The arguments are the C program's.\n#[unsafe(no_mangle)]\npub unsafe extern \"C\" fn {}({}) -> i32 {{\n    match unsafe {{ check_{}({}) }} {{\n        Ok(()) => OK,\n        Err(status) => status,\n    }}\n}}",
            escape_controls(&self.f.id),
            check_name(self.index),
            params.join(", "),
            self.index,
            self.args()
        );
        let out_ty = match &self.f.returns {
            CRet::Void => None,
            CRet::Value { c, .. } => Some(c_rust(*c).to_string()),
            CRet::Struct { index } => Some(Self::struct_name(*index)),
        };
        let mut all = Vec::new();
        if let Some(ty) = &out_ty {
            all.push(format!("out: *mut {ty}"));
        }
        all.extend(params);
        let _ = writeln!(
            out,
            "\n/// `{}` in Rust: the checks, then the core.\n///\n/// # Safety\n/// The arguments are the C program's; `out` is the linking code's.\n#[unsafe(no_mangle)]\npub unsafe extern \"C\" fn {}({}) -> i32 {{\n    quiet();",
            escape_controls(&self.f.id),
            export_name(self.index),
            all.join(", ")
        );
        if let Some(ty) = &out_ty {
            let _ = writeln!(
                out,
                "    if out.is_null() || (out as usize) % std::mem::align_of::<{ty}>() != 0 {{\n        return NULL;\n    }}"
            );
        }
        let _ = writeln!(
            out,
            "    if let Err(status) = unsafe {{ check_{}({}) }} {{\n        return status;\n    }}",
            self.index,
            self.args()
        );
        let mut args = Vec::new();
        for (i, p) in self.f.params.iter().enumerate() {
            args.push(self.core_arg(i, &p.pass, out));
        }
        let call = format!("{}({})", self.f.rust_path, args.join(", "));
        let write = match &self.f.returns {
            CRet::Void => "let _ = value;".to_string(),
            CRet::Value { c, core } => {
                format!("unsafe {{ out.write({}) }};", to_core("value", *core, *c))
            }
            CRet::Struct { index } => format!("unsafe {{ out.write(from_core_{index}(&value)) }};"),
        };
        let _ = writeln!(
            out,
            "    match catch_unwind(AssertUnwindSafe(move || {call})) {{\n        Ok(value) => {{\n            {write}\n            OK\n        }}\n        Err(_) => PANIC,\n    }}\n}}"
        );
    }
}

/// The `#[repr(C)]` mirror of struct `index` and its conversions.
fn mirror(index: usize, s: &CStruct, out: &mut String) {
    let name = Gen::struct_name(index);
    let _ = writeln!(
        out,
        "\n/// C `{}` as the compiler lays it out ({} bytes, aligned to {}).\n#[repr(C)]\n#[derive(Clone, Copy)]\npub struct {name} {{",
        escape_controls(s.c_type.as_deref().unwrap_or(&s.rust_path)),
        s.size,
        s.align
    );
    for (i, f) in s.fields.iter().enumerate() {
        let ty = match &f.ty {
            CFieldTy::Value { c, .. } => c.rust().to_string(),
            CFieldTy::Struct { index } => Gen::struct_name(*index),
        };
        let _ = writeln!(out, "    pub f{i}: {ty},");
    }
    out.push_str("}\n");
    let _ = write!(
        out,
        "\nconst _: () = assert!(\n    std::mem::size_of::<{name}>() == {} && std::mem::align_of::<{name}>() == {}",
        s.size, s.align
    );
    for (i, f) in s.fields.iter().enumerate() {
        let _ = write!(
            out,
            "\n        && std::mem::offset_of!({name}, f{i}) == {}",
            f.offset
        );
    }
    out.push_str("\n);\n");
    let fields_in: Vec<String> = s
        .fields
        .iter()
        .enumerate()
        .map(|(i, f)| {
            let value = match &f.ty {
                CFieldTy::Value { c, core } => to_core(&format!("c.f{i}"), *c, *core),
                CFieldTy::Struct { index } => format!("to_core_{index}(c.f{i})"),
            };
            format!("        {}: {value},", f.rust_name)
        })
        .collect();
    let fields_out: Vec<String> = s
        .fields
        .iter()
        .enumerate()
        .map(|(i, f)| {
            let value = match &f.ty {
                CFieldTy::Value { c, core } => to_core(&format!("v.{}", f.rust_name), *core, *c),
                CFieldTy::Struct { index } => format!("from_core_{index}(&v.{})", f.rust_name),
            };
            format!("        f{i}: {value},")
        })
        .collect();
    let _ = writeln!(
        out,
        "\nfn to_core_{index}(c: {name}) -> {path} {{\n    {path} {{\n{}\n    }}\n}}\n\nfn from_core_{index}(v: &{path}) -> {name} {{\n    {name} {{\n{}\n    }}\n}}",
        fields_in.join("\n"),
        fields_out.join("\n"),
        path = s.rust_path
    );
}

/// `src/lib.rs`.
pub fn lib_rs(functions: &[CBoundFn], structs: &[CStruct]) -> String {
    let mut out = String::from(HEAD);
    for (index, s) in structs.iter().enumerate() {
        mirror(index, s, &mut out);
    }
    for (index, f) in functions.iter().enumerate() {
        Gen { f, index }.function(&mut out);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cargo_toml_makes_a_static_library_with_overflow_checks() {
        let toml = cargo_toml();
        assert!(toml.contains("crate-type = [\"staticlib\"]"));
        assert!(toml.contains("overflow-checks = true"));
        assert!(!toml.contains("build ="));
    }

    /// Issue #146: rustc refuses a comment that turns the direction of its
    /// text, so a C file with such a name stopped the build of the crate.
    #[test]
    fn a_file_name_that_turns_its_line_is_escaped_in_the_comments() {
        let f = CBoundFn {
            id: "a\u{202e}b.c:run".into(),
            file: "a\u{202e}b.c".into(),
            name: "run".into(),
            export: export_name(0),
            rust_path: "partial_core::ab::run".into(),
            is_static: false,
            params: Vec::new(),
            c_returns: "void".into(),
            returns: CRet::Void,
        };
        let code = lib_rs(&[f], &[]);
        assert!(!code.contains('\u{202e}'), "{code}");
        for line in [
            "/// The checks of `a\\u{202e}b.c:run`.\n",
            "/// `a\\u{202e}b.c:run`: its checks alone.\n",
            "/// `a\\u{202e}b.c:run` in Rust: the checks, then the core.\n",
        ] {
            assert!(code.contains(line), "{line}{code}");
        }
    }
}
