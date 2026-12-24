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

/// A sample in `root/<name>` of language `lang` (`ts`, `python`) with one
/// case `good` (with its `inputs`), recorded.
fn one_case_sample(
    root: &Path,
    name: &str,
    lang: &str,
    run: &str,
    file: &str,
    text: &str,
    inputs: &[(&str, &str)],
) -> PathBuf {
    let sample = root.join(name);
    write(
        &sample.join("sample.toml"),
        &format!(
            "name = \"{name}\"\nlang = \"{lang}\"\ndescription = \"test sample\"\n\n[original]\nrun = {run}\n\n[rust]\nbin = \"{name}\"\n"
        ),
    );
    write(&sample.join("src").join(file), text);
    write(&sample.join("cases/good/case.toml"), "args = [\"good\"]\n");
    for (path, text) in inputs {
        write(&sample.join("cases/good/input").join(path), text);
    }
    record_ok(&sample);
    sample
}

const TS_RUN: &str = "[\"node\", \"--disable-warning=ExperimentalWarning\", \"{src}/main.ts\"]";

/// Issue #72, Momus's review of PR #70: a loop's variable takes every
/// element, so its bound is not the default for a declaration without a
/// value (0o666, below the 0755 file this makes).
const TS_LOOP: &str = r#"import { mkdirSync, writeFileSync } from "node:fs";

const shape = process.argv[2] ?? "good";
mkdirSync("out", { recursive: true, mode: 0o755 });
for (const mode of [0o755, 0o644]) {
  writeFileSync(`out/${shape}-${mode.toString(8)}.txt`, "x\n", { mode });
}
console.log(`saved ${shape}`);
"#;

const TS_LOOP_ANSWER: &str = r#"use crate::js;

pub fn module_init() {
    let args = js::argv();
    let shape = args.get(2).cloned().unwrap_or_else(|| "good".to_string());
    if let Err(e) = js::rt_mkdir("out", true, Some(0o755)) {
        eprintln!("{e}");
        js::set_exit_code(1);
        return;
    }
    for mode in [0o755u32, 0o644] {
        if let Err(e) = js::rt_write_file(&format!("out/{shape}-{mode:o}.txt"), "x\n", Some(mode)) {
            eprintln!("{e}");
            js::set_exit_code(1);
            return;
        }
    }
    println!("saved {shape}");
}
"#;

/// Issue #72, Momus's review of PR #70: a parameter that shadows a module
/// constant of its name (`mode = 0o700` beside `def make(d, mode=0o755)`)
/// leaves the constant out, so the folder's bound is not 0o700.
const PY_SHADOW: &str = r#"import sys
from pathlib import Path

mode = 0o700


def make(d, mode=0o755):
    Path(d).mkdir(mode=mode)


shape = sys.argv[1] if len(sys.argv) > 1 else "good"
make("out")
print("saved", shape)
"#;

const PY_SHADOW_ANSWER: &str = r#"use crate::py;

pub fn make(d: &str, mode: Option<i64>) -> Result<(), py::PyErr> {
    py::Path::new(d).rt_mkdir(false, false, Some(mode.unwrap_or(0o755) as u32))
}

pub fn module_init() {
    let args = py::sys::argv();
    let shape = args.get(1).cloned().unwrap_or_else(|| "good".to_string());
    if let Err(e) = make("out", None) {
        eprintln!("{e}");
        py::sys::exit(1);
    }
    println!("saved {shape}");
}
"#;

#[test]
fn the_reviews_originals_pass_with_the_right_answer() {
    let tmp = tempfile::tempdir().unwrap();
    let sample = one_case_sample(tmp.path(), "loopts", "ts", TS_RUN, "main.ts", TS_LOOP, &[]);
    let modes = fs::read_to_string(sample.join("cases/good/expected/modes.json")).unwrap();
    assert!(modes.contains("\"out/good-755.txt\": \"0755\""), "{modes}");
    let (krate, main) = crate_with(&sample, tmp.path(), "main_ts.rs", TS_LOOP_ANSWER);
    assert!(
        main.contains("fn main() {\n    js::seal_mode_caps(None, Some(0o755));\n"),
        "{main}"
    );
    let (cases, text) = compare(&sample, &krate);
    assert_passes(&cases, "good");
    assert!(text.contains("1/1"), "{text}");

    let sample = one_case_sample(
        tmp.path(),
        "shadowpy",
        "python",
        "[\"python3\", \"-B\", \"{src}/main.py\"]",
        "main.py",
        PY_SHADOW,
        &[],
    );
    let modes = fs::read_to_string(sample.join("cases/good/expected/modes.json")).unwrap();
    assert!(modes.contains("\"out/\": \"0755\""), "{modes}");
    let (krate, main) = crate_with(&sample, tmp.path(), "main_py.rs", PY_SHADOW_ANSWER);
    assert!(
        main.contains("fn main() {\n    py::seal_mode_caps(None);\n"),
        "{main}"
    );
    let (cases, _) = compare(&sample, &krate);
    assert_passes(&cases, "good");
}

