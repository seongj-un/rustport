//! `rustport convert` end to end, without calling a model:
//! - the ledger skeleton (`todo!()` bodies) passes `cargo check`;
//! - conversion never reads `reference-rust/` (decision 8);
//! - the recorded real conversion (`tests/replay/ts-ledger/`) replays to a
//!   crate that passes every ledger case.
//!
//! Needs `npm ci --prefix frontends/ts` and Landlock (CI has both); builds
//! run confined, as every converted crate does.

mod common;

use std::cell::RefCell;
use std::fs;
use std::path::Path;

use common::{repo, rustport, shared_target, stderr_text, stdout_text};
use rustport::convert::{self, ConvertOptions};
use rustport::fill::Limits;
use rustport::llm::{LlmBackend, LlmError, LlmRequest, LlmResponse};

/// Answers from a list, one per request, and keeps the prompts.
struct Scripted {
    answers: RefCell<Vec<String>>,
    prompts: RefCell<Vec<String>>,
}

impl Scripted {
    fn new(answers: &[&str]) -> Self {
        Scripted {
            answers: RefCell::new(answers.iter().rev().map(|a| a.to_string()).collect()),
            prompts: RefCell::new(Vec::new()),
        }
    }
}

impl LlmBackend for Scripted {
    fn complete(&self, request: &LlmRequest) -> Result<LlmResponse, LlmError> {
        self.prompts.borrow_mut().push(request.prompt.clone());
        match self.answers.borrow_mut().pop() {
            Some(text) => Ok(LlmResponse { text, usage: None }),
            None => Err(LlmError::BadOutput("the script has no more answers".into())),
        }
    }
}

/// Runs the verify loop on `tests/fixtures/convert/shout` with scripted
/// answers; returns whether it completed, the report and the prompts.
fn convert_shout(answers: &[&str], limits: Limits) -> (bool, serde_json::Value, Vec<String>) {
    let dir = tempfile::tempdir().unwrap();
    let options = ConvertOptions {
        project: repo().join("tests/fixtures/convert/shout"),
        out: dir.path().join("shout-rs"),
        lang: None,
        model: "scripted".into(),
        record_llm: None,
        replay: None,
        target_dir: Some(shared_target("convert-shout")),
        skeleton_only: false,
    };
    let isolation = convert::isolation().unwrap();
    let input = convert::read_input(&options.project, None).unwrap();
    convert::prepare_out(&options.out).unwrap();
    let skeleton = rustport::skeleton::generate(&input.program, &input.package);
    let backend = Scripted::new(answers);
    let complete = rustport::verify::run_with(
        &input, &skeleton, &options, isolation, &backend, None, limits,
    )
    .unwrap();
    let report: serde_json::Value = serde_json::from_str(
        &fs::read_to_string(options.out.join("rustport-report.json")).unwrap(),
    )
    .unwrap();
    let prompts = backend.prompts.borrow().clone();
    (complete, report, prompts)
}

const SHOUT_OK: &str =
    "pub fn shout(word: &str) -> String {\n    format!(\"{}!\", word.to_uppercase())\n}";
const MODULE_INIT: &str = "pub fn module_init() {\n    let args: Vec<String> = js::argv()[2..].to_vec();\n    js::set_exit_code(main(&args) as i32);\n}";

