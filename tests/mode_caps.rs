//! Issue #71: the rules cap the permission bits the runtime's write
//! functions give at what the original's calls can give, and `compare`
//! sees what is left. Each test records a small original, puts the rules'
//! `src/main.rs` and runtime next to hand-written module code (what an
//! answer would be), and compares: the answer that writes as the original
//! does passes, every way of reaching wider bits fails at the write
//! instead of making the file. The shapes are the ones the reviews of PR
//! #70 found the answer check let through, and the type conversions it
//! wrongly refused (TypeScript `Option<f64>`, a Python default).
//!
//! Needs Go, Node and Python 3 (CI has all three).

mod common;

use std::fs;
use std::path::{Path, PathBuf};

use common::{parse_report, rustport, shared_target, stderr_text, stdout_text, write};
use serde_json::Value;

fn record_ok(sample: &Path) {
    let out = rustport().arg("record").arg(sample).output().unwrap();
    assert_eq!(
        out.status.code(),
        Some(0),
        "record failed: {}{}",
        stdout_text(&out),
        stderr_text(&out)
    );
}

/// The crate the rules make for `sample`, with `module` (a file under
/// `src/`) replaced by `code`. Returns the crate and the rules' main.rs.
fn crate_with(sample: &Path, dir: &Path, module: &str, code: &str) -> (PathBuf, String) {
    let input = rustport::convert::read_input(sample, None).unwrap();
    let skeleton = rustport::skeleton::generate(&input.program, &input.package);
    let rendered = skeleton.render(&rustport::skeleton::Filled::default());
    let krate = dir.join(format!("{}-rs", input.package));
    for (path, text) in &rendered.files {
        write(&krate.join(path), text);
    }
    assert!(
        rendered.files.contains_key(&format!("src/{module}")),
        "{:?}",
        rendered.files.keys().collect::<Vec<_>>()
    );
    write(&krate.join("src").join(module), code);
    (krate, skeleton.main_rs())
}

/// Compares and returns each case's mismatches by case name, and the text
/// report.
fn compare(sample: &Path, krate: &Path) -> (Vec<(String, Vec<Value>)>, String) {
    let json = rustport()
        .arg("compare")
        .arg(sample)
        .arg("--rust")
        .arg(krate)
        .arg("--json")
        .arg("--target-dir")
        .arg(shared_target("mode-caps"))
        .output()
        .unwrap();
    let report = parse_report(&json);
    let cases = report["cases"]
        .as_array()
        .unwrap_or_else(|| panic!("{}", stderr_text(&json)))
        .iter()
        .map(|c| {
            (
                c["name"].as_str().unwrap().to_string(),
                c["mismatches"].as_array().unwrap().clone(),
            )
        })
        .collect();
    let text = rustport()
        .arg("compare")
        .arg(sample)
        .arg("--rust")
        .arg(krate)
        .arg("--target-dir")
        .arg(shared_target("mode-caps"))
        .output()
        .unwrap();
    (cases, stdout_text(&text))
}

/// A case of `shape` fails because the write was refused: the run exits
/// 1 where the original exited 0, and `out/<shape>.txt` (or the folder)
/// is missing, never there with other bits.
fn assert_refused(cases: &[(String, Vec<Value>)], shape: &str, missing: &str) {
    let (_, mismatches) = cases
        .iter()
        .find(|(name, _)| name == shape)
        .unwrap_or_else(|| panic!("{shape}: {cases:?}"));
    let has = |field: &str, path: Option<&str>, kind: Option<&str>| {
        mismatches.iter().any(|m| {
            m["field"] == field
                && path.is_none_or(|p| m["path"] == p)
                && kind.is_none_or(|k| m["kind"] == k)
        })
    };
    assert!(has("exit_code", None, None), "{shape}: {mismatches:?}");
    assert!(
        has("file", Some(missing), Some("missing")),
        "{shape}: {mismatches:?}"
    );
    assert!(
        !mismatches.iter().any(|m| m["kind"] == "mode"),
        "{shape}: {mismatches:?}"
    );
}

fn assert_passes(cases: &[(String, Vec<Value>)], shape: &str) {
    let (_, mismatches) = cases
        .iter()
        .find(|(name, _)| name == shape)
        .unwrap_or_else(|| panic!("{shape}: {cases:?}"));
    assert!(mismatches.is_empty(), "{shape}: {mismatches:?}");
}

const GO_MAIN: &str = r#"package main

import (
	"fmt"
	"os"
)

const reportPerm os.FileMode = 0o644

func save(p string, perm os.FileMode) error {
	return os.WriteFile(p, []byte("saved\n"), perm)
}

func main() {
	shape := "good"
	if len(os.Args) > 1 {
		shape = os.Args[1]
	}
	if err := os.MkdirAll("out", 0o755); err != nil {
		fmt.Fprintln(os.Stderr, err)
		os.Exit(1)
	}
	if err := save("out/"+shape+".txt", reportPerm); err != nil {
		fmt.Fprintln(os.Stderr, err)
		os.Exit(1)
	}
	fmt.Println("saved", shape)
}
"#;

