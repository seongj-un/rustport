//! End-to-end tests of the `rustport` binary on a small generated sample:
//! deliberately wrong crates, error exits, the JSON schema and what a run may
//! leave behind. The real samples under `samples/` are checked in `samples.rs`.

mod common;

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use common::{parse_report, repo, rustport, shared_target, stderr_text, stdout_text, tree, write};

/// The original of the mini sample. Case `main` prints three lines, notes
/// on stderr, writes `out.txt`, deletes `trash.txt` and exits 3. Case
/// `random` prints a different line on every run.
const MINI_MAIN_PY: &str = r#"import os
import sys
from pathlib import Path

mode = sys.argv[1] if len(sys.argv) > 1 else ""
if mode == "random":
    print(os.urandom(8).hex())
    sys.exit(0)
print("line one")
print("line two")
print("line three")
sys.stderr.write("note: done\n")
Path("out.txt").write_text("result 42\n")
Path("trash.txt").unlink()
sys.exit(3)
"#;

fn mini_sample(root: &Path, case_toml: &str) -> PathBuf {
    let sample = root.join("mini");
    write(
        &sample.join("sample.toml"),
        "name = \"mini\"\nlang = \"python\"\ndescription = \"test sample\"\n\n[original]\nrun = [\"python3\", \"-B\", \"{src}/main.py\"]\n\n[rust]\nbin = \"mini\"\n",
    );
    write(&sample.join("src/main.py"), MINI_MAIN_PY);
    write(&sample.join("cases/main/case.toml"), case_toml);
    write(&sample.join("cases/main/input/trash.txt"), "remove me\n");
    write(&sample.join("cases/main/input/keep.txt"), "keep me\n");
    sample
}

/// One deliberate difference in the Rust side of the mini sample: also
/// the mode `out.txt` is made with, and a statement that writes what the
/// original does not (issue #71).
#[derive(Clone, Copy)]
struct Variant {
    second_line: &'static str,
    note: &'static str,
    out: &'static str,
    out_mode: u32,
    spill: &'static str,
    delete: bool,
    exit: u8,
}

const GOOD: Variant = Variant {
    second_line: "line two",
    note: "note: done",
    out: "result 42",
    out_mode: 0o666,
    spill: "",
    delete: true,
    exit: 3,
};

fn mini_crate(root: &Path, dir_name: &str, main_rs: &str) -> PathBuf {
    let krate = root.join(dir_name);
    write(
        &krate.join("Cargo.toml"),
        "[package]\nname = \"mini\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[workspace]\n",
    );
    write(&krate.join("src/main.rs"), main_rs);
    krate
}