/// Issue #72's safety net: when a recorded case made something with a bit
/// the computed cap lacks (here a hand-edited `modes.json`, as a frontend
/// that counted too few bits would leave), `convert` lifts that kind's cap
/// before sealing it, says so, and goes on. A case's own input file the
/// original rewrites keeps the input's bits (0644, past the 0o600 cap):
/// no call gave them, so it lifts nothing.
#[test]
fn convert_lifts_a_cap_a_recorded_case_passes() {
    let tmp = tempfile::tempdir().unwrap();
    let sample = one_case_sample(
        tmp.path(),
        "liftts",
        "ts",
        TS_RUN,
        "main.ts",
        "import { writeFileSync } from \"node:fs\";\n\nwriteFileSync(\"out.txt\", \"x\\n\", { mode: 0o600 });\nwriteFileSync(\"keep.txt\", \"y\\n\", { mode: 0o600 });\nconsole.log(\"saved\");\n",
        &[("keep.txt", "x\n")],
    );
    let modes = sample.join("cases/good/expected/modes.json");
    let recorded = fs::read_to_string(&modes).unwrap();
    assert!(
        recorded.contains("\"keep.txt\": \"0644\"") && recorded.contains("\"out.txt\": \"0600\""),
        "{recorded}"
    );
    let out = tmp.path().join("skeleton");
    let run = |out: &Path| {
        rustport()
            .arg("convert")
            .arg(&sample)
            .arg("--skeleton-only")
            .arg("--out")
            .arg(out)
            .arg("--target-dir")
            .arg(shared_target("mode-caps"))
            .output()
            .unwrap()
    };
    // As recorded: the cap the rules computed, nothing lifted.
    let kept = run(&out);
    assert!(
        kept.status.success(),
        "{}{}",
        stdout_text(&kept),
        stderr_text(&kept)
    );
    let main = fs::read_to_string(out.join("src/main.rs")).unwrap();
    assert!(main.contains("js::seal_mode_caps(Some(0o600), "), "{main}");
    let report: Value = serde_json::from_str(
        &fs::read_to_string(out.join(rustport::convert::REPORT_FILE)).unwrap(),
    )
    .unwrap();
    assert!(report.get("mode_caps_widened").is_none(), "{report}");

    // Review of PR #74: the net reads the bits the original asked for,
    // recorded with umask 0. A group write bit the case umask hides
    // (0o620 is 0600 on disk) lifts the cap; modes.json is not read.
    let requested = sample.join("cases/good/expected/requested_modes.json");
    let asked = fs::read_to_string(&requested).unwrap();
    assert_eq!(
        asked,
        "{\n  \"keep.txt\": \"0644\",\n  \"out.txt\": \"0600\"\n}\n"
    );
    fs::write(
        &requested,
        asked.replace("\"out.txt\": \"0600\"", "\"out.txt\": \"0620\""),
    )
    .unwrap();
    let lifted_by = |out: &Path, bits: &str| {
        let lifted = run(out);
        assert!(
            lifted.status.success(),
            "{}{}",
            stdout_text(&lifted),
            stderr_text(&lifted)
        );
        let note = format!(
            "케이스 good에서 원본이 out.txt에 요청한 권한 {bits}가 규칙이 계산한 파일 권한 상한 0600보다 넓어 파일에는 상한을 두지 않습니다(issue #72)"
        );
        assert!(
            stdout_text(&lifted).contains(&note),
            "{}",
            stdout_text(&lifted)
        );
        let main = fs::read_to_string(out.join("src/main.rs")).unwrap();
        assert!(main.contains("js::seal_mode_caps(None, "), "{main}");
        let report: Value = serde_json::from_str(
            &fs::read_to_string(out.join(rustport::convert::REPORT_FILE)).unwrap(),
        )
        .unwrap();
        assert_eq!(report["mode_caps_widened"], serde_json::json!([note]));
    };
    lifted_by(&tmp.path().join("lifted"), "0620");
    // A recording from before requested_modes.json: modes.json is read.
    fs::remove_file(&requested).unwrap();
    fs::write(
        &modes,
        recorded.replace("\"out.txt\": \"0600\"", "\"out.txt\": \"0644\""),
    )
    .unwrap();
    lifted_by(&tmp.path().join("older"), "0644");
}