#[test]
fn compile_errors_and_failed_cases_go_back_to_the_model() {
    // 1. A `use` that does not resolve, `shout` that does not compile and
    //    `main` that prints "word" for "words".
    let fill = format!(
        "```rust\nuse crate::nowhere::Thing;\nuse crate::js;\n\npub fn shout(word: &str) -> String {{\n    word.to_uppercase() + 1\n}}\n\npub fn main(args: &[String]) -> f64 {{\n    for arg in args {{\n        js::stdout_write(&format!(\"{{}}\\n\", shout(arg)));\n    }}\n    js::stderr_write(&format!(\"{{}} word\\n\", js::number_to_string(args.len() as f64)));\n    if args.is_empty() {{ 1.0 }} else {{ 0.0 }}\n}}\n\n{MODULE_INIT}\n```"
    );
    // 2. The compile fix for `shout`.
    let compile_fix = format!("```rust\n{SHOUT_OK}\n```");
    // 3. The case fix for `main`.
    let case_fix = "```rust\n// file: src/main_ts.rs\npub fn main(args: &[String]) -> f64 {\n    for arg in args {\n        js::stdout_write(&format!(\"{}\\n\", shout(arg)));\n    }\n    js::stderr_write(&format!(\"{} words\\n\", js::number_to_string(args.len() as f64)));\n    if args.is_empty() { 1.0 } else { 0.0 }\n}\n```";
    let (complete, report, prompts) = convert_shout(
        &[&fill, &compile_fix, case_fix],
        rustport::fill::DEFAULT_LIMITS,
    );
    assert!(complete, "{report:#}");
    assert_eq!(prompts.len(), 3);
    // The bad `use` line was dropped without asking; `use crate::js` was
    // the skeleton's already.
    let notes = report["notes"].to_string();
    assert!(notes.contains("use crate::nowhere::Thing;"), "{notes}");
    // The compile fix quotes rustc for `shout` only, with relative paths.
    assert!(
        prompts[1].contains("In `main_ts::shout`:"),
        "{}",
        prompts[1]
    );
    assert!(prompts[1].contains("--> src/main_ts.rs:"), "{}", prompts[1]);
    assert!(!prompts[1].contains("In `main_ts::main`"));
    // The case fix shows the difference.
    assert!(
        prompts[2].contains("stderr differs from line 1"),
        "{}",
        prompts[2]
    );
    assert!(prompts[2].contains("2 words") && prompts[2].contains("2 word\n"));
    for prompt in &prompts {
        assert!(!prompt.contains("/home/"), "{prompt}");
    }
    let requests: Vec<&str> = report["llm"]["requests"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["purpose"].as_str().unwrap())
        .collect();
    assert_eq!(requests, ["fill", "compile_fix", "case_fix"]);
    assert_eq!(report["compare"]["passed"], 2);
    let shout = report["functions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["id"] == "main_ts::shout")
        .unwrap();
    assert_eq!(shout["origin"], "llm");
    assert_eq!(shout["compile_fixes"], 1);
}

#[test]
fn a_function_that_keeps_failing_goes_back_to_todo_and_the_call_limit_stops() {
    let broken = "pub fn shout(word: &str) -> String {\n    word.len()\n}";
    let main_ok = "pub fn main(args: &[String]) -> f64 {\n    for arg in args {\n        js::stdout_write(&format!(\"{}\\n\", shout(arg)));\n    }\n    js::stderr_write(&format!(\"{} words\\n\", js::number_to_string(args.len() as f64)));\n    if args.is_empty() { 1.0 } else { 0.0 }\n}";
    let fill = format!("```rust\n{broken}\n\n{main_ok}\n\n{MODULE_INIT}\n```");
    let still_broken = format!("```rust\n{broken}\n```");
    let (complete, report, prompts) = convert_shout(
        &[&fill, &still_broken, "never asked"],
        Limits {
            max_calls: 2,
            compile_retries: 1,
            fix_rounds: 3,
        },
    );
    assert!(!complete);
    assert_eq!(prompts.len(), 2);
    let shout = report["functions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["id"] == "main_ts::shout")
        .unwrap()
        .clone();
    assert_eq!(shout["origin"], "failed", "{report:#}");
    assert!(shout["failure"].as_str().unwrap().contains("컴파일 오류"));
    // Back to `todo!()`, the crate builds; the "two" case fails on the
    // panic, and the fix it needs is past the call limit.
    assert_eq!(report["build_ok"], true);
    assert_eq!(report["compare"]["passed"], 1);
    assert_eq!(report["compare"]["failing"][0], "two");
    assert!(
        report["stopped"].as_str().unwrap().contains("상한(2회)"),
        "{report:#}"
    );
}

/// A string that must never reach a prompt.
const MARKER: &str = "RUSTPORT-REFERENCE-MARKER-7f3c2a";

fn copy_dir(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            if entry.file_name() == "target" {
                continue;
            }
            copy_dir(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), &target).unwrap();
        }
    }
}

/// The ledger sample with the marker in its reference crate.
fn marked_ledger(dir: &Path) -> std::path::PathBuf {
    let sample = dir.join("ledger");
    copy_dir(&repo().join("samples/ts/ledger"), &sample);
    let main = sample.join("reference-rust/src/main.rs");
    let mut text = fs::read_to_string(&main).unwrap();
    text.push_str(&format!("\n// {MARKER}\n"));
    fs::write(&main, text).unwrap();
    fs::write(
        sample.join("reference-rust/src/marker.rs"),
        format!("// {MARKER}\n"),
    )
    .unwrap();
    sample
}