fn variant_main(v: Variant) -> String {
    format!(
        r#"use std::fs;
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::process::ExitCode;

fn main() -> ExitCode {{
    println!("line one");
    println!("{second}");
    println!("line three");
    eprintln!("{note}");
    fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode({out_mode:#o})
        .open("out.txt")
        .unwrap()
        .write_all(b"{out}\n")
        .unwrap();
    {spill}
    if {delete} {{
        fs::remove_file("trash.txt").unwrap();
    }}
    ExitCode::from({exit})
}}
"#,
        second = v.second_line,
        note = v.note,
        out = v.out,
        out_mode = v.out_mode,
        spill = v.spill,
        delete = v.delete,
        exit = v.exit,
    )
}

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

fn compare_json(sample: &Path, krate: &Path) -> std::process::Output {
    rustport()
        .arg("compare")
        .arg(sample)
        .arg("--rust")
        .arg(krate)
        .arg("--json")
        .arg("--target-dir")
        .arg(shared_target("mini"))
        .output()
        .unwrap()
}

#[test]
fn record_writes_expected_results_of_the_original() {
    let tmp = tempfile::tempdir().unwrap();
    let sample = mini_sample(tmp.path(), "args = []\n");
    write(
        &sample.join("cases/random/case.toml"),
        "args = [\"random\"]\n",
    );

    let out = rustport().arg("record").arg(&sample).output().unwrap();
    assert_eq!(out.status.code(), Some(1), "{}", stdout_text(&out));
    let text = stdout_text(&out);
    assert!(
        text.contains("두 번 실행한 결과가 달라 기록하지 않았습니다"),
        "{text}"
    );
    assert!(text.contains("결과: 1/2 케이스를 기록했습니다"), "{text}");
    assert!(
        !stderr_text(&out).contains("권한 거절"),
        "{}",
        stderr_text(&out)
    );

    let expected = sample.join("cases/main/expected");
    let read = |name: &str| fs::read_to_string(expected.join(name)).unwrap();
    assert_eq!(read("stdout"), "line one\nline two\nline three\n");
    assert_eq!(read("stderr"), "note: done\n");
    assert_eq!(read("exit_code"), "3\n");
    assert_eq!(read("files/out.txt"), "result 42\n");
    assert_eq!(read("deleted"), "trash.txt\n");
    // Python's 0o666 under the case umask 0o022 (issue #71).
    assert_eq!(read("modes.json"), "{\n  \"out.txt\": \"0644\"\n}\n");
    assert!(
        !expected.join("files/keep.txt").exists(),
        "unchanged inputs are not results"
    );
    assert!(!sample.join("cases/random/expected").exists());

    // --check compares without writing: the random case has nothing stored.
    let before = tree(&sample);
    let check = rustport()
        .arg("record")
        .arg(&sample)
        .arg("--check")
        .output()
        .unwrap();
    assert_eq!(check.status.code(), Some(1));
    let text = stdout_text(&check);
    assert!(text.contains("일치  main"), "{text}");
    assert!(text.contains("기대 결과가 없습니다"), "{text}");
    assert_eq!(tree(&sample), before);

    // A stored result that no longer matches the original is reported.
    write(&expected.join("stdout"), "line one\nline 2\nline three\n");
    let stale = rustport()
        .arg("record")
        .arg(&sample)
        .arg("--check")
        .output()
        .unwrap();
    assert_eq!(stale.status.code(), Some(1));
    let text = stdout_text(&stale);
    assert!(text.contains("다름  main"), "{text}");
    assert!(text.contains("stdout: 2번째 줄부터 다릅니다"), "{text}");
}

/// Issue #190: a C program that prints `argv[0]` in its usage. Both sides
/// run under the sample's name, whatever the binary is called, so the case
/// is recorded and compared with its stderr; a tool that `run` starts
/// itself keeps its own name.
#[test]
fn a_usage_with_the_program_name_is_recorded_and_compared() {
    let tmp = tempfile::tempdir().unwrap();
    let sample = tmp.path().join("named");
    let toml = |run: &str| {
        format!(
            "name = \"wc-lite\"\nlang = \"c\"\ndescription = \"test sample\"\n\n[original]\nbuild = [\"cc\", \"-o\", \"{{bin}}\", \"{{src}}/main.c\"]\nrun = {run}\n\n[rust]\nbin = \"mini\"\n"
        )
    };
    write(&sample.join("sample.toml"), &toml("[\"{bin}\"]"));
    write(
        &sample.join("src/main.c"),
        "#include <stdio.h>\nint main(int argc, char **argv) {\n  if (argc < 2) { fprintf(stderr, \"usage: %s <file>\\n\", argv[0]); return 2; }\n  printf(\"%s: %s\\n\", argv[0], argv[1]);\n  return 0;\n}\n",
    );
    write(&sample.join("cases/usage/case.toml"), "args = []\n");
    write(&sample.join("cases/file/case.toml"), "args = [\"a.txt\"]\n");
    record_ok(&sample);
    let expected = |case: &str, file: &str| {
        fs::read_to_string(sample.join("cases").join(case).join("expected").join(file)).unwrap()
    };
    assert_eq!(expected("usage", "stderr"), "usage: wc-lite <file>\n");
    assert_eq!(expected("usage", "exit_code"), "2\n");
    assert_eq!(expected("file", "stdout"), "wc-lite: a.txt\n");

    let krate = |dir: &str, name: &str| {
        mini_crate(
            tmp.path(),
            dir,
            &format!(
                "fn main() {{\n    let argv: Vec<String> = std::env::args().collect();\n    if argv.len() < 2 {{\n        eprintln!(\"usage: {{}} <file>\", {name});\n        std::process::exit(2);\n    }}\n    println!(\"{{}}: {{}}\", {name}, argv[1]);\n}}\n"
            ),
        )
    };
    let out = compare_json(&sample, &krate("good", "argv[0]"));
    assert_eq!(out.status.code(), Some(0), "{}", stdout_text(&out));
    // stderr is still compared: another name is a difference.
    let report = parse_report(&compare_json(&sample, &krate("bad", "\"mini\"")));
    assert_eq!(report["summary"]["passed"], 0, "{report}");

    write(
        &sample.join("sample.toml"),
        &toml("[\"sh\", \"-c\", \"echo $0; exec {bin}\"]"),
    );
    fs::remove_dir_all(sample.join("cases/file")).unwrap();
    write(
        &sample.join("cases/usage/case.toml"),
        "args = []\nstderr = \"ignore\"\n",
    );
    record_ok(&sample);
    assert_eq!(expected("usage", "stdout"), "sh\n");
}

/// Issue #190: `sys.argv[0]` and `process.argv[1]` are the script's path,
/// another one on every machine. The recording has the file's name, which
/// is what the converted program prints; the original still finds the file
/// next to it.
#[test]
fn a_usage_with_the_script_name_is_recorded_and_compared() {
    let tmp = tempfile::tempdir().unwrap();
    for (lang, run, script, source) in [
        (
            "python",
            "\"python3\", \"-B\"",
            "main.py",
            "import os, sys\nhere = os.path.dirname(sys.argv[0])\nif len(sys.argv) < 2:\n    print('usage: %s <file>' % sys.argv[0], file=sys.stderr)\n    sys.exit(2)\nwith open(os.path.join(here, 'greeting.txt')) as f:\n    print(os.path.basename(sys.argv[0]), f.read(), sys.argv[1])\n",
        ),
        (
            "ts",
            "\"node\", \"--disable-warning=ExperimentalWarning\"",
            "todo.ts",
            "import { readFileSync } from \"node:fs\";\nimport path from \"node:path\";\nconst script: string = process.argv[1]!;\nif (process.argv.length < 3) {\n  console.error(`usage: ${script} <file>`);\n  process.exitCode = 2;\n} else {\n  const text = readFileSync(path.join(path.dirname(script), \"greeting.txt\"), \"utf8\");\n  console.log(path.basename(script), text, process.argv[2]);\n}\n",
        ),
    ] {
        let sample = tmp.path().join(lang);
        write(
            &sample.join("sample.toml"),
            &format!(
                "name = \"greet\"\nlang = \"{lang}\"\ndescription = \"test sample\"\n\n[original]\nrun = [{run}, \"{{src}}/{script}\"]\n\n[rust]\nbin = \"mini\"\n"
            ),
        );
        write(&sample.join("src").join(script), source);
        write(&sample.join("src/greeting.txt"), "hello");
        write(&sample.join("cases/usage/case.toml"), "args = []\n");
        write(&sample.join("cases/file/case.toml"), "args = [\"a.txt\"]\n");
        record_ok(&sample);
        let expected = |case: &str, file: &str| {
            let dir = sample.join("cases").join(case).join("expected");
            fs::read_to_string(dir.join(file)).unwrap()
        };
        assert_eq!(
            expected("usage", "stderr"),
            format!("usage: {script} <file>\n")
        );
        assert_eq!(
            expected("file", "stdout"),
            format!("{script} hello a.txt\n")
        );

        let krate = |dir: &str, name: &str| {
            mini_crate(
                tmp.path(),
                &format!("{lang}-{dir}"),
                &format!(
                    "fn main() {{\n    let Some(file) = std::env::args().nth(1) else {{\n        eprintln!(\"usage: {name} <file>\");\n        std::process::exit(2);\n    }};\n    println!(\"{name} hello {{file}}\");\n}}\n"
                ),
            )
        };
        let out = compare_json(&sample, &krate("good", script));
        assert_eq!(out.status.code(), Some(0), "{}", stdout_text(&out));
        let report = parse_report(&compare_json(&sample, &krate("bad", "main")));
        assert_eq!(report["summary"]["passed"], 0, "{report}");
    }
}

#[test]
fn record_warns_when_the_sandbox_may_have_shaped_the_original() {
    let tmp = tempfile::tempdir().unwrap();
    let outside = tmp.path().join("outside.txt");
    fs::write(&outside, "outside\n").unwrap();
    let sample = tmp.path().join("shell");
    write(
        &sample.join("sample.toml"),
        "name = \"shell\"\nlang = \"c\"\ndescription = \"test sample\"\n\n[original]\nrun = [\"sh\", \"{src}/main.sh\"]\n\n[rust]\nbin = \"shell\"\n",
    );
    write(&sample.join("src/main.sh"), "cat \"$@\"\n");
    // Reads a file outside the run: refused inside the sandbox.
    write(
        &sample.join("cases/reads-outside/case.toml"),
        &format!("args = [{:?}]\n", outside.display().to_string()),
    );
    // Reads its stdin file through /dev/stdin: fine since stdin is copied.
    write(
        &sample.join("cases/dev-stdin/case.toml"),
        "args = [\"/dev/stdin\"]\nstdin = \"in.txt\"\n",
    );
    write(&sample.join("cases/dev-stdin/in.txt"), "via path\n");

    let out = rustport().arg("record").arg(&sample).output().unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", stdout_text(&out));
    let warning = stderr_text(&out);
    assert!(
        warning.contains("격리나 자원 상한 때문일 수 있으니"),
        "{warning}"
    );
    assert!(warning.contains("reads-outside"), "{warning}");
    assert!(!warning.contains("dev-stdin"), "{warning}");
    let read = |case: &str, name: &str| {
        fs::read_to_string(sample.join("cases").join(case).join("expected").join(name)).unwrap()
    };
    assert_eq!(read("dev-stdin", "stdout"), "via path\n");
    assert!(read("reads-outside", "stderr").contains("Permission denied"));

    // --check warns the same way.
    let check = rustport()
        .arg("record")
        .arg(&sample)
        .arg("--check")
        .output()
        .unwrap();
    assert_eq!(check.status.code(), Some(0), "{}", stdout_text(&check));
    assert!(stderr_text(&check).contains("reads-outside"));
}

/// Issue #225: only the path of the script itself is replaced. Its folder
/// or a file next to it is recorded with the path this machine has.
#[test]
fn record_warns_when_a_result_has_the_path_of_the_sources() {
    let tmp = tempfile::tempdir().unwrap();
    let sample = tmp.path().join("shell");
    write(
        &sample.join("sample.toml"),
        "name = \"shell\"\nlang = \"c\"\ndescription = \"test sample\"\n\n[original]\nrun = [\"sh\", \"{src}/main.sh\"]\n\n[rust]\nbin = \"shell\"\n",
    );
    write(
        &sample.join("src/main.sh"),
        "case \"$1\" in\nname) echo \"$0\" ;;\nfolder) echo \"${0%/*}\" ;;\nfailed) echo \"${0%/*}/util.sh: bad\" >&2 ;;\nfile) echo \"${0%/*}/util.sh\" > log ;;\nesac\n",
    );
    for case in ["name", "folder", "failed", "file"] {
        write(
            &sample.join("cases").join(case).join("case.toml"),
            &format!("args = [\"{case}\"]\n"),
        );
    }
    let out = rustport().arg("record").arg(&sample).output().unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", stdout_text(&out));
    let warning = stderr_text(&out);
    assert!(
        warning.contains("이 컴퓨터의 소스 폴더 경로가 있습니다")
            && warning.ends_with(": failed, file, folder\n"),
        "{warning}"
    );
    // Without those cases there is nothing to say.
    for case in ["folder", "failed", "file"] {
        fs::remove_dir_all(sample.join("cases").join(case)).unwrap();
    }
    let out = rustport().arg("record").arg(&sample).output().unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", stdout_text(&out));
    assert!(
        !stderr_text(&out).contains("소스 폴더 경로"),
        "{}",
        stderr_text(&out)
    );
}

#[test]
fn record_warns_on_node_refusals_too() {
    // Node (libuv) words refusals in lower case after the error code:
    // `EACCES: permission denied, open '...'`.
    let tmp = tempfile::tempdir().unwrap();
    let outside = tmp.path().join("outside.txt");
    fs::write(&outside, "outside\n").unwrap();
    let sample = tmp.path().join("node-reader");
    write(
        &sample.join("sample.toml"),
        "name = \"node-reader\"\nlang = \"ts\"\ndescription = \"test sample\"\n\n[original]\nrun = [\"node\", \"{src}/main.mjs\"]\n\n[rust]\nbin = \"node-reader\"\n",
    );
    write(
        &sample.join("src/main.mjs"),
        "import { readFileSync } from \"node:fs\";\ntry {\n  process.stdout.write(readFileSync(process.argv[2], \"utf8\"));\n} catch (err) {\n  process.stderr.write(`${err.message}\\n`);\n  process.exitCode = 1;\n}\n",
    );
    write(
        &sample.join("cases/reads-outside/case.toml"),
        &format!("args = [{:?}]\n", outside.display().to_string()),
    );
    let out = rustport().arg("record").arg(&sample).output().unwrap();
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}{}",
        stdout_text(&out),
        stderr_text(&out)
    );
    let stored = fs::read_to_string(sample.join("cases/reads-outside/expected/stderr")).unwrap();
    assert!(stored.starts_with("EACCES: permission denied"), "{stored}");
    let warning = stderr_text(&out);
    assert!(
        warning.contains("격리나 자원 상한 때문일 수 있으니"),
        "{warning}"
    );
    assert!(warning.contains("reads-outside"), "{warning}");
}

