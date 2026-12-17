//! The TypeScript partial conversion (docs/partial.md "TypeScript"): the
//! same judging, plan, core crate and verdicts as Python, with Node's
//! tools: the facts from `frontends/ts/partial_facts.mjs`, the profile
//! from `node --cpu-prof`, the linking code from `partial_link.mjs`, a
//! napi-rs addon for the bind crate ([`bind`]) and the boundary's shapes
//! read from the program's TypeScript types ([`shape`]).

pub mod bind;
pub mod compare;
pub mod convert;
pub mod shape;
pub mod suggest;

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::error::Error;
use crate::frontend;
use crate::fsutil;
use crate::partial::bind_py::CORE_LIB;
use crate::partial::{Facts, PLAN_FILE};
use crate::text::{escape_controls, show_path};

use shape::{Pass, Shape};

/// Version of a TypeScript `rustport-partial.json`.
pub const TS_PLAN_SCHEMA_VERSION: u32 = 1;

/// What `partial_facts.mjs` says about a project: the facts in the shape
/// Python's script writes them, Node's version and where V8 places each
/// function.
#[derive(Debug, Clone, Deserialize)]
pub struct TsFacts {
    pub facts: Facts,
    pub node: String,
    pub positions: BTreeMap<String, Position>,
}

/// Where V8 puts a function: `prof` is the 0-based line and column
/// `--cpu-prof` names it by (its parameter list).
#[derive(Debug, Clone, Deserialize)]
pub struct Position {
    pub prof: (u32, u32),
    pub cov: u32,
    pub shared_line: bool,
}

/// Runs `partial_facts.mjs` on `src`, confined.
pub fn read_facts(src: &Path) -> Result<TsFacts, Error> {
    let dir = frontend::ts_frontend_dir();
    let script = dir.join("partial_facts.mjs");
    if !dir.join("node_modules/typescript/package.json").is_file() || !script.is_file() {
        return Err(Error::failed(format!(
            "TypeScript 부분 변환 분석 스크립트나 프런트엔드가 없습니다. 먼저 `npm ci --prefix {}`를 실행하세요",
            show_path(&dir)
        )));
    }
    let text = frontend::run_tool(
        "TypeScript 부분 변환 분석",
        "node",
        &dir,
        src,
        |src, _| {
            vec![
                "node".into(),
                "--disable-warning=ExperimentalWarning".into(),
                script.clone().into(),
                src.into(),
            ]
        },
        None,
        &[],
    )?;
    serde_json::from_str(&text)
        .map_err(|e| Error::failed(format!("부분 변환 분석 결과를 읽지 못했습니다: {e}")))
}

/// What `convert --partial` decided for a TypeScript project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TsPlan {
    pub schema_version: u32,
    /// `ts`.
    pub lang: String,
    pub selected: Vec<String>,
    /// Every function the core crate holds, by id.
    pub bundle: Vec<String>,
    pub functions: Vec<TsBoundFn>,
}

/// One chosen function: how the bind crate wraps it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TsBoundFn {
    /// `matchcore.ts:rank`.
    pub id: String,
    pub file: String,
    pub name: String,
    /// The addon's export for it: `f0`, `f1`, ... in plan order.
    pub export: String,
    /// `partial_core::matchcore::rank`.
    pub rust_path: String,
    pub params: Vec<TsParam>,
    pub returns: Shape,
    /// The core returns `Result<_, Exception>`.
    pub throws: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TsParam {
    pub name: String,
    pub shape: Shape,
    pub pass: Pass,
}

fn ident(s: &str) -> bool {
    !s.is_empty()
        && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        && !s.starts_with(|c: char| c.is_ascii_digit())
}

/// A JavaScript identifier the linking code may write (ASCII, as the
/// frontend's names are).
fn js_ident(s: &str) -> bool {
    !s.is_empty()
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$')
        && !s.starts_with(|c: char| c.is_ascii_digit())
}

/// A TypeScript file of the project, relative to `src/`.
pub fn ts_file(file: &str) -> bool {
    [".ts", ".mts", ".cts"].iter().any(|e| file.ends_with(e))
        && !file.ends_with(".d.ts")
        && !file.starts_with('/')
        && !file
            .split('/')
            .any(|part| part.is_empty() || part == "." || part == "..")
        && !file.chars().any(|c| c.is_control() || c == '\\')
}