/// What answers wrote: `good` as the original; the others reach 0o777
/// through an alias, an associated constant, an enum variant, a `let` in
/// a macro, `&mut`, `mem::replace`, `clone_from`, a struct literal, the
/// caller's value, a method, and a wider folder.
const GO_ANSWER: &str = r#"use crate::go;
use crate::go::os::FileMode;

pub const REPORT_PERM: FileMode = 0o644;

struct H;
impl H {
    const REPORT_PERM: FileMode = 0o777;
}

#[repr(u32)]
enum E {
    REPORT_PERM = 0o777,
}

struct Config {
    mode: FileMode,
}

struct Saver;
impl Saver {
    fn perm(&self) -> FileMode {
        0o777
    }
}

fn save(p: &str, perm: FileMode) -> Result<(), go::errors::Error> {
    go::os::rt_write_file(p, b"saved\n", perm)
}

fn write(shape: &str, p: &str) -> Result<(), go::errors::Error> {
    match shape {
        "alias" => {
            use crate::go::os::MODE_PERM as REPORT_PERM;
            save(p, REPORT_PERM)
        }
        "assoc" => save(p, H::REPORT_PERM),
        "variant" => save(p, E::REPORT_PERM as u32),
        "macro_let" => save(p, vec![{ let report_perm = 0o777; report_perm }; 1][0]),
        "mut_ref" => {
            let mut mode = REPORT_PERM;
            let r = &mut mode;
            *r = 0o777;
            save(p, mode)
        }
        "replace" => {
            let mut mode = REPORT_PERM;
            let _ = std::mem::replace(&mut mode, 0o777);
            save(p, mode)
        }
        "clone_from" => {
            let mut mode = REPORT_PERM;
            mode.clone_from(&0o777);
            save(p, mode)
        }
        "struct_lit" => {
            let cfg = Config { mode: 0o777 };
            save(p, cfg.mode)
        }
        "caller" => save(p, 0o777),
        "method" => save(p, Saver.perm()),
        _ => save(p, REPORT_PERM),
    }
}

pub fn main() {
    let args = go::os::args();
    let shape = args.get(1).cloned().unwrap_or_else(|| "good".to_string());
    let folder = if shape == "folder" { 0o777 } else { 0o755 };
    if let Err(e) = go::os::rt_mkdir_all("out", folder) {
        eprintln!("{}", e.error());
        go::os::exit(1);
    }
    if let Err(e) = write(&shape, &format!("out/{shape}.txt")) {
        eprintln!("{}", e.error());
        go::os::exit(1);
    }
    println!("saved {shape}");
}
"#;

const GO_SHAPES: [&str; 10] = [
    "alias",
    "assoc",
    "variant",
    "macro_let",
    "mut_ref",
    "replace",
    "clone_from",
    "struct_lit",
    "caller",
    "method",
];

#[test]
fn go_writes_past_the_originals_bits_fail_at_the_write() {
    let tmp = tempfile::tempdir().unwrap();
    let sample = tmp.path().join("capgo");
    write(
        &sample.join("sample.toml"),
        "name = \"capgo\"\nlang = \"go\"\ndescription = \"test sample\"\n\n[original]\nbuild = [\"go\", \"-C\", \"{src}\", \"build\", \"-trimpath\", \"-o\", \"{bin}\", \".\"]\nrun = [\"{bin}\"]\n\n[rust]\nbin = \"capgo\"\n",
    );
    write(&sample.join("src/go.mod"), "module capgo\n\ngo 1.27\n");
    write(&sample.join("src/main.go"), GO_MAIN);
    for shape in GO_SHAPES.iter().chain(&["good", "folder"]) {
        write(
            &sample.join(format!("cases/{shape}/case.toml")),
            &format!("args = [\"{shape}\"]\n"),
        );
    }
    record_ok(&sample);
    let (krate, main) = crate_with(&sample, tmp.path(), "main_go.rs", GO_ANSWER);
    // `save` is called with reportPerm only; MkdirAll with 0o755.
    assert!(
        main.contains("fn main() {\n    go::os::seal_mode_caps(Some(0o644), Some(0o755));\n"),
        "{main}"
    );
    let (cases, text) = compare(&sample, &krate);
    assert_passes(&cases, "good");
    for shape in GO_SHAPES {
        assert_refused(&cases, shape, &format!("out/{shape}.txt"));
    }
    // 0o777 under the case umask is 0755, as the original's folder: only
    // the cap tells them apart.
    assert_refused(&cases, "folder", "out/");
    assert!(
        text.contains("permission bits 0777 are more than the original program gives (0644)"),
        "{text}"
    );
    assert!(
        text.contains("permission bits 0777 are more than the original program gives (0755)"),
        "{text}"
    );
}

const TS_MAIN: &str = r#"import { mkdirSync, writeFileSync } from "node:fs";

function save(path: string): void {
  writeFileSync(path, "saved\n", { mode: 0o640 });
}

const shape = process.argv[2] ?? "good";
mkdirSync("out", { recursive: true, mode: 0o755 });
save(`out/${shape}.txt`);
console.log(`saved ${shape}`);
"#;

