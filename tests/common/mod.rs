//! Helpers shared by the integration tests.

#![allow(dead_code)]

pub mod go;

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::{OsStr, OsString};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Output;
use std::time::Duration;

use rustport::exec::{self, Env, Spec, Stdin};
use serde_json::Value;

/// The `rustport` binary under test. Its temporary folders go under the
/// test build folder instead of `~/.cache/rustport` (`XDG_CACHE_HOME`).
pub fn rustport() -> Run {
    let mut run = Run::new(env!("CARGO_BIN_EXE_rustport"));
    run.env("XDG_CACHE_HOME", shared_target("xdg-cache"));
    run
}

/// A program run to its end through `exec::run`, the one way children
/// start (`clippy.toml`): orphan cleanup in a test process that also calls
/// `exec::run` then never ends it. Same methods as the parts of
/// `std::process::Command` the tests use; stdin is empty, as with
/// `Command::output`, unless [`Run::input`] gives it something.
pub struct Run {
    argv: Vec<OsString>,
    cwd: Option<PathBuf>,
    env: Vec<(OsString, OsString)>,
    input: Option<Vec<u8>>,
}

impl Run {
    pub fn new(program: impl AsRef<OsStr>) -> Run {
        Run {
            argv: vec![program.as_ref().to_os_string()],
            cwd: None,
            env: Vec::new(),
            input: None,
        }
    }

    pub fn arg(&mut self, arg: impl AsRef<OsStr>) -> &mut Run {
        self.argv.push(arg.as_ref().to_os_string());
        self
    }

    pub fn args<I, S>(&mut self, args: I) -> &mut Run
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        for arg in args {
            self.arg(arg);
        }
        self
    }

    pub fn current_dir(&mut self, dir: impl AsRef<Path>) -> &mut Run {
        self.cwd = Some(dir.as_ref().to_path_buf());
        self
    }

    pub fn env(&mut self, key: impl AsRef<OsStr>, value: impl AsRef<OsStr>) -> &mut Run {
        self.env
            .push((key.as_ref().to_os_string(), value.as_ref().to_os_string()));
        self
    }

    /// What the program reads from its stdin, which ends there.
    pub fn input(&mut self, bytes: impl AsRef<[u8]>) -> &mut Run {
        self.input = Some(bytes.as_ref().to_vec());
        self
    }

    /// This process's environment with the added variables.
    fn environment(&self) -> Vec<(OsString, OsString)> {
        let mut all: BTreeMap<OsString, OsString> = std::env::vars_os().collect();
        all.extend(self.env.iter().cloned());
        all.into_iter().collect()
    }

    pub fn spec(&self, timeout: Duration) -> Spec {
        Spec {
            argv: self.argv.clone(),
            cwd: self
                .cwd
                .clone()
                .unwrap_or_else(|| std::env::current_dir().unwrap()),
            env: Env::Clean(self.environment()),
            stdin: self.input.clone().map_or(Stdin::Null, Stdin::Bytes),
            timeout,
            output_cap: exec::MAX_OUTPUT_BYTES,
            limits: None,
            confine: None,
        }
    }

    /// Runs the program to its end (at most 30 minutes).
    pub fn output(&mut self) -> io::Result<Output> {
        let out = exec::run(&self.spec(Duration::from_secs(1800)))
            .map_err(|e| io::Error::other(format!("{e:?}")))?;
        Ok(Output {
            status: out.status,
            stdout: out.stdout,
            stderr: out.stderr,
        })
    }
}

/// The repository root.
pub fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

/// A cargo build folder kept between test runs, so repeated runs reuse
/// dependency builds. `compare` locks it, so parallel tests may share one.
pub fn shared_target(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name)
}

pub fn write(path: &Path, content: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, content).unwrap();
}

pub fn stdout_text(out: &Output) -> String {
    String::from_utf8_lossy(&out.stdout).into_owned()
}