#[test]
fn the_ledger_skeleton_passes_cargo_check() {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("skeleton");
    let run = rustport()
        .args(["convert", "samples/ts/ledger", "--skeleton-only", "--out"])
        .arg(&out)
        .arg("--target-dir")
        .arg(shared_target("convert-skeleton"))
        .current_dir(repo())
        .output()
        .unwrap();
    assert!(
        run.status.success(),
        "{}\n{}",
        stdout_text(&run),
        stderr_text(&run)
    );
    assert!(stdout_text(&run).contains("cargo check 통과"));
    let report: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(out.join("rustport-report.json")).unwrap())
            .unwrap();
    assert_eq!(report["skeleton_only"], true);
    assert_eq!(report["modules"].as_array().unwrap().len(), 4);
    let main = fs::read_to_string(out.join("src/main.rs")).unwrap();
    assert!(main.contains("#![forbid(unsafe_code)]"));
    // A second run may write over its own output, not over anything else.
    let again = rustport()
        .args(["convert", "samples/ts/ledger", "--skeleton-only", "--out"])
        .arg(&out)
        .arg("--target-dir")
        .arg(shared_target("convert-skeleton"))
        .current_dir(repo())
        .output()
        .unwrap();
    assert!(again.status.success(), "{}", stderr_text(&again));
    let other = dir.path().join("other");
    fs::create_dir_all(&other).unwrap();
    fs::write(other.join("keep.txt"), "mine").unwrap();
    let refused = rustport()
        .args(["convert", "samples/ts/ledger", "--skeleton-only", "--out"])
        .arg(&other)
        .current_dir(repo())
        .output()
        .unwrap();
    assert_eq!(refused.status.code(), Some(2), "{}", stderr_text(&refused));
    assert_eq!(fs::read_to_string(other.join("keep.txt")).unwrap(), "mine");
}

#[test]
fn conversion_input_and_prompts_leave_out_the_reference_crate() {
    let dir = tempfile::tempdir().unwrap();
    let sample = marked_ledger(dir.path());
    let input = rustport::convert::read_input(&sample, None).unwrap();
    // Only `src/` is read.
    let files: Vec<&str> = input.sources.keys().map(String::as_str).collect();
    assert_eq!(files, ["cli.ts", "ledger.ts", "main.ts", "report.ts"]);
    for (file, text) in &input.sources {
        assert!(!text.contains(MARKER), "{file}");
    }
    let skeleton = rustport::skeleton::generate(&input.program, &input.package);
    let filled = rustport::skeleton::Filled::default();
    for module in &skeleton.modules {
        let slots: Vec<&rustport::skeleton::Slot> = skeleton.module_slots(&module.name);
        let prompt = rustport::fill::prompt::fill(
            &skeleton,
            &filled,
            &module.name,
            &input.sources,
            &slots,
            &[],
        );
        assert!(!prompt.contains(MARKER), "{}", module.name);
        assert!(!prompt.contains("reference-rust"), "{}", module.name);
    }
    // Nor does the recording of the real conversion hold it, a home folder
    // or this machine's paths.
    let home = std::env::var("HOME").unwrap_or_default();
    let recordings = repo().join("tests/replay/ts-ledger");
    let mut count = 0;
    for entry in fs::read_dir(&recordings).unwrap() {
        let text = fs::read_to_string(entry.unwrap().path()).unwrap();
        count += 1;
        for needle in [
            MARKER,
            "reference-rust",
            "/home/",
            "/tmp/",
            ".cache/rustport",
        ] {
            assert!(!text.contains(needle), "{needle}");
        }
        if home.len() > 1 {
            assert!(!text.contains(&home));
        }
    }
    assert!(count > 0);
}

#[test]
fn the_recorded_conversion_replays_and_passes_every_case() {
    let dir = tempfile::tempdir().unwrap();
    // The marked copy: replaying it only works when its prompts equal the
    // recorded ones, so the reference crate cannot have reached them.
    let sample = marked_ledger(dir.path());
    let out = dir.path().join("ledger-rs");
    let target = shared_target("convert-replay");
    let run = rustport()
        .arg("convert")
        .arg(&sample)
        .arg("--out")
        .arg(&out)
        .arg("--replay")
        .arg(repo().join("tests/replay/ts-ledger"))
        .arg("--target-dir")
        .arg(&target)
        .output()
        .unwrap();
    let report_text = fs::read_to_string(out.join("rustport-report.json")).unwrap_or_default();
    assert!(
        run.status.success(),
        "{}\n{}\n{report_text}",
        stdout_text(&run),
        stderr_text(&run)
    );
    let report: serde_json::Value = serde_json::from_str(&report_text).unwrap();
    assert_eq!(report["complete"], true);
    assert_eq!(report["compare"]["passed"], 19);
    assert_eq!(report["compare"]["total"], 19);
    assert_eq!(report["unsafe_count"], 0);
    assert_eq!(report["counts"]["failed"], 0);
    assert_eq!(report["llm"]["replay"], true);
    let calls = report["llm"]["calls"].as_u64().unwrap();
    assert!(calls > 0 && calls <= 40, "{calls}");
    // The crate stands on its own: `compare` passes it too.
    let compare = rustport()
        .arg("compare")
        .arg(&sample)
        .arg("--rust")
        .arg(&out)
        .arg("--target-dir")
        .arg(&target)
        .output()
        .unwrap();
    assert!(
        compare.status.success(),
        "{}\n{}",
        stdout_text(&compare),
        stderr_text(&compare)
    );
    assert!(stdout_text(&compare).contains("결과: 19/19 통과"));
    let main = fs::read_to_string(out.join("src/main.rs")).unwrap();
    assert!(main.contains("#![forbid(unsafe_code)]"));
}
