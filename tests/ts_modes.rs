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
                Item::Const(c) => out.extend(c.file_modes.iter().map(|r| (c.name.clone(), r))),
                Item::Class(c) => {
                    for f in c.methods.iter().map(|m| &m.function).chain(&c.constructor) {
                        let owner = format!("{}.{}", c.name, f.name);
                        out.extend(f.file_modes.iter().map(|r| (owner.clone(), r)));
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
        // Issue #43: a type that takes any key or declares none is
        // followed; what cannot be followed keeps its name or is unknown
        // (nothing to pass).
        ("recordOptions", "names=opts literals=0o600 parts="),
        ("recordLater", "names=opts literals=0o600 parts="),
        ("looseOptions", "names=opts literals=0o600 parts="),
        ("emptyTypeOptions", "names=opts literals=0o600 parts="),
        ("indexParameter", "names=opts literals= parts="),
        ("envMode", "names=dirMode literals= parts=DIR_MODE"),
        ("argvMode", "names= literals= parts="),
        ("argvLocal", "names=dirMode literals= parts="),
        ("aliasWrite", "names= literals=0o600 parts="),
        ("renamedMkdir", "names= literals=0o700 parts="),
        ("destructuredMkdir", "names= literals=0o700 parts="),
        ("saveKey", "names= literals=0o600 parts="),
        ("castEncoding", "none"),
        ("castEncodingLocal", "none"),
        ("compoundMode", "names=mode literals= parts="),
        ("Vault.constructor", "names= literals=0o700 parts="),
        // Issue #45: calls from the syntax tree. A project method, a
        // member of a parameter's type and a field's object are not fs
        // (no record); a same-named call that resolves nowhere is unknown;
        // a comment is no call. A call outside the project gives the
        // project names in it; a computed key or a `mode` accessor is
        // unknown.
        // Issue #47: with no options, it has no mode.
        ("anyDeps", "none"),
        ("commented", "names= literals=0o600 parts="),
        ("parsedMode", "names= literals= parts=text"),
        ("numberOption", "names= literals= parts=text"),
        ("computedKey", "names= literals= parts="),
        ("accessorMode", "names= literals= parts="),
        // Issue #47: a local, a destructured name or an `any` property is
        // no project function: unknown with a mode, none with an encoding
        // or no options. A local arrow function and a property typed as a
        // function are the project's (no record). Through the `fs` module
        // as a value, the call is not fs's either (and the value use stops
        // the conversion). A type computation is no value. An environment
        // variable gives its name, in a call outside the project too.
        ("destructuredDeps", "names= literals= parts="),
        ("aliasedDeps", "names= literals= parts="),
        ("anyMember", "names= literals= parts="),
        ("anyDepsPlain", "none"),
        ("defaultFs", "none"),
        ("moduleValue", "none"),
        ("typedOptions", "names= literals=0o600 parts="),
        ("envParsed", "names= literals= parts=DIR_MODE"),
        ("envPlus", "names= literals= parts=DIR_MODE"),
        // Spread arguments: unknown. Functions a project module re-exports
        // from fs or exports as a `const`: recorded where called.
        ("spreadArgs", "names= literals= parts="),
        ("reexported", "names= literals=0o600 parts="),
        ("reexported", "names= literals=0o640 parts="),
        ("reexported", "names= literals=0o700 parts="),
        ("spreadChain", "names=a literals=0o700 parts="),
        (
            "chain",
            "names=m14,m13,m12,m11,m10,m9,m8,m7,m6,m5,m4,m3,m2,m1,m0 literals=0o700 parts=m0,m1,m10,m11,m12,m13,m2,m3,m4,m5,m6,m7,m8,m9",
        ),
        ("optionDefault", "names= literals=0o600 parts=mode"),
        ("orMode", "names= literals=0o100 parts=perm"),
        ("arrowWrite", "names= literals=0o600 parts="),
        ("functionWrite", "none"),
        // Issue #71's bound shapes (their bounds are checked below).
        ("computedConstant", "names= literals=0o22,0o777 parts="),
        ("maybeMode", "names= literals=0o600 parts=secret"),
        ("sharedLet", "names=sharedMode literals=0o600,0o640 parts="),
        ("countedLet", "names=counted literals=0o600 parts="),
        ("sharedOr", "names= literals=0o4 parts=sharedMode"),
        // Issue #72's shapes (their bounds are checked below).
        ("loopModes", "names=mode literals= parts="),
        ("declaredTwice", "names=twice literals=0o600 parts="),
        // The review of PR #74's shorthand destructuring.
        ("shorthandSet", "names=mode literals=0o644 parts="),
        ("shorthandDefault", "names=mode literals=0o644 parts="),
        ("shorthandNested", "names=mode literals=0o644 parts="),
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
    // What cannot be followed says so.
    let (_, argv) = records()
        .into_iter()
        .find(|(o, _)| o == "argvMode")
        .unwrap();
    assert_eq!(argv.mode.as_ref().unwrap().from, ["unknown"]);
    let (_, compound) = records()
        .into_iter()
        .find(|(o, _)| o == "compoundMode")
        .unwrap();
    assert!(
        compound
            .mode
            .as_ref()
            .unwrap()
            .from
            .contains(&"compound".to_string())
    );
}

/// The check's mode problems for an answer to the top-level code, to the
/// function `ts_name` or to `Class.method` with `body`, and every problem.
fn check(ts_name: &str, body: &str) -> (Vec<String>, Vec<String>) {
    let s = skeleton();
    // A method's slot is `Class.method`; a constructor's is `constructor`
    // with its class as owner.
    let ctor = ts_name.strip_suffix(".constructor");
    let slot = s
        .slots
        .iter()
        .find(|x| match ctor {
            Some(class) => x.ts_name == "constructor" && x.owner.as_deref() == Some(class),
            None => x.ts_name == ts_name,
        })
        .unwrap_or_else(|| {
            let names: Vec<_> = s.slots.iter().map(|x| (&x.ts_name, &x.owner)).collect();
            panic!("no slot {ts_name}: {names:?}")
        });
    let signature = slot
        .signature
        .as_deref()
        .unwrap_or_else(|| panic!("{ts_name}: no signature ({:?})", slot.unmapped));
    let wanted: BTreeSet<String> = [slot.id.clone()].into();
    let answer = read(
        &Ask {
            skeleton: s,
            default_module: Some(&slot.module),
            wanted: &wanted,
            require_all: true,
        },
        &match &slot.owner {
            Some(owner) => format!("```rust\nimpl {owner} {{ {signature} {{ {body} }} }}\n```\n"),
            None => format!("```rust\n{signature} {{ {body} }}\n```\n"),
        },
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
    // (function, answer body, 1 where the permission shape check refused
    // the answer before issue #71). Issue #71 took that check out: the
    // runtime caps the bits at what the original's calls can give and
    // compare checks them, so each answer here is taken now, but where
    // the frontend could not follow the original's mode (no answer can
    // be checked against it; the conversion stops before the model).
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
        // Issue #43: an options type that takes any key or declares none.
        (
            "recordOptions",
            "js::rt_write_file(path, \"x\", None).ok();",
            1,
        ),
        (
            "recordOptions",
            "js::rt_write_file(path, \"x\", Some(0o644)).ok();",
            1,
        ),
        (
            "recordOptions",
            "js::rt_write_file(path, \"x\", Some(0o600)).ok();",
            0,
        ),
        (
            "recordLater",
            "js::rt_write_file(path, \"x\", None).ok();",
            1,
        ),
        (
            "recordLater",
            "js::rt_write_file(path, \"x\", if secret { Some(0o600) } else { None }).ok();",
            0,
        ),
        // Declared properties and an index signature: still followed.
        (
            "looseOptions",
            "js::rt_write_file(path, \"x\", None).ok();",
            1,
        ),
        (
            "looseOptions",
            "js::rt_write_file(path, \"x\", Some(0o600)).ok();",
            0,
        ),
        (
            "emptyTypeOptions",
            "js::rt_write_file(path, \"x\", None).ok();",
            1,
        ),
        (
            "emptyTypeOptions",
            "js::rt_write_file(path, \"x\", Some(0o600)).ok();",
            0,
        ),
        // A local bound to what has no project name: its own name.
        ("envMode", "js::rt_mkdir(dir, false, None).ok();", 1),
        ("envMode", "js::rt_mkdir(dir, false, Some(0o700)).ok();", 1),
        (
            "envMode",
            "let dir_mode = u32::from_str_radix(&std::env::var(\"DIR_MODE\").unwrap(), 10).unwrap(); js::rt_mkdir(dir, false, Some(dir_mode)).ok();",
            0,
        ),
        // Unknown: nothing meets it.
        ("argvMode", "js::rt_mkdir(dir, false, None).ok();", 1),
        ("argvMode", "js::rt_mkdir(dir, false, Some(0o700)).ok();", 1),
        // A local bound to it: the local's name.
        ("argvLocal", "js::rt_mkdir(dir, false, None).ok();", 1),
        (
            "argvLocal",
            "js::rt_mkdir(dir, false, Some(0o700)).ok();",
            1,
        ),
        // PR #70 review: the answer reads it its own way, but binds no
        // literal of its own to it.
        (
            "argvLocal",
            "let dir_mode = 0o700; js::rt_mkdir(dir, false, Some(dir_mode)).ok();",
            1,
        ),
        (
            "argvLocal",
            "let dir_mode = u32::from_str_radix(&js::argv()[3], 8).unwrap(); js::rt_mkdir(dir, false, Some(dir_mode)).ok();",
            0,
        ),
        // An `fs` function taken by a `const`.
        (
            "aliasWrite",
            "js::rt_write_file(path, \"x\", None).ok();",
            1,
        ),
        (
            "aliasWrite",
            "js::rt_write_file(path, \"x\", Some(0o600)).ok();",
            0,
        ),
        // `fs` functions taken by destructuring.
        ("renamedMkdir", "js::rt_mkdir(dir, false, None).ok();", 1),
        (
            "renamedMkdir",
            "js::rt_mkdir(dir, false, Some(0o700)).ok();",
            0,
        ),
        (
            "destructuredMkdir",
            "js::rt_mkdir(dir, false, None).ok();",
            1,
        ),
        (
            "destructuredMkdir",
            "js::rt_mkdir(dir, false, Some(0o700)).ok();",
            0,
        ),
        // A constant holding a function made by a call.
        ("saveKey", "js::rt_write_file(path, key, None).ok();", 1),
        (
            "saveKey",
            "js::rt_write_file(path, key, Some(0o600)).ok();",
            0,
        ),
        // A constructor.
        (
            "Vault.constructor",
            "js::rt_mkdir(dir, false, None).ok(); Self {}",
            1,
        ),
        (
            "Vault.constructor",
            "js::rt_mkdir(dir, false, Some(0o700)).ok(); Self {}",
            0,
        ),
        // An encoding cast to `BufferEncoding`.
        (
            "castEncodingLocal",
            "js::rt_write_file(path, \"x\", None).ok();",
            0,
        ),
        // A compound assignment: only the name.
        ("compoundMode", "js::rt_mkdir(dir, false, None).ok();", 1),
        (
            "compoundMode",
            "js::rt_mkdir(dir, false, Some(0o755)).ok();",
            1,
        ),
        (
            "compoundMode",
            "let mut mode = 0o755; if secret { mode &= !0o077; } js::rt_mkdir(dir, false, Some(mode)).ok();",
            0,
        ),
        // Issue #45: same-named calls that are not fs take any answer.
        ("diskWrite", "disk.write_file_sync(path, \"x\");", 0),
        ("Store2.save", "self.store.write_file_sync(path, \"x\");", 0),
        ("Disk.writeFileSync", "let _ = (path, data);", 0),
        (
            "commented",
            "js::rt_write_file(path, \"x\", Some(0o600)).ok();",
            0,
        ),
        ("commented", "js::rt_write_file(path, \"x\", None).ok();", 1),
        // A same-named call that resolves nowhere, with no options: no
        // mode (issue #47); with a mode: unknown.
        ("anyDeps", "js::rt_write_file(path, \"x\", None).ok();", 0),
        // Issue #69: a mode where the original gives none is one it does
        // not give (`Some(0o777)` would widen the default 0o666).
        (
            "anyDeps",
            "js::rt_write_file(path, \"x\", Some(0o600)).ok();",
            1,
        ),
        (
            "anyDepsPlain",
            "js::rt_write_file(path, \"x\", None).ok();",
            0,
        ),
        (
            "destructuredDeps",
            "js::rt_write_file(path, \"x\", None).ok();",
            1,
        ),
        (
            "destructuredDeps",
            "js::rt_write_file(path, \"x\", Some(0o600)).ok();",
            1,
        ),
        (
            "anyMember",
            "js::rt_write_file(path, \"x\", Some(0o600)).ok();",
            1,
        ),
        // A type computation is no value; the call is recorded as usual.
        (
            "typedOptions",
            "js::rt_write_file(path, \"x\", Some(0o600)).ok();",
            0,
        ),
        // An environment variable: its name, also inside `parseInt`.
        ("envParsed", "js::rt_mkdir(dir, false, None).ok();", 1),
        (
            "envParsed",
            "js::rt_mkdir(dir, false, Some(0o700)).ok();",
            1,
        ),
        (
            "envParsed",
            "let dir_mode = u32::from_str_radix(&std::env::var(\"DIR_MODE\").unwrap_or(\"700\".to_string()), 8).unwrap(); js::rt_mkdir(dir, false, Some(dir_mode)).ok();",
            0,
        ),
        (
            "envPlus",
            "let dir_mode: u32 = std::env::var(\"DIR_MODE\").unwrap().parse().unwrap(); js::rt_mkdir(dir, false, Some(dir_mode)).ok();",
            0,
        ),
        // Re-exported fs functions: each call's mode.
        (
            "reexported",
            "js::rt_write_file(path, \"x\", None).ok(); js::rt_append_file(path, \"y\", None).ok(); js::rt_mkdir(dir, false, None).ok();",
            3,
        ),
        (
            "reexported",
            "js::rt_write_file(path, \"x\", Some(0o600)).ok(); js::rt_append_file(path, \"y\", Some(0o640)).ok(); js::rt_mkdir(dir, false, Some(0o700)).ok();",
            0,
        ),
        // A call outside the project: the project names in it.
        ("parsedMode", "js::rt_mkdir(dir, false, None).ok();", 1),
        (
            "parsedMode",
            "js::rt_mkdir(dir, false, Some(0o700)).ok();",
            1,
        ),
        (
            "parsedMode",
            "js::rt_mkdir(dir, false, Some(u32::from_str_radix(text, 8).unwrap())).ok();",
            0,
        ),
        ("numberOption", "js::rt_mkdir(dir, true, None).ok();", 1),
        (
            "numberOption",
            "js::rt_mkdir(dir, true, Some(text.parse::<u32>().unwrap())).ok();",
            0,
        ),
        // A computed key or a `mode` accessor: unknown.
        ("computedKey", "js::rt_mkdir(dir, false, None).ok();", 1),
        (
            "computedKey",
            "js::rt_mkdir(dir, false, Some(0o700)).ok();",
            1,
        ),
        (
            "accessorMode",
            "js::rt_mkdir(dir, false, Some(0o700)).ok();",
            1,
        ),
        // Spreads of a member at every level.
        ("spreadChain", "js::rt_mkdir(dir, false, None).ok();", 1),
        (
            "spreadChain",
            "js::rt_mkdir(dir, false, Some(0o700)).ok();",
            0,
        ),
        // An alias chain: followed once per name.
        ("chain", "js::rt_mkdir(dir, false, None).ok();", 1),
        (
            "chain",
            "js::rt_mkdir(dir, false, Some(m14 as u32)).ok();",
            0,
        ),
        // PR #70 review: where the original makes the mode with an
        // operator, the answer may too, with the record's names and
        // literals only.
        (
            "optionDefault",
            "js::rt_write_file(path, \"x\", Some(o.mode.unwrap_or(0o600))).ok();",
            0,
        ),
        (
            "optionDefault",
            "js::rt_write_file(path, \"x\", Some(match o.mode { Some(mode) => mode, None => 0o600 })).ok();",
            0,
        ),
        (
            "optionDefault",
            "js::rt_write_file(path, \"x\", Some(if let Some(mode) = o.mode { mode } else { 0o600 })).ok();",
            0,
        ),
        (
            "optionDefault",
            "let mode = o.mode.unwrap_or(0o600); js::rt_write_file(path, \"x\", Some(mode)).ok();",
            0,
        ),
        (
            "optionDefault",
            "js::rt_write_file(path, \"x\", Some(o.mode.unwrap_or(0o777))).ok();",
            1,
        ),
        (
            "optionDefault",
            "js::rt_write_file(path, \"x\", Some(o.mode.unwrap_or(0o600) | 0o002)).ok();",
            1,
        ),
        (
            "optionDefault",
            "js::rt_write_file(path, \"x\", Some(match Some(0o777) { Some(mode) => mode, None => 0o600 })).ok();",
            1,
        ),
        (
            "orMode",
            "js::rt_mkdir(dir, false, Some(perm | 0o100)).ok();",
            0,
        ),
        (
            "orMode",
            "js::rt_mkdir(dir, false, Some((perm as u32) | 0o100)).ok();",
            0,
        ),
        (
            "orMode",
            "let mode = perm | 0o100; js::rt_mkdir(dir, false, Some(mode)).ok();",
            0,
        ),
        (
            "orMode",
            "js::rt_mkdir(dir, false, Some(perm | 0o100 | 0o002)).ok();",
            1,
        ),
        (
            "orMode",
            "let perm = 0o777; js::rt_mkdir(dir, false, Some(perm | 0o100)).ok();",
            1,
        ),
        // A write in a closure, where the original's is in an arrow or a
        // function expression.
        (
            "arrowWrite",
            "paths.iter().for_each(|p| { js::rt_write_file(p, \"x\", Some(0o600)).ok(); });",
            0,
        ),
        (
            "functionWrite",
            "for p in paths { js::rt_write_file(p, \"x\", None).ok(); }",
            0,
        ),
    ];
    let unknown: BTreeSet<String> = records()
        .into_iter()
        .filter(|(_, r)| {
            r.mode
                .as_ref()
                .is_some_and(|m| m.names.is_empty() && m.literals.is_empty() && m.parts.is_empty())
        })
        .map(|(owner, _)| owner)
        .collect();
    let mut wrong = Vec::new();
    for (ts_name, body, _) in cases {
        let (_, all) = check(ts_name, body);
        let good = if unknown.contains(*ts_name) {
            !all.is_empty() && all.iter().all(|m| m.contains("알아내지 못했습니다"))
        } else {
            all.is_empty()
        };
        if !good {
            wrong.push(format!("{ts_name}: {body}: {all:?}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    let (modes, _) = check("argvMode", "js::rt_mkdir(dir, false, Some(0o700)).ok();");
    assert!(
        modes[0].contains(
            "권한을 `process.argv[3]!`로 주는데 프런트엔드가 그 권한이 어디서 오는지 알아내지 못했습니다"
        ),
        "{modes:?}"
    );
    // PR #70 review: a write the original makes in the function's own
    // body is not taken in a closure or a nested function (each could be
    // called again, past the count of calls).
    for body in [
        "let w = |p: &str| { js::rt_write_file(p, \"x\", Some(0o600)).ok(); }; w(path); w(\"other\");",
        "fn w(p: &str) { js::rt_write_file(p, \"x\", Some(0o600)).ok(); } w(path); w(\"other\");",
        "[path].iter().for_each(|p| { js::rt_write_file(p, \"x\", Some(0o600)).ok(); });",
    ] {
        let (_, all) = check("literal", body);
        assert!(
            all.iter().any(|m| m.contains(
                "원본 TypeScript 함수의 파일 쓰기는 함수 리터럴(클로저) 안에 있지 않으므로"
            )),
            "{body}: {all:?}"
        );
    }
}

/// PR #70 review: the frontend marks a call in an arrow or a function
/// expression of the function, and no other.
#[test]
fn calls_in_function_literals_are_marked() {
    let marked: Vec<(String, bool)> = records()
        .into_iter()
        .filter(|(owner, _)| {
            ["arrowWrite", "functionWrite", "literal", "orMode"].contains(&owner.as_str())
        })
        .map(|(owner, record)| (owner, record.in_function_literal))
        .collect();
    assert_eq!(
        marked,
        [
            ("literal".to_string(), false),
            ("orMode".to_string(), false),
            ("arrowWrite".to_string(), true),
            ("functionWrite".to_string(), true),
        ]
    );
}

/// Issue #71: the most bits each call can give, for the runtime's cap.
/// Literals, constants, constant expressions, branches (a branch without
/// a mode gives the default), object literals and the module's plain
/// variables are followed, with every assignment in their file; none for a
/// parameter, a member, a call, an options object passed by name, a
/// variable that `++` changes.
#[test]
fn the_frontend_records_the_most_bits_each_call_can_give() {
    let mut got: Vec<(String, Option<u64>)> = Vec::new();
    for (owner, record) in records() {
        got.push((owner, record.bound));
    }
    let bound = |owner: &str| -> Vec<Option<u64>> {
        got.iter()
            .filter(|(o, _)| o == owner)
            .map(|(_, b)| *b)
            .collect()
    };
    let mut wrong = Vec::new();
    for (owner, want) in [
        ("modes.ts", vec![Some(0o700)]),
        ("localNumber", vec![Some(0o700)]),
        ("conditionalObject", vec![None]),
        ("parameter", vec![None]),
        ("member", vec![None]),
        ("memberOption", vec![None]),
        ("conditionalMode", vec![Some(0o644)]),
        ("boundLiteral", vec![Some(0o600)]),
        ("literal", vec![Some(0o600)]),
        ("numberMode", vec![Some(0o700)]),
        ("stringMode", vec![Some(0o700)]),
        ("conditionalParameter", vec![None]),
        ("reassigned", vec![Some(0o600)]),
        ("flagOptions", vec![Some(0o666)]),
        ("recursiveOptions", vec![Some(0o777)]),
        ("twoCalls", vec![Some(0o600), Some(0o700)]),
        ("constantName", vec![Some(0o640)]),
        ("boundConstant", vec![Some(0o600)]),
        ("constantOptions", vec![None]),
        ("made", vec![None]),
        ("Store.save", vec![Some(0o600)]),
        // `mkdirSync(dir, { recursive: true })`: a folder's default.
        ("noOptions", vec![Some(0o777)]),
        ("argvMode", vec![None]),
        ("optionDefault", vec![None]),
        ("orMode", vec![None]),
        ("spreadArgs", vec![None]),
        ("computedConstant", vec![Some(0o755)]),
        ("maybeMode", vec![Some(0o666)]),
        ("sharedLet", vec![Some(0o640)]),
        ("countedLet", vec![None]),
        // Each side gives bits the other lacks (0o640 from the variable's
        // assignments, 0o004): both are read.
        ("sharedOr", vec![Some(0o644)]),
        // Issue #72 (Momus's review of PR #70): a loop's variable takes
        // every element (0o755 here) and a name declared twice the second
        // value; both had the default or the first value, below the bits
        // the original gives.
        ("loopModes", vec![None]),
        ("declaredTwice", vec![None]),
        // Review of PR #74: a shorthand property in a destructuring
        // assignment assigns the variable (`({ mode } = o)`, with a default,
        // nested); its initial 0o644 alone was the bound.
        ("shorthandSet", vec![None]),
        ("shorthandDefault", vec![None]),
        ("shorthandNested", vec![None]),
    ] {
        if bound(owner) != want {
            wrong.push((owner, bound(owner), want));
        }
    }
    assert!(wrong.is_empty(), "{wrong:?}");
    // A call that may not be fs's has none.
    assert_eq!(bound("anyMember"), [None]);
}

/// Issue #71 at the worst shapes, n = 2000: one variable assigned 2000
/// times, a chain of 2000 constants, 2000 calls naming one variable. Each
/// name is read once.
#[test]
fn mode_bounds_read_in_seconds() {
    let n = 2000;
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    std::fs::create_dir_all(&src).unwrap();
    let mut text =
        String::from("import { writeFileSync } from \"node:fs\";\n\nconst c0 = 0o600;\n");
    for i in 1..n {
        text.push_str(&format!("const c{i} = c{};\n", i - 1));
    }
    text.push_str("let m = 0o600;\nexport function grow(k: number): void {\n");
    for _ in 0..n {
        text.push_str("  if (k > 1) m = m | 0o040;\n");
    }
    text.push_str("}\nexport function chained(p: string): void {\n");
    text.push_str(&format!(
        "  writeFileSync(p, \"x\", {{ mode: c{} }});\n",
        n - 1
    ));
    text.push_str("}\nexport function many(p: string): void {\n");
    for _ in 0..n {
        text.push_str("  writeFileSync(p, \"x\", { mode: m });\n");
    }
    text.push_str("}\n");
    std::fs::write(src.join("main.ts"), text).unwrap();
    let started = std::time::Instant::now();
    let program = extract_ts(&src).unwrap();
    let took = started.elapsed();
    assert!(took.as_secs() < 60, "{took:?}");
    let bounds = |name: &str| -> BTreeSet<Option<u64>> {
        program.modules[0]
            .items
            .iter()
            .find_map(|i| match i {
                Item::Function(f) if f.name == name => {
                    Some(f.file_modes.iter().map(|r| r.bound).collect())
                }
                _ => None,
            })
            .unwrap()
    };
    // Past the depth the frontend follows, a chain has no bound; a name
    // assigned from itself has none either.
    assert_eq!(bounds("chained"), BTreeSet::from([None]));
    assert_eq!(bounds("many"), BTreeSet::from([None]));
}

/// Issue #45: a mode the frontend cannot follow, and an `fs` function not
/// called by a name it follows, are marked so that `convert` stops before
/// any model call; same-named project calls, comments and type
/// annotations are not.
#[test]
fn unknown_modes_and_unfollowed_fs_functions_stop_the_conversion() {
    let source = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/ts/modes/src/modes.ts"),
    )
    .unwrap();
    let marked: Vec<String> = program()
        .unsupported
        .iter()
        .filter(|u| {
            u.construct.starts_with(rustport::ir::FILE_MODE_UNKNOWN)
                || u.construct
                    .starts_with(rustport::ir::FILE_OPERATION_OUTSIDE_V1)
        })
        .map(|u| {
            let line = source.lines().nth(u.line as usize - 1).unwrap().trim();
            format!("{}: {line}", u.construct)
        })
        .collect();
    assert_eq!(
        marked,
        [
            "file mode source unknown (mkdirSync): mkdirSync(dir, process.argv[3]!);",
            "file mode source unknown (mkdirSync): mkdirSync(dir, { [key]: 0o700 });",
            "file mode source unknown (mkdirSync): mkdirSync(dir, {",
            "file operation outside the v1 range (fs[\"mkdirSync\"]): fs[\"mkdirSync\"](dir, { mode: 0o700 });",
            "file operation outside the v1 range (mkdirSync as a value): (0, fs.mkdirSync)(dir, { mode: 0o700 });",
            "file operation outside the v1 range (typeof mkdirSync): export function typedParameter(dir: string, mk: typeof fs.mkdirSync): void {",
            "file operation outside the v1 range (writeFileSync as a value): [writeFileSync].forEach((w) => w);",
            "file operation outside the v1 range (mkdirSync as a value): return { mkdirSync };",
            "file operation outside the v1 range (writeFileSync as a value): let w = fs.writeFileSync;",
            // Issue #47: a local, a destructured name or an `any` property
            // with a mode; the `fs` module as a value; a chain of more
            // aliases than the frontend follows. Not the type computation
            // `Parameters<typeof writeFileSync>[2]`.
            "file mode source unknown (writeFileSync): writeFileSync(path, \"x\", { mode: 0o600 });",
            "file mode source unknown (writeFileSync): writeFileSync(path, \"x\", { mode: 0o600 });",
            "file mode source unknown (writeFileSync): deps.writeFileSync(path, \"x\", { mode: 0o600 });",
            "file operation outside the v1 range (fs as a value): export function defaultFs(path: string, io = fs): void {",
            "file operation outside the v1 range (fs as a value): const f = fs;",
            "file operation outside the v1 range (fs as a value): const holder = { fs };",
            "file operation outside the v1 range (mkdirSync through more than 8 aliases): a9(dir);",
            "file mode source unknown (writeFileSync): writeFileSync(...args);",
        ]
    );
}

/// Issue #47: whether a TypeScript slot may use the runtime's write
/// functions comes from the frontend's record of the fs calls, not from
/// the source text: a project method named `writeFileSync`, a member of a
/// parameter's type or a local function of that name does not allow it; a
/// call that may be fs's does.
#[test]
fn only_recorded_fs_calls_allow_runtime_writes() {
    let refused = "파일을 바꾸는 런타임 함수를 쓸 수 없습니다";
    for ts_name in [
        "diskWrite",
        "injected",
        "Store2.save",
        "Disk.writeFileSync",
        "localWriter",
        "typedMember",
    ] {
        let body = if ts_name == "typedMember" {
            "js::rt_mkdir(path, false, None).ok();"
        } else {
            "js::rt_write_file(path, \"x\", None).ok();"
        };
        let (_, all) = check(ts_name, body);
        assert!(
            all.iter().any(|m| m.contains(refused)),
            "{ts_name}: {all:?}"
        );
    }
    let (_, all) = check("anyDeps", "js::rt_write_file(path, \"x\", None).ok();");
    assert!(all.is_empty(), "{all:?}");
    let s = skeleton();
    let slot = |name: &str| s.slots.iter().find(|x| x.ts_name == name).unwrap();
    assert!(!slot("commented").ts_source.is_empty());
    assert!(slot("commented").writes_files);
    assert!(!slot("diskWrite").writes_files);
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
