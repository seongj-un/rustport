//! Issue #78: `flag.CommandLine.Output()` and `SetOutput`, the shape of
//! the custom `flag.Usage` in Go's `flag` documentation. The original is
//! recorded with Go 1.27.5 and a hand-written answer on the runtime is
//! compared case by case: stdout, stderr and the exit code of the usage,
//! `-h`, `-help`, an undefined flag, a bad value and a missing argument,
//! with the default output (stderr) and with `SetOutput(os.Stdout)`.
//!
//! Needs Go (CI has it).

mod common;

use std::fs;
use std::path::{Path, PathBuf};

use common::{parse_report, rustport, shared_target, stderr_text, stdout_text, write};
use serde_json::Value;

/// The usage prints `os.Args[0]`, which is the sample's name in a case
/// (issue #190), as Go's own usage does when the program sets none.
const GO_MAIN: &str = r#"package main

import (
	"flag"
	"fmt"
	"os"
)

func main() {
	if _, err := os.ReadFile("to-stdout"); err == nil {
		flag.CommandLine.SetOutput(os.Stdout)
	}
	n := flag.Int("n", 3, "how many `rows`")
	name := flag.String("name", "anon", "who to greet")
	quiet := flag.Bool("q", false, "say less")
	if _, err := os.ReadFile("own-usage"); err != nil {
		flag.Usage = func() {
			fmt.Fprintf(flag.CommandLine.Output(), "Usage of %s:\n", os.Args[0])
			flag.PrintDefaults()
			fmt.Fprintln(flag.CommandLine.Output(), "  files...")
		}
	}
	flag.Parse()
	if !*quiet {
		fmt.Fprintln(flag.CommandLine.Output(), "verbose: on")
	}
	fmt.Printf("n=%d name=%s args=%v\n", *n, *name, flag.Args())
}
"#;

const RUST_MAIN: &str = r#"use crate::go;

pub fn main() {
    if go::os::read_file("to-stdout").is_ok() {
        go::flag::command_line().set_output(go::os::stdout());
    }
    let n = go::flag::int("n", 3, "how many `rows`");
    let name = go::flag::string("name", "anon", "who to greet");
    let quiet = go::flag::bool("q", false, "say less");
    if go::os::read_file("own-usage").is_err() {
        go::flag::set_usage(|| {
            let name = go::os::args()[0].clone();
            go::fprintf!(&mut go::flag::command_line().output(), "Usage of %s:\n", name);
            go::flag::print_defaults();
            go::fprintln!(&mut go::flag::command_line().output(), "  files...");
        });
    }
    go::flag::parse();
    if !quiet.get() {
        go::fprintln!(&mut go::flag::command_line().output(), "verbose: on");
    }
    go::printf!("n=%d name=%s args=%v\n", n.get(), name.get(), go::flag::args());
}
"#;