pub fn stderr_text(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

/// Every file under `dir` with its content, to prove a run left a folder as it was.
pub fn tree(dir: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut out = BTreeMap::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(folder) = stack.pop() {
        for entry in fs::read_dir(&folder).unwrap() {
            let entry = entry.unwrap();
            let path = entry.path();
            if entry.file_type().unwrap().is_dir() {
                stack.push(path);
            } else {
                let rel = path.strip_prefix(dir).unwrap().to_path_buf();
                out.insert(rel, fs::read(&path).unwrap());
            }
        }
    }
    out
}

/// Parses `compare --json` output after checking that stdout is exactly one
/// JSON object and a newline, and that it follows the schema in `docs/samples.md`.
pub fn parse_report(out: &Output) -> Value {
    let text = std::str::from_utf8(&out.stdout).expect("stdout is UTF-8");
    assert!(
        text.ends_with('\n') && text.matches('\n').count() == 1,
        "stdout must be one JSON line: {text:?}"
    );
    let value: Value = serde_json::from_str(text).expect("stdout is JSON");
    assert_schema(&value);
    value
}

fn keys(value: &Value) -> BTreeSet<&str> {
    value
        .as_object()
        .expect("an object")
        .keys()
        .map(String::as_str)
        .collect()
}

/// `error_reason` values of schema version 2.
pub const ERROR_REASONS: &[&str] = &[
    "expected_missing",
    "expected_invalid",
    "setup_failed",
    "crate_refused",
    "build_failed",
    "spawn_failed",
    "timeout",
    "output_too_large",
    "workdir_invalid",
    "run_failed",
];

/// `kind` values of file mismatches in schema version 2.
pub const FILE_KINDS: &[&str] = &[
    "missing",
    "unexpected",
    "content",
    "not_deleted",
    "wrongly_deleted",
    // Issue #71: permission bits.
    "mode",
];

/// The `compare --json` schema, version 2.
pub fn assert_schema(report: &Value) {
    assert_eq!(
        keys(report),
        BTreeSet::from(["schema_version", "sample", "cases", "summary"])
    );
    assert_eq!(report["schema_version"], 2);
    assert!(report["sample"].is_string());
    let cases = report["cases"].as_array().expect("cases is an array");
    let mut passed = 0;
    for case in cases {
        assert_eq!(
            keys(case),
            BTreeSet::from([
                "name",
                "status",
                "error_reason",
                "mismatches",
                "original_ms",
                "rust_ms"
            ])
        );
        assert!(case["name"].is_string());
        let status = case["status"].as_str().expect("status is a string");
        assert!(["pass", "fail", "error"].contains(&status), "{status}");
        match case["error_reason"].as_str() {
            Some(reason) => {
                assert_eq!(status, "error", "{case}");
                assert!(ERROR_REASONS.contains(&reason), "{case}");
            }
            None => {
                assert!(case["error_reason"].is_null(), "{case}");
                assert_ne!(status, "error", "{case}");
            }
        }
        for field in ["original_ms", "rust_ms"] {
            let value = &case[field];
            assert!(
                value.is_null() || value.as_f64().is_some_and(|ms| ms >= 0.0),
                "{field}: {value}"
            );
        }
        let mismatches = case["mismatches"]
            .as_array()
            .expect("mismatches is an array");
        for m in mismatches {
            let present = keys(m);
            assert!(present.contains("field"), "{m}");
            assert!(
                present.is_subset(&BTreeSet::from([
                    "field",
                    "path",
                    "kind",
                    "first_diff_line"
                ])),
                "{m}"
            );
            let field = m["field"].as_str().expect("field is a string");
            assert!(
                ["stdout", "stderr", "exit_code", "file"].contains(&field),
                "{m}"
            );
            assert_eq!(m.get("path").is_some(), field == "file", "{m}");
            assert_eq!(m.get("kind").is_some(), field == "file", "{m}");
            if let Some(path) = m.get("path") {
                assert!(path.is_string(), "{m}");
            }
            if let Some(kind) = m.get("kind") {
                let kind = kind.as_str().expect("kind is a string");
                assert!(FILE_KINDS.contains(&kind), "{m}");
                // Only differing contents have a first differing line.
                assert_eq!(m.get("first_diff_line").is_some(), kind == "content", "{m}");
            }
            if let Some(line) = m.get("first_diff_line") {
                assert!(line.as_u64().is_some_and(|n| n >= 1), "{m}");
            }
        }
        match status {
            "pass" => {
                assert!(mismatches.is_empty());
                passed += 1;
            }
            "fail" => assert!(!mismatches.is_empty()),
            _ => assert!(mismatches.is_empty()),
        }
    }
    assert_eq!(report["summary"]["total"], cases.len());
    assert_eq!(report["summary"]["passed"], passed);
    assert_eq!(
        keys(&report["summary"]),
        BTreeSet::from(["passed", "total"])
    );
}