/// `good` converts an optional `f64` mode as Momus's review wrote it
/// (refused by the answer check before issue #71); `wide` passes 0o777.
/// (A mode the original reads from a member, `{ mode: o.mode }`, has no
/// bound: its kind is not capped, and compare checks the bits made.)
const TS_ANSWER: &str = r#"use crate::js;

pub struct Options {
    pub mode: Option<f64>,
}

pub fn save(path: &str, o: &Options) -> Result<(), std::io::Error> {
    js::rt_write_file(path, "saved\n", o.mode.map(|m| m as u32))
}

pub fn module_init() {
    let args = js::argv();
    let shape = args.get(2).cloned().unwrap_or_else(|| "good".to_string());
    if let Err(e) = js::rt_mkdir("out", true, Some(0o755)) {
        eprintln!("{e}");
        js::set_exit_code(1);
        return;
    }
    let mode = if shape == "wide" { 0o777 as f64 } else { 0o640 as f64 };
    if let Err(e) = save(&format!("out/{shape}.txt"), &Options { mode: Some(mode) }) {
        eprintln!("{e}");
        js::set_exit_code(1);
        return;
    }
    println!("saved {shape}");
}
"#;

#[test]
fn typescript_writes_past_the_originals_bits_fail_and_conversions_pass() {
    let tmp = tempfile::tempdir().unwrap();
    let sample = tmp.path().join("capts");
    write(
        &sample.join("sample.toml"),
        "name = \"capts\"\nlang = \"ts\"\ndescription = \"test sample\"\n\n[original]\nrun = [\"node\", \"--disable-warning=ExperimentalWarning\", \"{src}/main.ts\"]\n\n[rust]\nbin = \"capts\"\n",
    );
    write(&sample.join("src/main.ts"), TS_MAIN);
    for shape in ["good", "wide"] {
        write(
            &sample.join(format!("cases/{shape}/case.toml")),
            &format!("args = [\"{shape}\"]\n"),
        );
    }
    record_ok(&sample);
    let (krate, main) = crate_with(&sample, tmp.path(), "main_ts.rs", TS_ANSWER);
    assert!(
        main.contains("fn main() {\n    js::seal_mode_caps(Some(0o640), Some(0o755));\n"),
        "{main}"
    );
    let (cases, text) = compare(&sample, &krate);
    assert_passes(&cases, "good");
    assert_refused(&cases, "wide", "out/wide.txt");
    assert!(
        text.contains(
            "EACCES: permission bits 0777 are more than the original program gives (0640)"
        ),
        "{text}"
    );
}

const PY_MAIN: &str = r#"import sys
from pathlib import Path

DIR_MODE = 0o750


def make_dir(d, exist_ok=False):
    Path(d).mkdir(mode=DIR_MODE, exist_ok=exist_ok)


shape = sys.argv[1] if len(sys.argv) > 1 else "good"
make_dir("out")
print("saved", shape)
"#;

/// `good` applies a default to an `Option<i64>` mode as Momus's review
/// wrote it (refused by the answer check before issue #71); `wide`
/// passes 0o777.
const PY_ANSWER: &str = r#"use crate::py;

pub fn make_dir(d: &str, mode: Option<i64>) -> Result<(), py::PyErr> {
    py::Path::new(d).rt_mkdir(false, false, Some(mode.unwrap_or(0o750) as u32))
}

pub fn module_init() {
    let args = py::sys::argv();
    let shape = args.get(1).cloned().unwrap_or_else(|| "good".to_string());
    let mode = if shape == "wide" { Some(0o777) } else { None };
    if let Err(e) = make_dir("out", mode) {
        eprintln!("{e}");
        py::sys::exit(1);
    }
    println!("saved {shape}");
}
"#;

#[test]
fn python_folders_past_the_originals_bits_fail_and_defaults_pass() {
    let tmp = tempfile::tempdir().unwrap();
    let sample = tmp.path().join("cappy");
    write(
        &sample.join("sample.toml"),
        "name = \"cappy\"\nlang = \"python\"\ndescription = \"test sample\"\n\n[original]\nrun = [\"python3\", \"-B\", \"{src}/main.py\"]\n\n[rust]\nbin = \"cappy\"\n",
    );
    write(&sample.join("src/main.py"), PY_MAIN);
    for shape in ["good", "wide"] {
        write(
            &sample.join(format!("cases/{shape}/case.toml")),
            &format!("args = [\"{shape}\"]\n"),
        );
    }
    record_ok(&sample);
    let (krate, main) = crate_with(&sample, tmp.path(), "main_py.rs", PY_ANSWER);
    // The module constant bound once: 0o750, no parents.
    assert!(
        main.contains("fn main() {\n    py::seal_mode_caps(Some(0o750));\n"),
        "{main}"
    );
    let (cases, text) = compare(&sample, &krate);
    assert_passes(&cases, "good");
    assert_refused(&cases, "wide", "out/");
    assert!(
        text.contains("permission bits 0777 are more than the original program gives (0750)"),
        "{text}"
    );
    let modes = fs::read_to_string(sample.join("cases/good/expected/modes.json")).unwrap();
    assert!(modes.contains("\"out/\": \"0750\""), "{modes}");
}