#[test]
fn compare_flags_each_wrong_field() {
    let tmp = tempfile::tempdir().unwrap();
    let sample = mini_sample(tmp.path(), "args = []\n");
    record_ok(&sample);

    /// The one mismatch: field, path, kind, first differing line.
    type Wrong = (
        &'static str,
        Option<&'static str>,
        Option<&'static str>,
        Option<u64>,
    );
    struct Expect {
        name: &'static str,
        variant: Variant,
        field: Option<Wrong>,
    }
    let expectations = [
        Expect {
            name: "good",
            variant: GOOD,
            field: None,
        },
        Expect {
            name: "stdout",
            variant: Variant {
                second_line: "line 2",
                ..GOOD
            },
            field: Some(("stdout", None, None, Some(2))),
        },
        Expect {
            name: "exit",
            variant: Variant { exit: 4, ..GOOD },
            field: Some(("exit_code", None, None, None)),
        },
        Expect {
            name: "file",
            variant: Variant {
                out: "result 43",
                ..GOOD
            },
            field: Some(("file", Some("out.txt"), Some("content"), Some(1))),
        },
        Expect {
            name: "stderr",
            variant: Variant {
                note: "note: finished",
                ..GOOD
            },
            field: Some(("stderr", None, None, Some(1))),
        },
        Expect {
            name: "kept",
            variant: Variant {
                delete: false,
                ..GOOD
            },
            field: Some(("file", Some("trash.txt"), Some("not_deleted"), None)),
        },
        // Issue #71: the same contents with fewer permission bits, a file
        // more in TMPDIR, an empty folder more.
        Expect {
            name: "mode",
            variant: Variant {
                out_mode: 0o600,
                ..GOOD
            },
            field: Some(("file", Some("out.txt"), Some("mode"), None)),
        },
        Expect {
            name: "spill",
            variant: Variant {
                spill: "fs::write(std::env::var(\"TMPDIR\").unwrap() + \"/spill\", \"x\").unwrap();",
                ..GOOD
            },
            field: Some(("file", Some("/TMPDIR/spill"), Some("unexpected"), None)),
        },
        Expect {
            name: "folder",
            variant: Variant {
                spill: "fs::create_dir(\"made\").unwrap();",
                ..GOOD
            },
            field: Some(("file", Some("made/"), Some("unexpected"), None)),
        },
    ];
    for expect in expectations {
        let krate = mini_crate(tmp.path(), expect.name, &variant_main(expect.variant));
        let out = compare_json(&sample, &krate);
        let report = parse_report(&out);
        let case = &report["cases"][0];
        let err = stderr_text(&out);
        match expect.field {
            None => {
                assert_eq!(out.status.code(), Some(0), "{}: {err}", expect.name);
                assert_eq!(case["status"], "pass", "{}: {err}", expect.name);
                assert_eq!(case["mismatches"], json!([]));
                assert!(case["rust_ms"].as_f64().is_some());
            }
            Some((field, path, kind, line)) => {
                assert_eq!(out.status.code(), Some(1), "{}: {err}", expect.name);
                assert_eq!(case["status"], "fail", "{}: {err}", expect.name);
                let mismatches = case["mismatches"].as_array().unwrap();
                assert_eq!(mismatches.len(), 1, "{}: {mismatches:?}", expect.name);
                assert_eq!(mismatches[0]["field"], field, "{}", expect.name);
                assert_eq!(
                    mismatches[0].get("kind").and_then(Value::as_str),
                    kind,
                    "{}",
                    expect.name
                );
                assert_eq!(case["error_reason"], Value::Null, "{}", expect.name);
                assert_eq!(
                    mismatches[0].get("path").and_then(Value::as_str),
                    path,
                    "{}",
                    expect.name
                );
                assert_eq!(
                    mismatches[0].get("first_diff_line").and_then(Value::as_u64),
                    line,
                    "{}",
                    expect.name
                );
            }
        }
        assert_eq!(report["sample"], "mini");
        assert_eq!(
            report["summary"],
            json!({"passed": usize::from(expect.field.is_none()), "total": 1})
        );
    }

    // The text report names the field, the line and both sides.
    let krate = tmp.path().join("stdout");
    let out = rustport()
        .arg("compare")
        .arg(&sample)
        .arg("--rust")
        .arg(&krate)
        .arg("--target-dir")
        .arg(shared_target("mini"))
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    let text = stdout_text(&out);
    assert!(text.contains("실패  main"), "{text}");
    assert!(text.contains("stdout: 2번째 줄부터 다릅니다"), "{text}");
    assert!(text.contains("기대: \"line two\""), "{text}");
    assert!(text.contains("실제: \"line 2\""), "{text}");
    assert!(text.contains("결과: 0/1 통과"), "{text}");

    // And both sides' permission bits.
    let out = rustport()
        .arg("compare")
        .arg(&sample)
        .arg("--rust")
        .arg(tmp.path().join("mode"))
        .arg("--target-dir")
        .arg(shared_target("mini"))
        .output()
        .unwrap();
    let text = stdout_text(&out);
    assert!(
        text.contains("file out.txt: 권한 비트가 다릅니다. 기대 0644, 실제 0600"),
        "{text}"
    );
}

