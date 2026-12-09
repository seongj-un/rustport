//! TypeScript permission bits (issue #41): the frontend's type checker
//! records where each `writeFileSync`, `appendFileSync` and `mkdirSync`
//! call gets its mode from, and the answer check compares the model's
//! `rt_` calls with that record. Every form the reviews of PR #33, #36, #38
//! and #40 raised, from `tests/fixtures/ts/modes`, through the real
//! frontend and the real check.
//!
//! Needs `npm ci --prefix frontends/ts` (CI does it).

use std::collections::BTreeSet;
use std::path::Path;
use std::sync::OnceLock;

use rustport::fill::accept::{Ask, read};
use rustport::frontend::extract_ts;
use rustport::ir::{FileMode, Item, Program};
use rustport::skeleton::{self, Skeleton};

fn program() -> &'static Program {
    static PROGRAM: OnceLock<Program> = OnceLock::new();
    PROGRAM.get_or_init(|| {
        let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/ts/modes/src");
        extract_ts(&src).expect("the modes fixture extracts")
    })
}

fn skeleton() -> &'static Skeleton {
    static SKELETON: OnceLock<Skeleton> = OnceLock::new();
    SKELETON.get_or_init(|| skeleton::generate(program(), "modes"))
}

/// `names=.. literals=.. parts=..` (literals in octal), or `none`.
fn summary(record: &FileMode) -> String {
    match &record.mode {
        None => "none".to_string(),
        Some(mode) => format!(
            "names={} literals={} parts={}",
            mode.names.join(","),
            mode.literals
                .iter()
                .map(|v| format!("{v:#o}"))
                .collect::<Vec<_>>()
                .join(","),
            mode.parts.join(",")
        ),
    }
}

/// Every record by owner (`modes.ts`, a function, `Class.method`).
fn records() -> Vec<(String, &'static FileMode)> {
    let mut out = Vec::new();
    for module in &program().modules {
        for record in &module.file_modes {
            out.push((module.file.clone(), record));
        }
        for item in &module.items {
            match item {
                Item::Function(f) => out.extend(f.file_modes.iter().map(|r| (f.name.clone(), r))),
                Item::Class(c) => {
                    for m in &c.methods {
                        let owner = format!("{}.{}", c.name, m.function.name);
                        out.extend(m.function.file_modes.iter().map(|r| (owner.clone(), r)));
                    }
                }
                _ => {}
            }
        }
    }
    out
}

#[test]
fn the_frontend_records_where_each_mode_comes_from() {
    let expected = [
        ("modes.ts", "names= literals=0o700 parts="),
        ("localNumber", "names=dirMode literals=0o700 parts="),
        (
            "conditionalObject",
            "names=opts literals=0o700 parts=secret",
        ),
        ("conditionalWrite", "names=opts literals=0o600 parts=secret"),
        ("parameter", "names=perm literals= parts="),
        ("laterAssignment", "names=opts literals=0o700 parts="),
        ("member", "names=dirMode literals= parts="),
        ("memberOption", "names=dirMode literals= parts="),
        ("localShorthand", "names=opts,mode literals= parts="),
        ("localShorthandLast", "names=opts,mode literals= parts="),
        (
            "conditionalMode",
            "names=mode literals=0o600,0o644 parts=secret",
        ),
        ("boundLiteral", "names=mode literals=0o600 parts="),
        ("literal", "names= literals=0o600 parts="),
        ("numberMode", "names= literals=0o700 parts="),
        ("stringMode", "names= literals=0o700 parts="),
        ("conditionalParameter", "names= literals= parts=perm,secret"),
        ("reassigned", "names=m literals=0o400,0o600 parts="),
        ("flagOptions", "none"),
        ("recursiveOptions", "none"),
        ("twoCalls", "names= literals=0o600 parts="),
        ("twoCalls", "names= literals=0o700 parts="),
        ("camelName", "names=fileMode literals= parts="),
        ("constantName", "names=FILE_MODE literals= parts="),
        ("boundConstant", "names=fileMode,PERM_FILE literals= parts="),
        ("localOptionsName", "names=opts,fileMode literals= parts="),
        ("constantOptions", "names=OPTS literals=0o640 parts="),
        ("made", "names=makeOptions literals= parts="),
        ("Store.save", "names= literals=0o600 parts="),
        ("chosenEncoding", "none"),
        ("fieldEncoding", "none"),
        ("aliasEncoding", "none"),
        ("nodeAliasEncoding", "none"),
        ("destructuredEncoding", "none"),
        ("chosenFlag", "none"),
        ("chosenRecursive", "none"),
        ("flagNamedMode", "none"),
        ("constantFlag", "none"),
        ("loggedMode", "none"),
        ("dataMode", "none"),
        ("stateMode", "none"),
        ("noOptions", "none"),
    ];
    let got: Vec<(String, String)> = records()
        .into_iter()
        .map(|(owner, record)| (owner, summary(record)))
        .collect();
    let want: Vec<(String, String)> = expected
        .iter()
        .map(|(o, s)| (o.to_string(), s.to_string()))
        .collect();
    assert_eq!(got, want);
    // The call, its line and the options as written are kept.
    let (_, made) = records().into_iter().find(|(o, _)| o == "made").unwrap();
    assert_eq!(made.call, "mkdirSync");
    assert_eq!(made.options.as_deref(), Some("makeOptions()"));
    let (_, logged) = records()
        .into_iter()
        .find(|(o, _)| o == "loggedMode")
        .unwrap();
    assert_eq!(logged.options, None);
    let source = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/ts/modes/src/modes.ts"),
    )
    .unwrap();
    let line = source.lines().nth(made.line as usize - 1).unwrap();
    assert!(line.contains("mkdirSync(dir, makeOptions())"), "{line}");
}

