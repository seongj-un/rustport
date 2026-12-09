//! Shapes from real projects (issues #24 and #27): imports written as
//! bundlers resolve them, and local time in reached and unreached code.
//!
//! Needs `npm ci --prefix frontends/ts` (CI does it).

use std::fs;
use std::path::Path;

use rustport::frontend::extract_ts;

fn write(root: &Path, rel: &str, text: &str) {
    let path = root.join(rel);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

/// A project with extensionless, folder and `.js` imports, local time in a
/// callback the top level passes (reached) and in functions nothing calls.
fn project(src: &Path) {
    write(
        src,
        "main.ts",
        "import { twice } from \"./lib/math\";\nimport { label } from \"./lib\";\nimport { stamp } from \"./util/time.js\";\n\nfunction unused(): number {\n  return new Date().getFullYear();\n}\n\nfunction hours(ms: number): number {\n  return new Date(ms).getHours();\n}\n\nconst items = [1, 2].map(hours);\nconsole.log(twice(21), label(), stamp(0), items, new Date(0).toISOString(), Date.UTC(2024, 0, 1));\n",
    );
    write(
        src,
        "lib/math.ts",
        "export function twice(n: number): number {\n  return n * 2;\n}\n",
    );
    write(
        src,
        "lib/index.ts",
        "export function label(): string {\n  return \"x\";\n}\n",
    );
    write(
        src,
        "util/time.ts",
        "export function stamp(ms: number): string {\n  return new Date(ms).toISOString();\n}\n\nexport function local(): string {\n  return new Date(2024, 0, 1).toLocaleDateString();\n}\n",
    );
}

#[test]
fn imports_resolve_like_a_bundler() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    project(&src);
    let program = extract_ts(&src).unwrap_or_else(|e| panic!("{e:?}"));
    let main = program.module("main.ts").unwrap();
    let files: Vec<(&str, Option<&str>)> = main
        .imports
        .iter()
        .map(|i| (i.from.as_str(), i.file.as_deref()))
        .collect();
    assert_eq!(
        files,
        [
            ("./lib/math", Some("lib/math.ts")),
            ("./lib", Some("lib/index.ts")),
            ("./util/time.js", Some("util/time.ts")),
        ]
    );
    // Every import names a module, so the skeleton orders them.
    let skeleton = rustport::skeleton::generate(&program, "real");
    let names: Vec<&str> = skeleton
        .modules
        .iter()
        .map(|m| m.ts_file.as_str())
        .collect();
    assert!(
        names.iter().position(|f| *f == "lib/math.ts") < names.iter().position(|f| *f == "main.ts"),
        "{names:?}"
    );
}

#[test]
fn an_import_of_no_source_file_keeps_no_file() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    write(
        &src,
        "main.ts",
        "import { twice } from \"./lib/missing\";\nconsole.log(twice(2));\n",
    );
    let program = extract_ts(&src).unwrap_or_else(|e| panic!("{e:?}"));
    let import = &program.module("main.ts").unwrap().imports[0];
    assert_eq!(import.file, None);
    assert!(
        program
            .unsupported
            .iter()
            .any(|u| u.construct == "import of a file that is not a .ts source" && u.line == 1),
        "{:?}",
        program.unsupported
    );
    // The skeleton no longer panics on it (convert stops before, with a
    // usage error; tests/cli.rs).
    let _ = rustport::skeleton::generate(&program, "missing");
}

/// `umask` that sets a mask is outside v1 however it is reached (issue
/// #29): on the global `process`, on a default or namespace import of
/// `node:process`, imported by name, or taken out of `process`. Reading it
/// (`umask()`) and a project object's `umask` are not.
#[test]
fn every_form_of_umask_is_found() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    write(
        &src,
        "main.ts",
        r#"import { umask } from "node:process";
import * as proc from "node:process";
import nodeProcess from "node:process";
import { writeSync } from "node:fs";

function masks(): number {
  const { umask: takeMask } = process;
  umask(0o022);
  proc.umask(0o027);
  nodeProcess.umask(0o077);
  takeMask(0o002);
  process.umask(0o007);
  return process.umask() + umask() + proc.umask();
}

function local(): number {
  const process = { umask: (m?: number) => m ?? 0 };
  return process.umask(0o777);
}

writeSync(1, String(masks() + local()) + "\n");
"#,
    );
    let program = extract_ts(&src).unwrap_or_else(|e| panic!("{e:?}"));
    let lines: Vec<u32> = program
        .unsupported
        .iter()
        .filter(|u| u.construct == "file operation outside the v1 range (process.umask)")
        .map(|u| u.line)
        .collect();
    assert_eq!(lines, [8, 9, 10, 11, 12], "{:?}", program.unsupported);
    // `writeSync(1, ...)` is standard output, not a file operation.
    assert!(
        !program
            .unsupported
            .iter()
            .any(|u| u.construct.contains("writeSync")),
        "{:?}",
        program.unsupported
    );
}

#[test]
fn local_time_is_outside_v1_where_the_entry_reaches_it() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    project(&src);
    let program = extract_ts(&src).unwrap_or_else(|e| panic!("{e:?}"));
    let marked: Vec<(&str, u32, &str)> = program
        .unsupported
        .iter()
        .filter(|u| u.construct.starts_with(rustport::ir::LOCAL_TIME_OUTSIDE_V1))
        .map(|u| (u.file.as_str(), u.line, u.construct.as_str()))
        .collect();
    // `hours` runs: the top level passes it to `map`.
    assert_eq!(
        marked,
        [(
            "main.ts",
            10,
            "local time outside the v1 range (Date.getHours)"
        )]
    );
    // `unused` and `local` never run: notes, no stop. `new Date(ms)`,
    // `toISOString` and `Date.UTC` are UTC: nothing.
    let notes: Vec<&String> = program
        .notes
        .iter()
        .filter(|n| n.contains("지역 시각"))
        .collect();
    assert_eq!(notes.len(), 4, "{:?}", program.notes);
    for want in [
        "main.ts:6: Date.getFullYear",
        "main.ts:6: new Date()",
        "util/time.ts:6: Date.toLocaleDateString",
        "util/time.ts:6: new Date(year, month, ...)",
    ] {
        assert!(
            notes.iter().any(|n| n.starts_with(want)),
            "{want}: {notes:?}"
        );
    }
}