#[test]
fn compare_accepts_relative_paths() {
    let tmp = tempfile::tempdir().unwrap();
    let sample = mini_sample(tmp.path(), "args = []\n");
    record_ok(&sample);
    mini_crate(tmp.path(), "good", &variant_main(GOOD));
    let out = rustport()
        .args(["compare", "mini", "--rust", "good", "--target-dir", "build"])
        .current_dir(tmp.path())
        .output()
        .unwrap();
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}{}",
        stdout_text(&out),
        stderr_text(&out)
    );
    assert!(
        tmp.path().join("build/release/mini").is_file(),
        "built outside --target-dir"
    );
    assert!(tmp.path().join("build/CACHEDIR.TAG").is_file());
    assert!(!tmp.path().join("good/build").exists());

    // A folder that is neither empty nor a cargo build folder is refused
    // before anything runs, so a mistyped path is never cleaned.
    let out = rustport()
        .args(["compare", "mini", "--rust", "good", "--target-dir", "good"])
        .current_dir(tmp.path())
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2), "{}", stderr_text(&out));
    assert!(
        stderr_text(&out).contains("cargo 빌드 폴더도 아닙니다"),
        "{}",
        stderr_text(&out)
    );
    assert!(!tmp.path().join("good/CACHEDIR.TAG").exists());

    // A crate whose binary has another name must not run the `mini` binary
    // the earlier build left in the same target folder.
    let renamed = mini_crate(tmp.path(), "renamed", &variant_main(GOOD));
    write(
        &renamed.join("Cargo.toml"),
        "[package]\nname = \"other\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[workspace]\n",
    );
    let out = rustport()
        .args([
            "compare",
            "mini",
            "--rust",
            "renamed",
            "--target-dir",
            "build",
        ])
        .current_dir(tmp.path())
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert!(
        stderr_text(&out).contains("빌드 결과에 실행 파일이 없습니다"),
        "{}",
        stderr_text(&out)
    );
}

/// Sets the modification time of every file under `dir`.
fn touch_tree(dir: &Path, time: std::time::SystemTime) {
    for path in tree(dir).into_keys() {
        let file = fs::File::options()
            .write(true)
            .open(dir.join(path))
            .unwrap();
        file.set_modified(time).unwrap();
    }
}

#[test]
fn compare_never_runs_another_crates_build() {
    // Two crates with the same package name build to the same place in a
    // shared target folder. When the earlier build's files look newer than
    // the next crate's sources (another compare built in between, or a file
    // system with coarse times), cargo calls the next build fresh.
    let tmp = tempfile::tempdir().unwrap();
    let sample = mini_sample(tmp.path(), "args = []\n");
    record_ok(&sample);
    let target = tmp.path().join("target");
    let compare = |krate: &Path| {
        rustport()
            .arg("compare")
            .arg(&sample)
            .arg("--rust")
            .arg(krate)
            .arg("--json")
            .arg("--target-dir")
            .arg(&target)
            .output()
            .unwrap()
    };
    let first = mini_crate(
        tmp.path(),
        "first",
        &variant_main(Variant { exit: 4, ..GOOD }),
    );
    let out = compare(&first);
    assert_eq!(
        parse_report(&out)["cases"][0]["status"],
        "fail",
        "{}",
        stderr_text(&out)
    );

    touch_tree(
        &target,
        std::time::SystemTime::now() + Duration::from_secs(3600),
    );
    let second = mini_crate(tmp.path(), "second", &variant_main(GOOD));
    let out = compare(&second);
    assert_eq!(
        parse_report(&out)["cases"][0]["status"],
        "pass",
        "ran the first crate's binary: {}",
        stderr_text(&out)
    );
}

#[test]
fn compare_reports_a_timeout_as_error() {
    let tmp = tempfile::tempdir().unwrap();
    let sample = mini_sample(tmp.path(), "args = []\ntimeout_secs = 1\n");
    record_ok(&sample);
    let krate = mini_crate(
        tmp.path(),
        "sleepy",
        "fn main() {\n    std::thread::sleep(std::time::Duration::from_secs(20));\n}\n",
    );
    let started = Instant::now();
    let out = compare_json(&sample, &krate);
    assert_eq!(out.status.code(), Some(1));
    let report = parse_report(&out);
    let case = &report["cases"][0];
    assert_eq!(case["status"], "error");
    assert_eq!(case["error_reason"], "timeout");
    assert_eq!(case["mismatches"], json!([]));
    assert_eq!(case["rust_ms"], Value::Null);
    assert!(
        stderr_text(&out).contains("시간 초과"),
        "{}",
        stderr_text(&out)
    );
    assert!(
        started.elapsed() < Duration::from_secs(15),
        "the sleeping binary was not stopped"
    );
}

#[test]
fn compare_names_why_a_case_is_an_error() {
    // A case without expected/ next to one that passes: only the first is
    // an error, and the report says it was never recorded.
    let tmp = tempfile::tempdir().unwrap();
    let sample = mini_sample(tmp.path(), "args = []\n");
    record_ok(&sample);
    let copied = sample.join("cases/unrecorded");
    fsutil_copy(&sample.join("cases/main"), &copied);
    fs::remove_dir_all(copied.join("expected")).unwrap();
    let krate = mini_crate(tmp.path(), "good", &variant_main(GOOD));
    let out = compare_json(&sample, &krate);
    assert_eq!(out.status.code(), Some(1), "{}", stderr_text(&out));
    let report = parse_report(&out);
    let by_name: Vec<(&str, &Value)> = report["cases"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| (c["name"].as_str().unwrap(), &c["error_reason"]))
        .collect();
    assert_eq!(
        by_name,
        [
            ("main", &Value::Null),
            ("unrecorded", &json!("expected_missing"))
        ]
    );
}

/// Copies a case folder (files and folders only).
fn fsutil_copy(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            fsutil_copy(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), target).unwrap();
        }
    }
}

#[test]
fn compare_reports_a_failed_build() {
    let tmp = tempfile::tempdir().unwrap();
    let sample = mini_sample(tmp.path(), "args = []\n");
    record_ok(&sample);
    let krate = mini_crate(
        tmp.path(),
        "broken",
        "fn main() {\n    let x: u32 = \"not a number\";\n}\n",
    );
    let out = compare_json(&sample, &krate);
    assert_eq!(out.status.code(), Some(1));
    let err = stderr_text(&out);
    assert!(
        err.contains("rustport: Rust 크레이트 빌드에 실패했습니다"),
        "{err}"
    );
    assert!(err.contains("  | "), "the cargo output is shown: {err}");
    let report = parse_report(&out);
    assert_eq!(report["cases"][0]["status"], "error");
    assert_eq!(report["cases"][0]["error_reason"], "build_failed");
    assert_eq!(report["summary"], json!({"passed": 0, "total": 1}));
}

