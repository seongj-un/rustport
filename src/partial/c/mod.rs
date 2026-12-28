//! The C partial conversion (docs/partial.md "C"): the same judging, plan,
//! core crate and verdicts as Python and TypeScript, with C's tools. The
//! facts come from the C frontend's clang syntax trees ([`facts`]), the
//! profile from an instrumented build (`-finstrument-functions`), the bind
//! crate is a static library of `extern "C"` functions the rules write
//! ([`bind`]), and the linking code rewrites a copy of the sources: each
//! chosen function keeps its signature and calls Rust, the original body
//! stays beside it under another name ([`link`]).

pub mod bind;
pub mod compare;
pub mod convert;
pub mod facts;
pub mod link;
mod places;
pub mod profile;
pub mod shape;
pub mod suggest;
pub mod uses;

use std::collections::BTreeSet;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::error::Error;
use crate::fsutil;
use crate::partial::bind_py::CORE_LIB;
use crate::partial::{PLAN_FILE, rust_ident};
use crate::text::{escape_controls, show_path};

pub use shape::{CPass, CRet, CStruct, Scalar};

/// Version of a C `rustport-partial.json`.
pub const C_PLAN_SCHEMA_VERSION: u32 = 1;

/// Every name the linking code and the bind crate add starts with it; a
/// project that already uses such a name is refused.
pub const PREFIX: &str = "__rustport_";

/// What `convert --partial` decided for a C project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CPlan {
    pub schema_version: u32,
    /// `c`.
    pub lang: String,
    pub selected: Vec<String>,
    /// Every function the core crate holds, by id.
    pub bundle: Vec<String>,
    pub functions: Vec<CBoundFn>,
    /// The structs that cross by value, in dependency order.
    pub structs: Vec<CStruct>,
}

/// One chosen function: how the bind crate wraps it and the linking code
/// calls it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CBoundFn {
    /// `pack.c:rle_encode`.
    pub id: String,
    /// The `.c` file its definition is in (the id's module).
    pub file: String,
    pub name: String,
    /// The bind crate's export for it: `__rustport_f0`, ... in plan order.
    pub export: String,
    /// `partial_core::pack::rle_encode`.
    pub rust_path: String,
    /// A `static` definition: the linking code's function is `static` too.
    pub is_static: bool,
    pub params: Vec<CParam>,
    /// The return type as C spells it (`size_t`).
    pub c_returns: String,
    pub returns: CRet,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CParam {
    pub name: String,
    /// As C spells it (`const unsigned char *`).
    pub c_type: String,
    pub pass: CPass,
}

/// The bind crate's export for function `i`.
pub fn export_name(i: usize) -> String {
    format!("{PREFIX}f{i}")
}

/// The bind crate's export that only checks function `i`'s arguments.
pub fn check_name(i: usize) -> String {
    format!("{PREFIX}c{i}")
}

/// The name the original definition keeps beside the linking code.
pub fn original_name(name: &str) -> String {
    format!("{PREFIX}orig_{name}")
}

fn ident(s: &str) -> bool {
    !s.is_empty()
        && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        && !s.starts_with(|c: char| c.is_ascii_digit())
}

/// A C file of the project, relative to `src/`.
pub fn c_file(file: &str) -> bool {
    file.ends_with(".c")
        && !file.starts_with('/')
        && !file
            .split('/')
            .any(|part| part.is_empty() || part == "." || part == "..")
        && !file
            .chars()
            .any(|c| c.is_control() || matches!(c, '\\' | '"' | '\''))
}

/// A C type as the linking code writes it: words and `*` only (no
/// parentheses, brackets or anything that could end the declaration).
pub fn c_type_text(text: &str) -> bool {
    !text.trim().is_empty()
        && text.len() <= 200
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == ' ' || c == '*')
}

/// Whether a pointer type's target is `const` (`const T *`, `T const *`):
/// a word `const` before its last `*`.
pub fn const_target(text: &str) -> bool {
    text.rsplit_once('*').is_some_and(|(before, _)| {
        before
            .split(|c: char| c.is_whitespace() || c == '*')
            .any(|w| w == "const")
    })
}

/// Whether `rust` is a path into the core crate (`partial_core::m::Name`).
fn core_path(rust: &str) -> bool {
    rust.strip_prefix(&format!("{CORE_LIB}::"))
        .is_some_and(|rest| rest.split("::").count() == 2 && rest.split("::").all(rust_ident))
}