/// Review of PR #74 (Momus): a TypeScript original asks for 0o664 through
/// a shorthand destructuring assignment (`({ mode } = o)`). The case umask
/// records 0644, the bits it asked for are recorded apart (0664), the
/// frontend gives the call no bound, and the right answer passes.
const TS_SHORTHAND: &str = r#"import { writeFileSync } from "node:fs";

function save(path: string, o: { mode: number }): void {
  let mode = 0o644;
  ({ mode } = o);
  writeFileSync(path, "x\n", { mode });
}

save("out.txt", { mode: 0o664 });
console.log("saved");
"#;

const TS_SHORTHAND_ANSWER: &str = r#"use crate::js;

pub fn module_init() {
    let mode: u32 = 0o664;
    if let Err(e) = js::rt_write_file("out.txt", "x\n", Some(mode)) {
        eprintln!("{e}");
        js::set_exit_code(1);
        return;
    }
    println!("saved");
}
"#;

#[test]
fn the_pr74_reviews_originals_pass_with_the_right_answer() {
    let tmp = tempfile::tempdir().unwrap();
    let sample = one_case_sample(
        tmp.path(),
        "shortts",
        "ts",
        TS_RUN,
        "main.ts",
        TS_SHORTHAND,
        &[],
    );
    let expected = sample.join("cases/good/expected");
    assert_eq!(
        fs::read_to_string(expected.join("modes.json")).unwrap(),
        "{\n  \"out.txt\": \"0644\"\n}\n"
    );
    assert_eq!(
        fs::read_to_string(expected.join("requested_modes.json")).unwrap(),
        "{\n  \"out.txt\": \"0664\"\n}\n"
    );
    let (krate, main) = crate_with(&sample, tmp.path(), "main_ts.rs", TS_SHORTHAND_ANSWER);
    assert!(
        main.contains("fn main() {\n    js::seal_mode_caps(None, "),
        "{main}"
    );
    let (cases, _) = compare(&sample, &krate);
    assert_passes(&cases, "good");
    // `record --check` runs the umask 0 run again and finds the same bits,
    // and a stored value that differs fails it.
    let check = |want: Option<i32>| {
        let out = rustport()
            .arg("record")
            .arg(&sample)
            .arg("--check")
            .output()
            .unwrap();
        assert_eq!(
            out.status.code(),
            want,
            "{}{}",
            stdout_text(&out),
            stderr_text(&out)
        );
        stdout_text(&out)
    };
    check(Some(0));
    fs::write(
        expected.join("requested_modes.json"),
        "{\n  \"out.txt\": \"0666\"\n}\n",
    )
    .unwrap();
    let text = check(Some(1));
    assert!(
        text.contains("umask 0으로 실행해 원본이 요청한 권한이 저장된 기록과 다릅니다: 저장 {out.txt 0666}, 실행 {out.txt 0664}"),
        "{text}"
    );
    // Issue #146: the stored paths are the sample's, and one of them could
    // break the line or turn it around.
    fs::write(
        expected.join("requested_modes.json"),
        "{\n  \"a\\nb\\u202ec\": \"0600\",\n  \"out.txt\": \"0664\"\n}\n",
    )
    .unwrap();
    let text = check(Some(1));
    assert!(
        text.contains("다릅니다: 저장 {a\\nb\\u{202e}c 0600, out.txt 0664}, 실행 {out.txt 0664}"),
        "{text}"
    );
}