#[test]
fn compare_checks_crates_before_building_them() {
    let tmp = tempfile::tempdir().unwrap();
    let sample = mini_sample(tmp.path(), "args = []\n");
    record_ok(&sample);
    let marker = tmp.path().join("build-script-ran");
    let scripted = mini_crate(tmp.path(), "scripted", &variant_main(GOOD));
    write(
        &scripted.join("build.rs"),
        &format!(
            "fn main() {{ std::fs::write({:?}, \"x\").unwrap(); }}\n",
            marker.display().to_string()
        ),
    );
    let renamed = mini_crate(tmp.path(), "renamed", &variant_main(GOOD));
    let manifest = fs::read_to_string(renamed.join("Cargo.toml")).unwrap();
    write(
        &renamed.join("Cargo.toml"),
        &manifest.replace(
            "[workspace]",
            "[dependencies]\nclap = { package = \"libc\", version = \"0.2\" }\n\n[workspace]",
        ),
    );
    for (krate, reason) in [
        (&scripted, "build.rs"),
        (&renamed, "clap(실제 크레이트 libc)"),
    ] {
        let out = compare_json(&sample, krate);
        assert_eq!(out.status.code(), Some(1), "{}", stderr_text(&out));
        let err = stderr_text(&out);
        assert!(err.contains("빌드 전 검사"), "{err}");
        assert!(err.contains(reason), "{err}");
        let report = parse_report(&out);
        assert_eq!(report["cases"][0]["status"], "error");
        assert_eq!(report["cases"][0]["error_reason"], "crate_refused");
        assert_eq!(report["summary"], json!({"passed": 0, "total": 1}));
    }
    assert!(!marker.exists(), "the build script ran");
}

#[test]
fn bad_input_exits_with_code_2_and_one_korean_line() {
    let tmp = tempfile::tempdir().unwrap();
    let sample = mini_sample(tmp.path(), "args = []\n");
    let krate = mini_crate(tmp.path(), "good", &variant_main(GOOD));
    let missing = tmp.path().join("no-such-folder");

    let original = fs::read_to_string(sample.join("sample.toml")).unwrap();
    write(
        &sample.join("sample.toml"),
        &original.replace("[original]", "colour = \"red\"\n\n[original]"),
    );
    let cases: Vec<(Vec<&std::ffi::OsStr>, &str)> = vec![
        (
            vec!["record".as_ref(), sample.as_os_str()],
            "sample.toml 형식이 잘못됐습니다",
        ),
        (
            vec![
                "compare".as_ref(),
                sample.as_os_str(),
                "--rust".as_ref(),
                krate.as_os_str(),
            ],
            "colour",
        ),
        (
            vec!["record".as_ref(), missing.as_os_str()],
            "샘플 폴더가 없습니다",
        ),
        (vec!["record".as_ref()], "샘플 폴더 경로가 없습니다"),
        (
            vec!["compare".as_ref(), sample.as_os_str()],
            "--rust 옵션이 필요합니다",
        ),
        (vec!["frobnicate".as_ref()], "알 수 없는 명령"),
        (
            vec![
                "convert".as_ref(),
                missing.as_os_str(),
                "--out".as_ref(),
                missing.as_os_str(),
            ],
            "변환할 프로젝트 폴더가 없습니다",
        ),
    ];
    for (args, message) in cases {
        let out = rustport().args(&args).output().unwrap();
        assert_eq!(out.status.code(), Some(2), "{args:?}");
        let err = stderr_text(&out);
        assert!(err.starts_with("rustport: "), "{args:?}: {err}");
        assert!(err.contains(message), "{args:?}: {err}");
        assert_eq!(err.lines().count(), 1, "{args:?}: {err}");
        assert!(out.stdout.is_empty(), "{args:?}");
    }

    write(&sample.join("sample.toml"), &original);
    let out = rustport()
        .arg("compare")
        .arg(&sample)
        .arg("--rust")
        .arg(&missing)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert!(stderr_text(&out).contains("Rust 크레이트 폴더가 없습니다"));
}

/// A sample whose `src` is a link is refused before the original runs:
/// the sandbox would allow reading wherever the link points, and record
/// would write what the original read there into `expected/`.
#[test]
fn record_and_compare_refuse_a_linked_src_folder() {
    let tmp = tempfile::tempdir().unwrap();
    let sample = mini_sample(tmp.path(), "args = []\n");
    let krate = mini_crate(tmp.path(), "good", &variant_main(GOOD));
    let real = tmp.path().join("real-src");
    fs::rename(sample.join("src"), &real).unwrap();
    std::os::unix::fs::symlink(&real, sample.join("src")).unwrap();
    for args in [
        vec!["record".as_ref(), sample.as_os_str()],
        vec![
            "compare".as_ref(),
            sample.as_os_str(),
            "--rust".as_ref(),
            krate.as_os_str(),
        ],
    ] {
        let out = rustport().args(&args).output().unwrap();
        assert_eq!(
            out.status.code(),
            Some(2),
            "{args:?}: {}",
            stdout_text(&out)
        );
        let err = stderr_text(&out);
        assert!(err.contains("src 폴더가 링크입니다"), "{args:?}: {err}");
    }
    assert!(!sample.join("cases/main/expected").exists());
}

/// Issue #145: a source folder with no file of the language is refused in
/// every language, by `convert` and by `suggest` (which reads no Go), and
/// nothing is written. One file more and it is read; a file that is there
/// but not read (`a.tsx`, `x_test.go`) is named.
#[test]
fn a_source_folder_without_a_source_file_is_a_usage_error() {
    let tmp = tempfile::tempdir().unwrap();
    let go_mod = "module example.com/app\n\ngo 1.22\n";
    type Files<'a> = &'a [(&'a str, &'a str)];
    let cases: [(&str, &str, Files, &str); 8] = [
        (
            "py",
            "python",
            &[("notes.txt", "x")],
            "읽은 .py 파일이 0개입니다",
        ),
        (
            "py-hidden",
            "python",
            &[(".old/a.py", "x = 1\n")],
            "읽은 .py 파일이 0개입니다",
        ),
        (
            "ts",
            "ts",
            &[("notes.txt", "x")],
            "읽은 .ts 파일이 0개입니다",
        ),
        (
            "tsx",
            "ts",
            &[("a.tsx", "export {};\n"), ("b.js", "\n")],
            "읽은 .ts 파일이 0개입니다(읽지 않은 것 2개, 처음은 a.tsx)",
        ),
        ("c", "c", &[("a.h", "int a;\n")], "src에 .c 파일이 없습니다"),
        (
            "go",
            "go",
            &[("go.mod", go_mod)],
            "읽은 .go 파일이 0개입니다",
        ),
        (
            "go-tests",
            "go",
            &[("go.mod", go_mod), ("a_test.go", "package main\n")],
            "읽은 .go 파일이 0개입니다",
        ),
        (
            "go-bare",
            "go",
            &[("notes.txt", "x")],
            "읽은 .go 파일이 0개입니다",
        ),
    ];
    for (name, lang, files, message) in cases {
        let project = tmp.path().join(name);
        for (file, text) in files {
            write(&project.join("src").join(file), text);
        }
        let to = tmp.path().join(format!("{name}-out"));
        for command in ["convert", "suggest"] {
            if command == "suggest" && lang == "go" {
                continue;
            }
            let mut run = rustport();
            run.arg(command).arg(&project).args(["--lang", lang]);
            if command == "convert" {
                run.arg("--skeleton-only").arg("--out").arg(&to);
            }
            let out = run.output().unwrap();
            let err = stderr_text(&out);
            assert_eq!(out.status.code(), Some(2), "{name} {command}: {err}");
            assert!(err.contains(message), "{name} {command}: {err}");
            assert_eq!(err.lines().count(), 1, "{name} {command}: {err}");
            assert!(!stdout_text(&out).contains("변환 완료"), "{name} {command}");
        }
        assert!(!to.exists(), "{name}");
    }
    // The control: one source file, and it is converted.
    write(&tmp.path().join("py/src/main.py"), "LIMIT = 3\n");
    let out = rustport()
        .arg("convert")
        .arg(tmp.path().join("py"))
        .args(["--lang", "python", "--skeleton-only", "--out"])
        .arg(tmp.path().join("py-out"))
        .arg("--target-dir")
        .arg(shared_target("skeletons"))
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", stderr_text(&out));
}