impl CPlan {
    /// The plan names only what the rules could have written: the bind
    /// crate and the linking code are made from it.
    pub fn validate(&self) -> Result<(), Error> {
        if self.lang != "c" || self.schema_version != C_PLAN_SCHEMA_VERSION {
            return Err(Error::usage(format!(
                "{PLAN_FILE}이 이 rustport가 쓰는 C 계획이 아닙니다(lang c, schema_version {C_PLAN_SCHEMA_VERSION})"
            )));
        }
        let bad = |what: &str, id: &str| {
            Err(Error::usage(format!(
                "{PLAN_FILE}의 {what} 항목이 규칙이 쓰는 모양이 아닙니다: {}",
                escape_controls(id)
            )))
        };
        for (i, s) in self.structs.iter().enumerate() {
            if !s.valid(i, &self.structs) {
                return bad("구조체", s.c_type.as_deref().unwrap_or(&s.rust_path));
            }
        }
        // A struct a function passes or returns is spelled, so the linking
        // code asserts its layout; a buffer the core writes is not `const`.
        let spelled = |index: usize| self.structs.get(index).is_some_and(|s| s.c_type.is_some());
        let selected: BTreeSet<&String> = self.selected.iter().collect();
        for (i, f) in self.functions.iter().enumerate() {
            let params_ok = f.params.iter().enumerate().all(|(at, p)| {
                ident(&p.name)
                    && !p.name.starts_with(PREFIX)
                    && c_type_text(&p.c_type)
                    && p.pass.valid(at, &f.params, &self.structs)
                    && match &p.pass {
                        CPass::Struct { index } | CPass::StructRef { index } => spelled(*index),
                        CPass::Slice { mutable: true, .. } | CPass::Ref { mutable: true, .. } => {
                            !const_target(&p.c_type)
                        }
                        _ => true,
                    }
            });
            let returns_ok = match &f.returns {
                CRet::Struct { index } => spelled(*index),
                _ => true,
            };
            let fits = ident(&f.name)
                && !f.name.starts_with(PREFIX)
                && c_file(&f.file)
                && f.id == format!("{}:{}", f.file, f.name)
                && f.export == export_name(i)
                && core_path(&f.rust_path)
                && c_type_text(&f.c_returns)
                && f.returns.valid(&self.structs)
                && returns_ok
                && params_ok
                && selected.contains(&f.id);
            if !fits {
                return bad("함수", &f.id);
            }
        }
        if self.functions.len() != self.selected.len() {
            return Err(Error::usage(format!(
                "{PLAN_FILE}의 함수 항목이 고른 함수와 다릅니다"
            )));
        }
        Ok(())
    }
}

/// Reads and checks a C `rustport-partial.json`.
pub fn read_plan(partial: &Path) -> Result<CPlan, Error> {
    let path = partial.join(PLAN_FILE);
    let bytes = fsutil::read_capped(&path, fsutil::MAX_TOML_BYTES).map_err(|e| {
        Error::usage(format!(
            "부분 변환 폴더에 {PLAN_FILE}이 없습니다: {}: {e}",
            show_path(&path)
        ))
    })?;
    let plan: CPlan = serde_json::from_slice(&bytes)
        .map_err(|e| Error::usage(format!("{PLAN_FILE}을 읽지 못했습니다: {e}")))?;
    plan.validate()?;
    Ok(plan)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn c_files_are_relative_and_plain() {
        for good in ["a.c", "lib/core.c"] {
            assert!(c_file(good), "{good}");
        }
        for bad in [
            "a.h", "/a.c", "../a.c", "a/../b.c", "a//b.c", "a\"b.c", "a\\b.c",
        ] {
            assert!(!c_file(bad), "{bad}");
        }
    }

    #[test]
    fn c_types_the_linking_code_writes_are_words_and_stars() {
        for good in [
            "const unsigned char *",
            "size_t",
            "struct block_stats",
            "int **",
        ] {
            assert!(c_type_text(good), "{good}");
        }
        for bad in ["int (*)(void)", "int[4]", "int; void x", "", "char /* */"] {
            assert!(!c_type_text(bad), "{bad}");
        }
    }
}