/// Whether `rust` is a path into the core crate (`partial_core::m::Name`).
fn core_path(rust: &str) -> bool {
    rust.strip_prefix(&format!("{CORE_LIB}::"))
        .is_some_and(|rest| rest.split("::").count() == 2 && rest.split("::").all(ident))
}

/// The shape names only identifiers the rules write and paths into the
/// core crate.
fn shape_ok(shape: &Shape, depth: usize) -> bool {
    if depth > shape::MAX_DEPTH {
        return false;
    }
    match shape {
        Shape::Number | Shape::String | Shape::Boolean | Shape::Unit => true,
        Shape::Option { inner, .. } => {
            !matches!(inner.as_ref(), Shape::Option { .. } | Shape::Unit)
                && shape_ok(inner, depth + 1)
        }
        Shape::Array { item } => shape_ok(item, depth + 1),
        Shape::Map { value, .. } => shape_ok(value, depth + 1),
        Shape::Object { ts, rust, fields } => {
            js_ident(ts)
                && core_path(rust)
                && fields.iter().all(|f| {
                    ident(&f.rust)
                        && !f.ts.chars().any(char::is_control)
                        && f.ts.len() <= 200
                        && (!f.optional
                            || matches!(
                                f.shape,
                                Shape::Option {
                                    none: shape::NoneKind::Undefined,
                                    ..
                                }
                            ))
                        && shape_ok(&f.shape, depth + 1)
                })
        }
    }
}

impl TsPlan {
    /// The plan names only what the rules could have written (the bind
    /// crate is made from it).
    pub fn validate(&self) -> Result<(), Error> {
        if self.lang != "ts" || self.schema_version != TS_PLAN_SCHEMA_VERSION {
            return Err(Error::usage(format!(
                "{PLAN_FILE}이 이 rustport가 쓰는 TypeScript 계획이 아닙니다(lang ts, schema_version {TS_PLAN_SCHEMA_VERSION})"
            )));
        }
        let selected: std::collections::BTreeSet<&String> = self.selected.iter().collect();
        for (i, f) in self.functions.iter().enumerate() {
            let fits = js_ident(&f.name)
                && ts_file(&f.file)
                && f.id == format!("{}:{}", f.file, f.name)
                && f.export == format!("f{i}")
                && core_path(&f.rust_path)
                && f.params.iter().all(|p| {
                    js_ident(&p.name)
                        && !p.name.starts_with("__r")
                        && shape_ok(&p.shape, 0)
                        && !matches!(p.shape, Shape::Unit)
                })
                && shape_ok(&f.returns, 0)
                && selected.contains(&f.id);
            if !fits {
                return Err(Error::usage(format!(
                    "{PLAN_FILE}의 함수 항목이 규칙이 쓰는 모양이 아닙니다: {}",
                    escape_controls(&f.id)
                )));
            }
        }
        if self.functions.len() != self.selected.len() {
            return Err(Error::usage(format!(
                "{PLAN_FILE}의 함수 항목이 고른 함수와 다릅니다"
            )));
        }
        Ok(())
    }

    /// `partial_link.mjs`'s plan: `mode` is `link` or `watch`.
    pub fn link_json(&self, mode: &str) -> String {
        link_json(
            mode,
            self.functions.iter().map(|f| {
                (
                    f.id.as_str(),
                    f.file.as_str(),
                    f.name.as_str(),
                    Some(f.export.as_str()),
                )
            }),
        )
    }
}

/// `partial_link.mjs`'s plan for `functions` (id, file, name, export),
/// grouped by file in the order given.
pub fn link_json<'a>(
    mode: &str,
    functions: impl Iterator<Item = (&'a str, &'a str, &'a str, Option<&'a str>)>,
) -> String {
    let mut modules: Vec<(String, Vec<serde_json::Value>)> = Vec::new();
    let mut at: BTreeMap<&str, usize> = BTreeMap::new();
    for (id, file, name, export) in functions {
        let entry = serde_json::json!({"id": id, "name": name, "export": export});
        let i = *at.entry(file).or_insert_with(|| {
            modules.push((file.to_string(), Vec::new()));
            modules.len() - 1
        });
        modules[i].1.push(entry);
    }
    let modules: Vec<serde_json::Value> = modules
        .into_iter()
        .map(|(file, functions)| serde_json::json!({"file": file, "functions": functions}))
        .collect();
    serde_json::json!({"mode": mode, "modules": modules}).to_string()
}

/// The language of the plan in `partial`, without reading the rest.
pub fn plan_lang(partial: &Path) -> Option<String> {
    let bytes = fsutil::read_capped(&partial.join(PLAN_FILE), fsutil::MAX_TOML_BYTES).ok()?;
    let value: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
    value["lang"].as_str().map(str::to_string)
}