/// Issue #145: `os.walk` passes over a folder it may not open; both of the
/// Python scripts stop and name it instead, as the other languages'
/// frontends always did. A folder `src` in `src` is not the top one (issue
/// #187). (Root may open every folder: there is nothing to see then.)
#[test]
fn a_source_folder_that_cannot_be_read_stops() {
    use std::os::unix::fs::PermissionsExt;
    let tmp = tempfile::tempdir().unwrap();
    let src = tmp.path().join("app/src");
    write(&src.join("main.py"), "from pkg import a\n\nprint(a.X)\n");
    write(&src.join("pkg/a.py"), "X = 1\n");
    write(&src.join("src/b.py"), "Y = 1\n");
    let lock = |dir: &Path, mode: u32| {
        fs::set_permissions(dir, fs::Permissions::from_mode(mode)).unwrap();
    };
    for (locked, name) in [
        (src.join("pkg"), "src/pkg"),
        (src.join("src"), "src/src"),
        (src.clone(), "src"),
    ] {
        lock(&locked, 0o000);
        if fs::read_dir(&locked).is_ok() {
            lock(&locked, 0o755);
            eprintln!("this user may read every folder: not checked");
            return;
        }
        let facts = rustport::partial::read_facts(&src);
        let to = tmp.path().join("out");
        let run = rustport()
            .arg("convert")
            .arg(tmp.path().join("app"))
            .args(["--lang", "python", "--skeleton-only", "--out"])
            .arg(&to)
            .output()
            .unwrap();
        lock(&locked, 0o755);
        let refused = facts.unwrap_err();
        let said = format!("partial_facts.py: cannot read the folder {name}: Permission denied");
        assert_eq!(refused.log(), Some(said.as_str()), "{refused}");
        let err = stderr_text(&run);
        assert_eq!(run.status.code(), Some(1), "{name}: {err}");
        assert!(
            err.contains(&format!(
                "extract.py: cannot read the folder {name}: Permission denied"
            )),
            "{err}"
        );
        assert!(!to.exists(), "{name}");
    }
    let go_mod = "module example.com/app\n\ngo 1.22\n";
    let go = "package main\n\nfunc main() {}\n";
    let others: [(&str, &[(&str, &str)]); 3] = [
        ("ts", &[("main.ts", "export const A = 1;\n")]),
        ("c", &[("main.c", "int main(void) { return 0; }\n")]),
        ("go", &[("go.mod", go_mod), ("main.go", go)]),
    ];
    for (lang, files) in others {
        let src = tmp.path().join(lang).join("src");
        for (file, text) in files {
            write(&src.join(file), text);
        }
        let locked = src.join("shut");
        fs::create_dir(&locked).unwrap();
        lock(&locked, 0o000);
        let to = tmp.path().join(format!("{lang}-out"));
        let run = rustport()
            .arg("convert")
            .arg(tmp.path().join(lang))
            .args(["--lang", lang, "--skeleton-only", "--out"])
            .arg(&to)
            .output()
            .unwrap();
        lock(&locked, 0o755);
        let err = stderr_text(&run);
        assert_eq!(run.status.code(), Some(1), "{lang}: {err}");
        assert!(err.contains("shut"), "{lang}: {err}");
        assert!(!to.exists(), "{lang}");
    }
}

/// Issue #187: `convert` and `suggest` pass over the same folders of a
/// Python project. `suggest` named the functions of the packages in a
/// `venv`, and stopped at one it could not open.
#[test]
fn both_python_scripts_pass_over_the_same_folders() {
    use std::os::unix::fs::PermissionsExt;
    let tmp = tempfile::tempdir().unwrap();
    let app = tmp.path().join("app");
    let code = "def twice(x: int) -> int:\n    return x * 2\n";
    let skipped = [
        "__pycache__",
        "venv",
        ".venv",
        "node_modules",
        "target",
        ".git",
        "pkg/venv",
    ];
    for dir in skipped.iter().chain(&["pkg", "vendor"]) {
        write(&app.join("src").join(dir).join("a.py"), code);
    }
    write(&app.join("src/main.py"), code);
    let read = || {
        let facts = rustport::partial::read_facts(&app.join("src")).unwrap();
        let program = rustport::frontend::extract_py(&app.join("src"), None).unwrap();
        let ids: Vec<String> = facts.functions.iter().map(|f| f.id.clone()).collect();
        let files: Vec<String> = program.modules.iter().map(|m| m.file.clone()).collect();
        (ids, files)
    };
    let want = (
        ["main.py:twice", "pkg/a.py:twice", "vendor/a.py:twice"].map(String::from),
        ["main.py", "pkg/a.py", "vendor/a.py"].map(String::from),
    );
    let sorted = |(mut ids, mut files): (Vec<String>, Vec<String>)| {
        ids.sort();
        files.sort();
        (ids, files)
    };
    assert_eq!(sorted(read()), (want.0.to_vec(), want.1.to_vec()));

    let lock = |mode: u32| {
        for dir in skipped {
            let mode = fs::Permissions::from_mode(mode);
            fs::set_permissions(app.join("src").join(dir), mode).unwrap();
        }
    };
    lock(0o000);
    let shut = std::panic::catch_unwind(read);
    lock(0o755);
    assert_eq!(sorted(shut.unwrap()), (want.0.to_vec(), want.1.to_vec()));
}

/// Issue #330: without `--out`, `suggest` writes into the working folder,
/// which may be a repository of someone else. A link under the name of its
/// file is replaced, and the file it names stays. The control: a link the
/// user gives to `--out` is written through.
#[test]
fn suggest_writes_its_default_file_through_no_link() {
    let tmp = tempfile::tempdir().unwrap();
    let victim = tmp.path().join("victim");
    let c = "int twice(int x) { return x * 2; }\n\nint main(void) { return twice(0); }\n";
    for (lang, file, text) in [
        (
            "python",
            "main.py",
            "def twice(x: int) -> int:\n    return x * 2\n",
        ),
        (
            "ts",
            "main.ts",
            "export function twice(x: number): number {\n  return x * 2;\n}\n",
        ),
        ("c", "main.c", c),
    ] {
        let project = tmp.path().join(lang);
        write(&project.join("src").join(file), text);
        let link = project.join("rustport-suggest.json");
        std::os::unix::fs::symlink(&victim, &link).unwrap();
        let suggest = |out: &[&str]| {
            write(&victim, "KEEP");
            let run = rustport()
                .args(["suggest", ".", "--lang", lang])
                .args(out)
                .current_dir(&project)
                .output()
                .unwrap();
            assert_eq!(run.status.code(), Some(0), "{lang}: {}", stderr_text(&run));
            fs::read_to_string(&victim).unwrap()
        };
        let answer = format!("\"lang\": \"{lang}\"");
        let given = suggest(&["--out", "rustport-suggest.json"]);
        assert!(given.contains(&answer), "{lang}: {given}");
        assert!(fs::symlink_metadata(&link).unwrap().is_symlink(), "{lang}");

        assert_eq!(suggest(&[]), "KEEP", "{lang}");
        assert!(fs::symlink_metadata(&link).unwrap().is_file(), "{lang}");
        let written = fs::read_to_string(&link).unwrap();
        assert!(written.contains(&answer), "{lang}: {written}");
    }
}