/// The check's mode problems for an answer to the top-level code or to the
/// function `ts_name` with `body`, and every problem.
fn check(ts_name: &str, body: &str) -> (Vec<String>, Vec<String>) {
    let s = skeleton();
    let slot = s
        .slots
        .iter()
        .find(|x| x.ts_name == ts_name && x.owner.is_none())
        .unwrap_or_else(|| panic!("no slot {ts_name}"));
    let signature = slot.signature.as_deref().expect("a rule signature");
    let wanted: BTreeSet<String> = [slot.id.clone()].into();
    let answer = read(
        &Ask {
            skeleton: s,
            default_module: Some(&slot.module),
            wanted: &wanted,
            require_all: true,
        },
        &format!("```rust\n{signature} {{ {body} }}\n```\n"),
    );
    let all: Vec<String> = answer.problems.iter().map(|p| p.message.clone()).collect();
    let modes = all
        .iter()
        .filter(|m| m.contains("권한") && m.contains("응답"))
        .cloned()
        .collect();
    (modes, all)
}

#[test]
fn answers_are_checked_against_the_records() {
    // (function, answer body, mode problems).
    let cases: &[(&str, &str, usize)] = &[
        (
            "(top-level statements)",
            "js::rt_mkdir(\"out\", false, None).ok();",
            1,
        ),
        (
            "(top-level statements)",
            "js::rt_mkdir(\"out\", false, Some(0o700)).ok();",
            0,
        ),
        // `const dirMode = 0o700; mkdirSync(dir, dirMode)`.
        ("localNumber", "js::rt_mkdir(dir, false, None).ok();", 1),
        (
            "localNumber",
            "js::rt_mkdir(dir, false, Some(0o755)).ok();",
            1,
        ),
        (
            "localNumber",
            "js::rt_mkdir(dir, false, Some(0o700)).ok();",
            0,
        ),
        (
            "localNumber",
            "let dir_mode = 0o700; js::rt_mkdir(dir, false, Some(dir_mode)).ok();",
            0,
        ),
        (
            "localNumber",
            "let dir_mode = 0o755; js::rt_mkdir(dir, false, Some(dir_mode)).ok();",
            1,
        ),
        // `secret ? { mode: 0o700 } : {}`: the condition is part of it.
        (
            "conditionalObject",
            "js::rt_mkdir(dir, false, None).ok();",
            1,
        ),
        (
            "conditionalObject",
            "js::rt_mkdir(dir, false, Some(0o755)).ok();",
            1,
        ),
        (
            "conditionalObject",
            "js::rt_mkdir(dir, false, if secret { Some(0o755) } else { None }).ok();",
            1,
        ),
        (
            "conditionalObject",
            "js::rt_mkdir(dir, false, if secret { Some(0o700) } else { None }).ok();",
            0,
        ),
        (
            "conditionalObject",
            "let opts = if secret { Some(0o700) } else { None }; js::rt_mkdir(dir, false, opts).ok();",
            0,
        ),
        (
            "conditionalObject",
            "js::rt_mkdir(dir, false, Some(0o700)).ok();",
            1,
        ),
        (
            "conditionalWrite",
            "js::rt_write_file(path, \"x\", None).ok();",
            1,
        ),
        (
            "conditionalWrite",
            "js::rt_write_file(path, \"x\", if secret { Some(0o600) } else { None }).ok();",
            0,
        ),
        // A parameter: only its name.
        ("parameter", "js::rt_mkdir(dir, false, None).ok();", 1),
        (
            "parameter",
            "js::rt_mkdir(dir, false, Some(0o755)).ok();",
            1,
        ),
        (
            "parameter",
            "js::rt_mkdir(dir, false, Some(0o700)).ok();",
            1,
        ),
        (
            "parameter",
            "js::rt_mkdir(dir, false, Some(perm as u32)).ok();",
            0,
        ),
        // `opts.mode = 0o700` after the object is made.
        ("laterAssignment", "js::rt_mkdir(dir, true, None).ok();", 1),
        (
            "laterAssignment",
            "js::rt_mkdir(dir, true, Some(0o755)).ok();",
            1,
        ),
        (
            "laterAssignment",
            "js::rt_mkdir(dir, true, if secret { Some(0o700) } else { None }).ok();",
            0,
        ),
        // `cfg.dirMode`, as the mode and as the options' `mode`.
        ("member", "js::rt_mkdir(dir, false, None).ok();", 1),
        ("member", "js::rt_mkdir(dir, false, Some(0o755)).ok();", 1),
        (
            "member",
            "js::rt_mkdir(dir, false, Some(cfg.dir_mode as u32)).ok();",
            0,
        ),
        ("memberOption", "js::rt_mkdir(dir, true, None).ok();", 1),
        (
            "memberOption",
            "js::rt_mkdir(dir, true, Some(0o755)).ok();",
            1,
        ),
        (
            "memberOption",
            "js::rt_mkdir(dir, true, Some(cfg.dir_mode as u32)).ok();",
            0,
        ),
        // A local `{ mode }`, alone or last.
        (
            "localShorthand",
            "js::rt_write_file(path, \"x\", None).ok();",
            1,
        ),
        (
            "localShorthand",
            "js::rt_write_file(path, \"x\", Some(0o755)).ok();",
            1,
        ),
        (
            "localShorthand",
            "js::rt_write_file(path, \"x\", Some(0o600)).ok();",
            1,
        ),
        (
            "localShorthand",
            "js::rt_write_file(path, \"x\", Some(mode as u32)).ok();",
            0,
        ),
        (
            "localShorthandLast",
            "js::rt_write_file(path, \"x\", None).ok();",
            1,
        ),
        (
            "localShorthandLast",
            "js::rt_write_file(path, \"x\", Some(mode as u32)).ok();",
            0,
        ),
        // `const mode = secret ? 0o600 : 0o644; { mode }`.
        (
            "conditionalMode",
            "js::rt_write_file(path, \"x\", None).ok();",
            1,
        ),
        (
            "conditionalMode",
            "js::rt_write_file(path, \"x\", Some(0o600)).ok();",
            1,
        ),
        (
            "conditionalMode",
            "let mode = if secret { 0o600 } else { 0o644 }; js::rt_write_file(path, \"x\", Some(mode)).ok();",
            0,
        ),
        (
            "conditionalMode",
            "js::rt_write_file(path, \"x\", Some(if secret { 0o600 } else { 0o644 })).ok();",
            0,
        ),
        (
            "conditionalMode",
            "let mode = 0o640; js::rt_write_file(path, \"x\", Some(mode)).ok();",
            1,
        ),
        // `const mode = 0o600; { mode }`.
        (
            "boundLiteral",
            "js::rt_write_file(path, \"x\", Some(0o600)).ok();",
            0,
        ),
        (
            "boundLiteral",
            "let mode = 0o600; js::rt_write_file(path, \"x\", Some(mode)).ok();",
            0,
        ),
        (
            "boundLiteral",
            "let mode: u32 = 0o600; js::rt_write_file(path, \"x\", Some(mode)).ok();",
            0,
        ),
        (
            "boundLiteral",
            "js::rt_write_file(path, \"x\", None).ok();",
            1,
        ),
        (
            "boundLiteral",
            "let mode = 0o644; js::rt_write_file(path, \"x\", Some(mode)).ok();",
            1,
        ),
        // A literal: any base, through a name bound to it, only in an `rt_` call.
        ("literal", "js::rt_write_file(path, \"x\", None).ok();", 1),
        (
            "literal",
            "js::rt_write_file(path, \"x\", Some(0o600)).ok();",
            0,
        ),
        (
            "literal",
            "js::rt_write_file(path, \"x\", Some(384)).ok();",
            0,
        ),
        (
            "literal",
            "let m = 0o600; js::rt_write_file(path, \"x\", Some(m)).ok();",
            0,
        ),
        (
            "literal",
            "let m = 0o644; js::rt_write_file(path, \"x\", Some(m)).ok();",
            1,
        ),
        (
            "literal",
            "let unused = 0o600; js::rt_write_file(path, \"x\", None).ok();",
            1,
        ),
        ("numberMode", "js::rt_mkdir(dir, false, None).ok();", 1),
        (
            "numberMode",
            "js::rt_mkdir(dir, false, Some(0o700)).ok();",
            0,
        ),
        // `mkdirSync` reads a string as a mode.
        ("stringMode", "js::rt_mkdir(dir, false, None).ok();", 1),
        (
            "stringMode",
            "js::rt_mkdir(dir, false, Some(0o700)).ok();",
            0,
        ),
        // A name in a branch needs the condition with it.
        (
            "conditionalParameter",
            "js::rt_mkdir(dir, false, None).ok();",
            1,
        ),
        (
            "conditionalParameter",
            "js::rt_mkdir(dir, false, Some(perm as u32)).ok();",
            1,
        ),
        (
            "conditionalParameter",
            "js::rt_mkdir(dir, false, if secret { Some(perm as u32) } else { None }).ok();",
            0,
        ),
        // A local assigned again: its name, or every value it takes.
        (
            "reassigned",
            "js::rt_write_file(path, \"x\", None).ok();",
            1,
        ),
        (
            "reassigned",
            "js::rt_write_file(path, \"x\", Some(0o600)).ok();",
            1,
        ),
        (
            "reassigned",
            "let m = 0o644; js::rt_write_file(path, \"x\", Some(m)).ok();",
            1,
        ),
        (
            "reassigned",
            "let mut m = 0o600; if secret { m = 0o400; } js::rt_write_file(path, \"x\", Some(m)).ok();",
            0,
        ),
        (
            "reassigned",
            "js::rt_write_file(path, \"x\", Some(if secret { 0o400 } else { 0o600 })).ok();",
            0,
        ),
        // A parameter whose object type has no `mode`.
        (
            "flagOptions",
            "js::rt_write_file(path, \"x\", None).ok();",
            0,
        ),
        ("recursiveOptions", "js::rt_mkdir(dir, true, None).ok();", 0),
        (
            "twoCalls",
            "js::rt_write_file(path, \"x\", None).ok(); js::rt_mkdir(&format!(\"{path}d\"), false, None).ok();",
            2,
        ),
        (
            "twoCalls",
            "js::rt_write_file(path, \"x\", Some(0o600)).ok(); js::rt_mkdir(&format!(\"{path}d\"), false, None).ok();",
            1,
        ),
        (
            "twoCalls",
            "js::rt_write_file(path, \"x\", Some(384)).ok(); js::rt_mkdir(&format!(\"{path}d\"), false, Some(0x1c0_u32)).ok();",
            0,
        ),
        // Names: camelCase as snake_case, constants, a constant bound locally.
        (
            "camelName",
            "js::rt_write_file(path, \"x\", Some(file_mode as u32)).ok();",
            0,
        ),
        (
            "camelName",
            "js::rt_write_file(path, \"x\", Some(0o600)).ok();",
            1,
        ),
        (
            "constantName",
            "js::rt_write_file(path, \"x\", None).ok();",
            1,
        ),
        (
            "constantName",
            "js::rt_write_file(path, \"x\", Some(FILE_MODE)).ok();",
            0,
        ),
        (
            "constantName",
            "js::rt_write_file(path, \"x\", Some(crate::modes::FILE_MODE)).ok();",
            0,
        ),
        (
            "constantName",
            "let m = FILE_MODE; js::rt_write_file(path, \"x\", None).ok(); let _ = m;",
            1,
        ),
        (
            "boundConstant",
            "js::rt_write_file(path, \"x\", Some(PERM_FILE)).ok();",
            0,
        ),
        (
            "boundConstant",
            "js::rt_write_file(path, \"x\", None).ok();",
            1,
        ),
        (
            "localOptionsName",
            "js::rt_write_file(path, \"x\", None).ok();",
            1,
        ),
        (
            "localOptionsName",
            "js::rt_write_file(path, \"x\", Some(file_mode as u32)).ok();",
            0,
        ),
        // An options constant passed whole: its name or its value.
        (
            "constantOptions",
            "js::rt_write_file(path, \"x\", None).ok();",
            1,
        ),
        (
            "constantOptions",
            "js::rt_write_file(path, \"x\", Some(0o640)).ok();",
            0,
        ),
        (
            "constantOptions",
            "js::rt_write_file(path, \"x\", Some(crate::modes::opts().mode)).ok();",
            0,
        ),
        // A call the frontend cannot see into: its name.
        ("made", "js::rt_mkdir(dir, true, None).ok();", 1),
        (
            "made",
            "js::rt_mkdir(dir, true, make_options().mode).ok();",
            0,
        ),
        // No mode.
        (
            "chosenEncoding",
            "js::rt_write_file(path, \"x\", None).ok();",
            0,
        ),
        (
            "fieldEncoding",
            "js::rt_append_file(path, \"x\", None).ok();",
            0,
        ),
        (
            "aliasEncoding",
            "js::rt_write_file(path, \"x\", None).ok();",
            0,
        ),
        (
            "nodeAliasEncoding",
            "js::rt_write_file(path, \"x\", None).ok();",
            0,
        ),
        (
            "chosenFlag",
            "if append { js::rt_append_file(path, \"x\", None).ok(); } else { js::rt_write_file(path, \"x\", None).ok(); }",
            0,
        ),
        ("chosenRecursive", "js::rt_mkdir(dir, deep, None).ok();", 0),
        (
            "flagNamedMode",
            "js::rt_write_file(path, \"x\", None).ok();",
            0,
        ),
        (
            "constantFlag",
            "js::rt_write_file(path, \"x\", None).ok();",
            0,
        ),
        (
            "loggedMode",
            "js::rt_write_file(path, \"x\", None).ok();",
            0,
        ),
        ("dataMode", "js::rt_write_file(path, \"x\", None).ok();", 0),
        ("stateMode", "js::rt_write_file(path, \"x\", None).ok();", 0),
        ("noOptions", "js::rt_mkdir(dir, true, None).ok();", 0),
    ];
    for (ts_name, body, problems) in cases {
        let (modes, all) = check(ts_name, body);
        assert_eq!(modes.len(), *problems, "{ts_name}: {body}: {all:?}");
        if *problems == 0 {
            assert!(all.is_empty(), "{ts_name}: {body}: {all:?}");
        }
    }
    // The message names the call, its line, the options and the ways to
    // meet it.
    let (modes, _) = check("localNumber", "js::rt_mkdir(dir, false, None).ok();");
    assert!(
        modes[0].starts_with("원본 TypeScript 함수의 mkdirSync(")
            && modes[0].contains("권한을 `dirMode`로 주는데")
            && modes[0].contains("dirMode 중 하나를 또는 0o700를 모두"),
        "{modes:?}"
    );
}

/// A swapped condition passes: the check sees which literals and names an
/// answer passes, not which branch gets them (a limit of this design,
/// `docs/convert.md`).
#[test]
fn a_swapped_condition_is_not_seen() {
    let (modes, _) = check(
        "conditionalObject",
        "js::rt_mkdir(dir, false, if secret { None } else { Some(0o700) }).ok();",
    );
    assert!(modes.is_empty(), "{modes:?}");
}