/// Reads and checks a TypeScript `rustport-partial.json`.
pub fn read_plan(partial: &Path) -> Result<TsPlan, Error> {
    let path = partial.join(PLAN_FILE);
    let bytes = fsutil::read_capped(&path, fsutil::MAX_TOML_BYTES).map_err(|e| {
        Error::usage(format!(
            "부분 변환 폴더에 {PLAN_FILE}이 없습니다: {}: {e}",
            show_path(&path)
        ))
    })?;
    let plan: TsPlan = serde_json::from_slice(&bytes)
        .map_err(|e| Error::usage(format!("{PLAN_FILE}을 읽지 못했습니다: {e}")))?;
    plan.validate()?;
    Ok(plan)
}

/// Runs `partial_link.mjs` on `copy` with the plan `json`, confined,
/// writing only there.
pub fn link(copy: &Path, json: &str) -> Result<(), Error> {
    let dir = frontend::ts_frontend_dir();
    let script = dir.join("partial_link.mjs");
    let copy = copy.canonicalize().map_err(|e| {
        Error::failed(format!(
            "복사본 폴더를 열지 못했습니다: {}: {e}",
            show_path(copy)
        ))
    })?;
    frontend::run_tool(
        "TypeScript 연결 코드",
        "node",
        &dir,
        &copy,
        |src, work| {
            vec![
                "node".into(),
                "--disable-warning=ExperimentalWarning".into(),
                script.clone().into(),
                src.into(),
                work.join("plan.json").into(),
            ]
        },
        Some(("plan.json", json)),
        &[&copy],
    )?;
    Ok(())
}

/// `argv` (a sample's `[original] run`, starting with `node`) with
/// `flags` put right after `node`; None when it does not start with
/// `node` (the hooks and the profiler are Node flags).
pub fn node_argv(argv: &[OsString], flags: &[OsString]) -> Option<Vec<OsString>> {
    let first = argv.first()?;
    if Path::new(first).file_name()? != "node" {
        return None;
    }
    let mut out = vec![first.clone()];
    out.extend(flags.iter().cloned());
    out.extend(argv[1..].iter().cloned());
    Some(out)
}

/// `--import=<file URL of partial_hooks.mjs>?mode=<mode>&record=<record>`.
pub fn hooks_flag(mode: &str, record: &str) -> OsString {
    let hooks = frontend::ts_frontend_dir().join("partial_hooks.mjs");
    let mut url = String::from("file://");
    for byte in hooks.to_string_lossy().bytes() {
        if byte.is_ascii_alphanumeric() || b"/-._~".contains(&byte) {
            url.push(byte as char);
        } else {
            url.push_str(&format!("%{byte:02X}"));
        }
    }
    format!("--import={url}?mode={mode}&record={record}").into()
}

/// A file URL's path (`file:///a/b%20c.ts`), percent-decoded.
pub fn url_path(url: &str) -> Option<String> {
    let rest = url.strip_prefix("file://")?;
    let bytes = rest.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).ok()?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_urls_read_back() {
        assert_eq!(url_path("file:///a/b%20c.ts").as_deref(), Some("/a/b c.ts"));
        assert_eq!(
            url_path("file:///a/%ED%95%9C.ts").as_deref(),
            Some("/a/한.ts")
        );
        assert_eq!(url_path("node:internal/main"), None);
        assert_eq!(url_path("file:///a%2"), Some("/a%2".to_string()));
    }

    #[test]
    fn ts_files_are_relative_and_plain() {
        for good in ["a.ts", "lib/core.mts", "x.cts"] {
            assert!(ts_file(good), "{good}");
        }
        for bad in [
            "a.py",
            "/a.ts",
            "../a.ts",
            "a/../b.ts",
            "a.d.ts",
            "a//b.ts",
            "a\\b.ts",
        ] {
            assert!(!ts_file(bad), "{bad}");
        }
    }

    #[test]
    fn node_flags_go_after_node() {
        let argv: Vec<OsString> = vec!["node".into(), "--x".into(), "main.ts".into()];
        let out = node_argv(&argv, &["--y".into()]).unwrap();
        assert_eq!(
            out,
            vec![
                OsString::from("node"),
                "--y".into(),
                "--x".into(),
                "main.ts".into()
            ]
        );
        assert!(node_argv(&["npx".into(), "tsx".into()], &[]).is_none());
    }
}