/// Review of PR #74 (Argus) and issue #79: Linux gives a folder made in a
/// setgid folder setgid (0o2000) whatever the program asked. The case
/// folder drops it, so under a setgid cache folder the original's
/// `MkdirAll("out", 0o755)` records 0755 in both files, byte for byte what
/// a plain cache folder records, and the folder cap stays 0o755. (The
/// net's mask, which leaves setgid out, is pinned by the unit test of
/// `mode_caps::widen`.)
#[test]
fn a_setgid_folder_around_the_case_keeps_the_folder_cap() {
    use std::os::unix::fs::PermissionsExt;
    let tmp = tempfile::tempdir().unwrap();
    let sample = tmp.path().join("gidgo");
    write(
        &sample.join("sample.toml"),
        "name = \"gidgo\"\nlang = \"go\"\ndescription = \"test sample\"\n\n[original]\nbuild = [\"go\", \"-C\", \"{src}\", \"build\", \"-trimpath\", \"-o\", \"{bin}\", \".\"]\nrun = [\"{bin}\"]\n\n[rust]\nbin = \"gidgo\"\n",
    );
    write(&sample.join("src/go.mod"), "module gidgo\n\ngo 1.27\n");
    write(
        &sample.join("src/main.go"),
        "package main\n\nimport (\n\t\"fmt\"\n\t\"os\"\n)\n\nfunc main() {\n\tif err := os.MkdirAll(\"out\", 0o755); err != nil {\n\t\tfmt.Println(err)\n\t\tos.Exit(1)\n\t}\n\tif err := os.WriteFile(\"out/r.txt\", []byte(\"x\\n\"), 0o644); err != nil {\n\t\tfmt.Println(err)\n\t\tos.Exit(1)\n\t}\n\tfmt.Println(\"saved\")\n}\n",
    );
    write(&sample.join("cases/good/case.toml"), "args = []\n");
    // Issue #79: the case folder drops the setgid it gets from the cache
    // folder, so a recording under a setgid cache folder is the same as
    // one under a plain cache folder (before, both files had `2755`).
    let record_under = |mode: u32| {
        let cache = tmp.path().join(format!("cache-{mode:o}"));
        fs::create_dir(&cache).unwrap();
        fs::set_permissions(&cache, fs::Permissions::from_mode(mode)).unwrap();
        let out = rustport()
            .arg("record")
            .arg(&sample)
            .env("XDG_CACHE_HOME", &cache)
            .output()
            .unwrap();
        assert_eq!(
            out.status.code(),
            Some(0),
            "{}{}",
            stdout_text(&out),
            stderr_text(&out)
        );
        let expected = sample.join("cases/good/expected");
        ["modes.json", "requested_modes.json"]
            .map(|file| fs::read_to_string(expected.join(file)).unwrap())
    };
    let plain = record_under(0o755);
    let setgid = record_under(0o2775);
    assert_eq!(setgid, plain);
    for text in &setgid {
        assert!(text.contains("\"out/\": \"0755\""), "{text}");
    }
    // `record --check` under the other cache folder agrees too.
    let check = rustport()
        .arg("record")
        .arg(&sample)
        .arg("--check")
        .env("XDG_CACHE_HOME", tmp.path().join("cache-755"))
        .output()
        .unwrap();
    assert_eq!(check.status.code(), Some(0), "{}", stdout_text(&check));
    let skeleton = tmp.path().join("skeleton");
    let run = rustport()
        .arg("convert")
        .arg(&sample)
        .arg("--skeleton-only")
        .arg("--out")
        .arg(&skeleton)
        .arg("--target-dir")
        .arg(shared_target("mode-caps"))
        .output()
        .unwrap();
    assert!(
        run.status.success(),
        "{}{}",
        stdout_text(&run),
        stderr_text(&run)
    );
    let main = fs::read_to_string(skeleton.join("src/main.rs")).unwrap();
    assert!(
        main.contains("go::os::seal_mode_caps(Some(0o644), Some(0o755));"),
        "{main}"
    );
    assert!(!stdout_text(&run).contains("상한을 두지 않습니다"));
}