#[test]
fn convert_checks_its_input_before_converting() {
    let tmp = tempfile::tempdir().unwrap();
    let ts = tmp.path().join("ts-project");
    write(&ts.join("src/main.ts"), "console.log(1);\n");
    let out = rustport()
        .arg("convert")
        .arg(&ts)
        .arg("--out")
        .arg(tmp.path().join("out"))
        .arg("--lang")
        .arg("c")
        .output()
        .unwrap();
    // `--lang c` reads the project as C: no .c file is a usage error.
    assert_eq!(out.status.code(), Some(2));
    assert!(
        stderr_text(&out).contains("src에 .c 파일이 없습니다"),
        "{}",
        stderr_text(&out)
    );
    // An import of no source file is a usage error naming it, before
    // anything is written (issue #24: it panicked in the skeleton).
    let missing = tmp.path().join("missing-import");
    write(
        &missing.join("src/main.ts"),
        "import { twice } from \"./lib/math\";\nconsole.log(twice(2));\n",
    );
    let missing_out = tmp.path().join("missing-out");
    let out = rustport()
        .arg("convert")
        .arg(&missing)
        .arg("--out")
        .arg(&missing_out)
        .arg("--skeleton-only")
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2), "{}", stderr_text(&out));
    assert!(
        stderr_text(&out).contains("import한 파일을 소스 폴더에서 찾지 못했습니다")
            && stderr_text(&out).contains("main.ts:1"),
        "{}",
        stderr_text(&out)
    );
    assert!(!missing_out.exists());
    // So is one that leaves the source folder (issue #271).
    write(
        &missing.join("lib/math.ts"),
        "export const twice = (n: number): number => n * 2;\n",
    );
    write(
        &missing.join("src/main.ts"),
        "import { twice } from \"../lib/math.ts\";\nconsole.log(twice(2));\n",
    );
    let out = rustport()
        .arg("convert")
        .arg(&missing)
        .arg("--out")
        .arg(&missing_out)
        .arg("--skeleton-only")
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2), "{}", stderr_text(&out));
    assert!(
        stderr_text(&out).contains("import한 파일을 소스 폴더에서 찾지 못했습니다")
            && stderr_text(&out).contains("main.ts:1"),
        "{}",
        stderr_text(&out)
    );
    assert!(!missing_out.exists());

    // --out must be new, empty or an earlier output.
    let busy = tmp.path().join("busy");
    write(&busy.join("notes.txt"), "mine\n");
    let out = rustport()
        .arg("convert")
        .arg(&ts)
        .arg("--out")
        .arg(&busy)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert!(
        stderr_text(&out).contains("비어 있지 않고"),
        "{}",
        stderr_text(&out)
    );
    assert_eq!(
        fs::read_to_string(busy.join("notes.txt")).unwrap(),
        "mine\n"
    );

    // A TypeScript project with an empty recording: the first request finds
    // no answer, convert stops (exit 1) and says why in its report.
    let replay = tmp.path().join("replay");
    fs::create_dir(&replay).unwrap();
    let out = rustport()
        .arg("convert")
        .arg(&ts)
        .arg("--out")
        .arg(tmp.path().join("out"))
        .arg("--replay")
        .arg(&replay)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1), "{}", stderr_text(&out));
    assert!(stdout_text(&out).contains("녹화된 응답이 없습니다"));
    let report = fs::read_to_string(tmp.path().join("out/rustport-report.json")).unwrap();
    assert!(report.contains("\"complete\": false"), "{report}");
}

#[test]
fn help_and_version_exit_0() {
    let help = rustport().arg("--help").output().unwrap();
    assert_eq!(help.status.code(), Some(0));
    let text = stdout_text(&help);
    for line in [
        "  rustport compare <샘플 폴더> --partial <부분 변환 폴더> [--json] [--target-dir <폴더>]",
        "  rustport convert <프로젝트 폴더> --out <폴더> [--lang ts|python|c|go] [--model <이름>]",
        "  rustport convert <프로젝트 폴더> --partial <함수> --out <폴더> [--skeleton-only]",
        "                   [--lang ts|python|c] [--model <이름>]",
        "                   [--record-llm <폴더> | --replay <폴더>] [--target-dir <폴더>]",
        "                            Python, C를 받습니다. --skeleton-only를 주면 뼈대만 쓰고,",
        "                            compare --partial과 같은 비교로 확인합니다(케이스가 있는",
        "                            샘플이어야 합니다).",
        "  rustport suggest <프로젝트 폴더> [--lang ts|python|c] [--out <파일>] [--json]",
        "           (docs/convert.md). TypeScript, Python, C, Go를 받습니다. 프로젝트가",
        "           프로파일러로 돌려 잽니다. TypeScript, Python, C를 받습니다.",
        "           샘플(sample.toml)이면 케이스를 모두 통과할 때까지 고칩니다. Java는",
        "           --skeleton-only로 뼈대까지만 받습니다(docs/convert-java.md).",
        "           Kotlin은 아직 받지 않습니다. 샘플의 record와 compare만 됩니다.",
    ] {
        assert!(text.lines().any(|l| l == line), "{line}\n{text}");
    }
    let version = rustport().arg("--version").output().unwrap();
    assert_eq!(version.status.code(), Some(0));
    assert!(stdout_text(&version).starts_with("rustport "));
}

/// The source file does not parse, so a run that reads the project first
/// ends with another error (as does one without the language's toolchain).
#[test]
fn a_partial_conversion_refuses_a_go_java_or_kotlin_project_before_reading_it() {
    refuses_a_partial_conversion(
        "go",
        &[
            ("src/go.mod", "module p\n\ngo 1.24\n"),
            ("src/main.go", "not a Go file\n"),
        ],
        "main.go:main",
    );
    refuses_a_partial_conversion(
        "java",
        &[("src/app/Main.java", "not a Java file\n")],
        "app/Main.java:Main.main",
    );
    refuses_a_partial_conversion(
        "kotlin",
        &[("src/app/Main.kt", "not a Kotlin file\n")],
        "app/Main.kt:main",
    );
}

fn refuses_a_partial_conversion(lang: &str, files: &[(&str, &str)], function: &str) {
    let tmp = tempfile::tempdir().unwrap();
    let project = tmp.path().join("p");
    for (file, text) in files {
        write(&project.join(file), text);
    }
    let sample = mini_sample(tmp.path(), "args = []\n");
    let toml = fs::read_to_string(sample.join("sample.toml")).unwrap();
    write(
        &sample.join("sample.toml"),
        &toml.replace("lang = \"python\"", &format!("lang = \"{lang}\"")),
    );
    let project = project.display().to_string();
    let sample = sample.display().to_string();
    let out = tmp.path().join("out");
    let out_arg = out.display().to_string();
    let convert = ["--out", &out_arg, "--skeleton-only", "--partial", function];
    let runs: [Vec<&str>; 6] = [
        vec!["suggest", &project, "--out", &out_arg],
        vec!["suggest", &project, "--out", &out_arg, "--lang", lang],
        vec!["suggest", &sample, "--out", &out_arg],
        [&["convert", &project][..], &convert].concat(),
        [&["convert", &project, "--lang", lang][..], &convert].concat(),
        vec!["compare", &sample, "--partial", &out_arg],
    ];
    for args in &runs {
        let run = rustport().args(args).output().unwrap();
        assert_eq!(
            stderr_text(&run),
            format!(
                "rustport: 부분 변환(suggest, convert --partial, compare --partial)은 TypeScript, Python, C만 받습니다: {lang}\n"
            ),
            "{args:?}"
        );
        assert_eq!(run.status.code(), Some(2), "{args:?}");
        assert_eq!(stdout_text(&run), "", "{args:?}");
        assert!(!out.exists(), "{args:?}");
    }
}