/// (case, args, output to stdout)
const CASES: [(&str, &str, bool); 14] = [
    ("ok", r#"["-n", "5", "-name", "kim", "a", "b"]"#, false),
    ("quiet", r#"["-q", "--", "-n"]"#, false),
    ("help", r#"["-h"]"#, false),
    ("help-long", r#"["-help"]"#, false),
    ("undefined", r#"["-x"]"#, false),
    ("bad-value", r#"["-n", "abc"]"#, false),
    ("missing", r#"["-name"]"#, false),
    ("out-ok", r#"["-n", "7", "c"]"#, true),
    ("out-quiet", r#"["-q"]"#, true),
    ("out-help", r#"["-h"]"#, true),
    ("out-help-long", r#"["--help"]"#, true),
    ("out-undefined", r#"["-x"]"#, true),
    ("out-bad-value", r#"["-q=maybe"]"#, true),
    ("out-missing", r#"["-n"]"#, true),
];

fn sample(root: &Path) -> PathBuf {
    let sample = root.join("flagout");
    write(
        &sample.join("sample.toml"),
        "name = \"flagout\"\nlang = \"go\"\ndescription = \"test sample\"\n\n[original]\nbuild = [\"go\", \"-C\", \"{src}\", \"build\", \"-trimpath\", \"-o\", \"{bin}\", \".\"]\nrun = [\"{bin}\"]\n\n[rust]\nbin = \"flagout\"\n",
    );
    write(&sample.join("src/go.mod"), "module flagout\n\ngo 1.27\n");
    write(&sample.join("src/main.go"), GO_MAIN);
    for (case, args, to_stdout) in CASES {
        let dir = sample.join("cases").join(case);
        write(&dir.join("case.toml"), &format!("args = {args}\n"));
        if to_stdout {
            write(&dir.join("input/to-stdout"), "");
        }
    }
    let own = sample.join("cases/own-usage");
    write(&own.join("case.toml"), "args = [\"-h\"]\n");
    write(&own.join("input/own-usage"), "");
    sample
}

fn expected(sample: &Path, case: &str, file: &str) -> String {
    fs::read_to_string(sample.join("cases").join(case).join("expected").join(file)).unwrap()
}

#[test]
fn flag_output_and_set_output_match_go() {
    let tmp = tempfile::tempdir().unwrap();
    let sample = sample(tmp.path());
    let input = rustport::convert::read_input(&sample, None).unwrap();
    assert!(
        input.program.unsupported.is_empty(),
        "{:?}",
        input.program.unsupported
    );
    let out = rustport().arg("record").arg(&sample).output().unwrap();
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}{}",
        stdout_text(&out),
        stderr_text(&out)
    );

    // What Go 1.27.5 did, as recorded: the usage and the errors follow
    // SetOutput, and so does what the program writes to Output().
    let usage = "Usage of flagout:\n  -n rows\n    \thow many rows (default 3)\n  -name string\n    \twho to greet (default \"anon\")\n  -q\tsay less\n  files...\n";
    assert_eq!(expected(&sample, "help", "stderr"), usage);
    assert_eq!(expected(&sample, "help", "stdout"), "");
    assert_eq!(
        expected(&sample, "own-usage", "stderr"),
        usage.replace("  files...\n", "")
    );
    assert_eq!(expected(&sample, "help", "exit_code"), "0\n");
    assert_eq!(expected(&sample, "out-help", "stdout"), usage);
    assert_eq!(expected(&sample, "out-help", "stderr"), "");
    assert_eq!(
        expected(&sample, "undefined", "stderr"),
        format!("flag provided but not defined: -x\n{usage}")
    );
    assert_eq!(expected(&sample, "undefined", "exit_code"), "2\n");
    assert_eq!(
        expected(&sample, "out-undefined", "stdout"),
        format!("flag provided but not defined: -x\n{usage}")
    );
    assert_eq!(expected(&sample, "out-undefined", "stderr"), "");
    assert_eq!(
        expected(&sample, "ok", "stderr"),
        "verbose: on\n",
        "Output() is stderr by default"
    );
    assert_eq!(
        expected(&sample, "out-ok", "stdout"),
        "verbose: on\nn=7 name=anon args=[c]\n"
    );

    let input = rustport::convert::read_input(&sample, None).unwrap();
    let skeleton = rustport::skeleton::generate(&input.program, &input.package);
    let rendered = skeleton.render(&rustport::skeleton::Filled::default());
    let krate = tmp.path().join("flagout-rs");
    for (path, text) in &rendered.files {
        write(&krate.join(path), text);
    }
    write(&krate.join("src/main_go.rs"), RUST_MAIN);
    let json = rustport()
        .arg("compare")
        .arg(&sample)
        .arg("--rust")
        .arg(&krate)
        .arg("--json")
        .arg("--target-dir")
        .arg(shared_target("go-flag"))
        .output()
        .unwrap();
    let report = parse_report(&json);
    let cases = report["cases"]
        .as_array()
        .unwrap_or_else(|| panic!("{}", stderr_text(&json)));
    assert_eq!(cases.len(), CASES.len() + 1);
    for case in cases {
        assert_eq!(
            case["mismatches"],
            Value::Array(Vec::new()),
            "{}",
            case["name"]
        );
    }
    assert_eq!(json.status.code(), Some(0), "{}", stderr_text(&json));
}