/// Issue #79: a Go original that makes a sticky folder
/// (`os.ModeSticky|0o755`, recorded 1755) gets a folder cap of 0o1755, in
/// the Unix bits the recordings and the runtime both use, and the safety
/// net leaves it (before, the cap was Go's 1<<20|0o755 and the recorded
/// 0o1000 lifted it).
#[test]
fn a_go_sticky_folder_keeps_its_cap() {
    let tmp = tempfile::tempdir().unwrap();
    let sample = tmp.path().join("stickygo");
    write(
        &sample.join("sample.toml"),
        "name = \"stickygo\"\nlang = \"go\"\ndescription = \"test sample\"\n\n[original]\nbuild = [\"go\", \"-C\", \"{src}\", \"build\", \"-trimpath\", \"-o\", \"{bin}\", \".\"]\nrun = [\"{bin}\"]\n\n[rust]\nbin = \"stickygo\"\n",
    );
    write(&sample.join("src/go.mod"), "module stickygo\n\ngo 1.27\n");
    write(
        &sample.join("src/main.go"),
        "package main\n\nimport (\n\t\"fmt\"\n\t\"os\"\n)\n\nfunc main() {\n\tif err := os.Mkdir(\"shared\", os.ModeSticky|0o755); err != nil {\n\t\tfmt.Println(err)\n\t\tos.Exit(1)\n\t}\n\tfmt.Println(\"made\")\n}\n",
    );
    write(&sample.join("cases/good/case.toml"), "args = []\n");
    record_ok(&sample);
    let requested =
        fs::read_to_string(sample.join("cases/good/expected/requested_modes.json")).unwrap();
    assert!(requested.contains("\"shared/\": \"1755\""), "{requested}");
    let skeleton = tmp.path().join("skeleton");
    let run = rustport()
        .arg("convert")
        .arg(&sample)
        .arg("--skeleton-only")
        .arg("--out")
        .arg(&skeleton)
        .arg("--target-dir")
        .arg(shared_target("mode-caps"))
        .output()
        .unwrap();
    assert!(
        run.status.success(),
        "{}{}",
        stdout_text(&run),
        stderr_text(&run)
    );
    let main = fs::read_to_string(skeleton.join("src/main.rs")).unwrap();
    assert!(
        main.contains("go::os::seal_mode_caps(Some(0o0), Some(0o1755));"),
        "{main}"
    );
    assert!(!stdout_text(&run).contains("상한을 두지 않습니다"));
}

/// Review of PR #74 (Momus): `consts.DIR_MODE = 0o775` in main.py rebinds
/// the other module's constant. CPython makes the folder 0775 (0755 under
/// the case umask); the rules keep the constant in shared state instead
/// of a `const` that would keep 0o755, and seal no folder cap.
#[test]
fn a_constant_another_module_rebinds_stays_shared_and_uncapped() {
    let tmp = tempfile::tempdir().unwrap();
    // The other module first: one_case_sample records at once.
    write(
        &tmp.path().join("rebindpy/src/consts.py"),
        "from pathlib import Path\n\nDIR_MODE = 0o755\n\n\ndef make(d):\n    Path(d).mkdir(mode=DIR_MODE)\n",
    );
    let sample = one_case_sample(
        tmp.path(),
        "rebindpy",
        "python",
        "[\"python3\", \"-B\", \"{src}/main.py\"]",
        "main.py",
        "import consts\n\nconsts.DIR_MODE = 0o775\nconsts.make(\"out\")\nprint(\"saved\")\n",
        &[],
    );
    let expected = sample.join("cases/good/expected");
    assert!(
        fs::read_to_string(expected.join("modes.json"))
            .unwrap()
            .contains("\"out/\": \"0755\"")
    );
    assert!(
        fs::read_to_string(expected.join("requested_modes.json"))
            .unwrap()
            .contains("\"out/\": \"0775\"")
    );
    let input = rustport::convert::read_input(&sample, None).unwrap();
    let skeleton = rustport::skeleton::generate(&input.program, &input.package);
    let rendered = skeleton.render(&rustport::skeleton::Filled::default());
    let consts = &rendered.files["src/consts.rs"];
    assert!(!consts.contains("pub const DIR_MODE"), "{consts}");
    assert!(consts.contains("DIR_MODE_STATE"), "{consts}");
    assert!(
        skeleton
            .main_rs()
            .contains("fn main() {\n    py::seal_mode_caps(None);\n"),
        "{}",
        skeleton.main_rs()
    );
}