/// Issues #344 and #345: the model's part of a Java conversion is not here
/// yet, and Kotlin has only `record` and `compare`. `convert` says so before
/// it writes anything or asks a model, however it learned the language.
#[test]
fn convert_refuses_what_it_cannot_do_for_java_and_kotlin_yet() {
    refuses_to_convert(
        "java",
        "Java는 아직 뼈대까지만 변환합니다. 함수의 본문을 모델이 채우는 변환은 준비 중이니 --skeleton-only를 주세요(docs/convert-java.md)",
        &[],
        "app/Main.java",
        "package app;\n\npublic class Main {\n    public static void main(String[] args) {}\n}\n",
        "java/tabbook",
    );
    refuses_to_convert(
        "kotlin",
        "Kotlin 변환은 아직 지원하지 않습니다. Kotlin 샘플은 record와 compare만 됩니다",
        &["--skeleton-only"],
        "app/Main.kt",
        "package app\n\nfun main() {}\n",
        "kotlin/stride",
    );
}

/// `more` are the options that change nothing about it.
fn refuses_to_convert(lang: &str, why: &str, more: &[&str], file: &str, main: &str, sample: &str) {
    let tmp = tempfile::tempdir().unwrap();
    let guessed = tmp.path().join("guessed");
    write(&guessed.join("src").join(file), main);
    // `--lang` is taken at its word, whatever the files are.
    let told = tmp.path().join("told");
    write(&told.join("src/main.py"), "LIMIT = 3\n");
    let sample = repo().join("samples").join(sample);
    let to = tmp.path().join("out");
    let runs: [(&Path, &[&str]); 4] = [
        (&guessed, &[]),
        (&guessed, more),
        (&told, &["--lang", lang]),
        (&sample, more),
    ];
    for (project, options) in runs {
        let out = rustport()
            .arg("convert")
            .arg(project)
            .arg("--out")
            .arg(&to)
            .args(options)
            .output()
            .unwrap();
        assert_eq!(
            stderr_text(&out),
            format!("rustport: {why}: {}\n", project.display()),
            "{lang} {options:?}"
        );
        assert_eq!(out.status.code(), Some(2), "{lang} {options:?}");
        assert_eq!(stdout_text(&out), "", "{lang} {options:?}");
        assert!(!to.exists(), "{lang} {options:?}");
    }
}

#[test]
fn runs_leave_nothing_outside_their_temp_folders() {
    let tmp = tempfile::tempdir().unwrap();
    let sample = mini_sample(tmp.path(), "args = []\n");
    record_ok(&sample);
    let krate = mini_crate(tmp.path(), "good", &variant_main(GOOD));
    let own_tmp = tmp.path().join("tmp");
    let cache = tmp.path().join("cache");
    let cwd = tmp.path().join("cwd");
    fs::create_dir(&own_tmp).unwrap();
    fs::create_dir(&cwd).unwrap();
    // A second sample whose original has a build step: its build gets a
    // temporary folder of its own.
    let built = mini_sample(&tmp.path().join("b"), "args = []\n");
    let toml = fs::read_to_string(built.join("sample.toml")).unwrap();
    write(
        &built.join("sample.toml"),
        &toml.replace(
            "run = [\"python3\", \"-B\", \"{src}/main.py\"]",
            "build = [\"cp\", \"{src}/main.py\", \"{bin}\"]\nrun = [\"python3\", \"-B\", \"{bin}\"]",
        ),
    );
    record_ok(&built);
    let target = tmp.path().join("target");
    let sample_before = tree(&sample);
    let built_before = tree(&built);
    let crate_before = tree(&krate);

    let target_arg = target.display().to_string();
    let runs: [(&Path, &[&str]); 6] = [
        (&sample, &["record", "--check"]),
        // No --target-dir: the build goes to a fresh temporary folder.
        (&sample, &["compare"]),
        (&sample, &["compare", "--json"]),
        (&built, &["record", "--check"]),
        // With --target-dir: the crate copy and cargo's TMPDIR are temporary.
        (&built, &["compare", "--target-dir", &target_arg]),
        (&built, &["compare", "--json", "--target-dir", &target_arg]),
    ];
    for (sample, extra) in runs {
        let mut command = rustport();
        command.arg(extra[0]).arg(sample).args(&extra[1..]);
        if extra[0] == "compare" {
            command.arg("--rust").arg(&krate);
        }
        let out = command
            .current_dir(&cwd)
            .env("TMPDIR", &own_tmp)
            .env("XDG_CACHE_HOME", &cache)
            .output()
            .unwrap();
        assert_eq!(
            out.status.code(),
            Some(0),
            "{extra:?}: {}{}",
            stdout_text(&out),
            stderr_text(&out)
        );
    }

    assert_eq!(tree(&sample), sample_before, "the sample folder changed");
    assert_eq!(
        tree(&built),
        built_before,
        "the built sample folder changed"
    );
    assert!(target.join("CACHEDIR.TAG").is_file());
    assert_eq!(
        tree(&krate),
        crate_before,
        "the crate folder changed (Cargo.lock, target/)"
    );
    assert_eq!(
        fs::read_dir(&cwd).unwrap().count(),
        0,
        "files left in the working folder"
    );
    let left: Vec<_> = fs::read_dir(&own_tmp)
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert!(left.is_empty(), "files left in TMPDIR: {left:?}");
    assert_temp_base_empty(&cache);
}

/// rustport's temporary folders live in `<XDG_CACHE_HOME>/rustport/tmp`
/// (0700); after a run that folder must be empty.
fn assert_temp_base_empty(cache: &Path) {
    use std::os::unix::fs::PermissionsExt;
    let base = cache.join("rustport/tmp");
    let mode = fs::metadata(&base).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o700, "{}", base.display());
    let left: Vec<_> = fs::read_dir(&base)
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert!(left.is_empty(), "temporary folders left behind: {left:?}");
}

/// Issue #163: rustport cannot give `-fsigned-char` to a compiler a script
/// calls. Where C's `char` has no sign the run says so; elsewhere the flag
/// changes nothing and there is nothing to say.
#[test]
fn a_c_build_by_a_script_is_noted_where_char_has_no_sign() {
    let tmp = tempfile::tempdir().unwrap();
    let sample = tmp.path().join("script");
    write(
        &sample.join("src/main.c"),
        "#include <stdio.h>\nint main(void) { puts(\"ok\"); return 0; }\n",
    );
    write(
        &sample.join("src/build.sh"),
        "exec cc -o \"$1\" \"$2/main.c\" $3\n",
    );
    write(&sample.join("cases/main/case.toml"), "args = []\n");
    let toml = |more: &str| {
        format!(
            "name = \"script\"\nlang = \"c\"\ndescription = \"test sample\"\n\n[original]\nbuild = [\"sh\", \"{{src}}/build.sh\", \"{{bin}}\", \"{{src}}\"{more}]\nrun = [\"{{bin}}\"]\n\n[rust]\nbin = \"script\"\n"
        )
    };
    for (more, noted) in [
        ("", std::ffi::c_char::MIN == 0),
        (", \"-fsigned-char\"", false),
    ] {
        write(&sample.join("sample.toml"), &toml(more));
        let out = rustport().arg("record").arg(&sample).output().unwrap();
        assert_eq!(out.status.code(), Some(0), "{}", stderr_text(&out));
        assert_eq!(
            stderr_text(&out).contains("-fsigned-char를 더하지 못했습니다"),
            noted,
            "{more:?}: {}",
            stderr_text(&out)
        );
    }
}
