//! Stage 5B of a partial conversion (`docs/partial.md`): `convert
//! --partial` without `--skeleton-only`, where the model writes the core's
//! bodies. No test here runs `claude`: a conversion gets its backend from
//! the test, replays a folder a test recorded, or is refused before any
//! request.
//!
//! The answers are written by hand from the sample's original alone
//! (`tests/fixtures/partial-fill/`), and the sample is copied without its
//! `reference-partial/` folder, which no test here opens.
//!
//! `RUSTPORT_DUMP_PROMPTS=<folder>` writes every request of the scripted
//! runs into that folder, to read what a model would be sent, and the
//! reports each run left.

mod common;

use std::cell::RefCell;
use std::fs;
use std::path::{Path, PathBuf};

use common::{repo, rustport, shared_target, stderr_text, stdout_text, write};
use rustport::convert::ConvertOptions;
use rustport::error::Error;
use rustport::fill::{DEFAULT_LIMITS, Limits};
use rustport::llm::{LlmBackend, LlmError, LlmRequest, LlmResponse, ReplayBackend};
use rustport::partial::convert::convert_partial_with;
use rustport::partial::fill::Model;
use serde_json::Value;

/// The chosen functions of dupfind; the bundle adds `normalize`.
const SELECTION: &str = "textcore.py:near_pairs,textcore.py:edit_distance,textcore.py:group_pairs";
/// The model name of every run here: part of a recording's key.
const MODEL: &str = "scripted";

/// A backend that gives the next answer of a script: text, or an error
/// the backend reports (`Err(message)`).
struct Scripted {
    answers: RefCell<Vec<Result<String, String>>>,
    requests: RefCell<Vec<LlmRequest>>,
}

impl Scripted {
    fn new(answers: Vec<Result<String, String>>) -> Self {
        Scripted {
            answers: RefCell::new(answers.into_iter().rev().collect()),
            requests: RefCell::new(Vec::new()),
        }
    }
}

impl LlmBackend for Scripted {
    fn complete(&self, request: &LlmRequest) -> Result<LlmResponse, LlmError> {
        self.requests.borrow_mut().push(request.clone());
        match self.answers.borrow_mut().pop() {
            Some(Ok(text)) => Ok(LlmResponse { text, usage: None }),
            Some(Err(message)) => Err(LlmError::Reported {
                subtype: "error".into(),
                message,
            }),
            None => Err(LlmError::BadOutput("the script has no more answers".into())),
        }
    }
}

/// One test at a time in this file: the conversions run in this test
/// process and build in one shared target folder.
static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn serial() -> std::sync::MutexGuard<'static, ()> {
    SERIAL.lock().unwrap_or_else(|e| e.into_inner())
}

fn target() -> PathBuf {
    shared_target("partial-fill")
}

fn copy_tree(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let (source, dest) = (entry.path(), to.join(entry.file_name()));
        if entry.file_type().unwrap().is_dir() {
            copy_tree(&source, &dest);
        } else {
            fs::copy(&source, &dest).unwrap();
        }
    }
}

/// A copy of a sample with what a conversion reads of it: `sample.toml`,
/// `src/` and `cases/`. Its reference folders are not copied.
fn copy_sample(sample: &str, to: &Path) {
    let from = repo().join(sample);
    fs::create_dir_all(to).unwrap();
    fs::copy(from.join("sample.toml"), to.join("sample.toml")).unwrap();
    for part in ["src", "cases"] {
        copy_tree(&from.join(part), &to.join(part));
    }
}

/// The hand-written bodies of dupfind's core.
fn dupfind_answer() -> String {
    fs::read_to_string(repo().join("tests/fixtures/partial-fill/dupfind/textcore.rs")).unwrap()
}

/// `code` as a model's reply: one Rust block.
fn block(code: &str) -> String {
    let newline = if code.ends_with('\n') { "" } else { "\n" };
    format!("```rust\n{code}{newline}```\n")
}

/// The top-level function `name` of `code`, whole.
fn function_of(code: &str, name: &str) -> String {
    let start = code
        .find(&format!("pub fn {name}("))
        .unwrap_or_else(|| panic!("no function {name}"));
    let end = start + code[start..].find("\n}\n").expect("the function's end") + 3;
    code[start..end].to_string()
}

/// `code` with `from` replaced by `to`; `from` must be there once.
fn with(code: &str, from: &str, to: &str) -> String {
    assert_eq!(code.matches(from).count(), 1, "{from}");
    code.replace(from, to)
}

/// The answer with an `edit_distance` that counts a substitution as two.
fn wrong_distance() -> String {
    with(
        &dupfind_answer(),
        "let cost = if ca == cb { 0 } else { 1 };",
        "let cost = if ca == cb { 0 } else { 2 };",
    )
}

struct Run {
    result: Result<bool, Error>,
    requests: Vec<LlmRequest>,
    out: PathBuf,
}

impl Run {
    fn accepted(&self) -> bool {
        match &self.result {
            Ok(accepted) => *accepted,
            Err(e) => panic!(
                "the conversion failed: {}\n{}",
                e.message(),
                e.log().unwrap_or("")
            ),
        }
    }

    fn json(&self, name: &str) -> Value {
        serde_json::from_str(&fs::read_to_string(self.out.join(name)).unwrap()).unwrap()
    }

    /// The fill's own report.
    fn report(&self) -> Value {
        self.json("rustport-partial-fill.json")
    }

    fn core(&self) -> String {
        fs::read_to_string(self.out.join("core/src/textcore.rs")).unwrap()
    }

    /// What each request was for, in order.
    fn purposes(&self) -> Vec<String> {
        self.report()["llm"]["log"]
            .as_array()
            .unwrap()
            .iter()
            .map(|call| call["purpose"].as_str().unwrap().to_string())
            .collect()
    }

    /// The speed section's heaviest case is the case of the comparison
    /// report the original took the longest for, with that case's two
    /// times and `rule` read on them. (Which case that is depends on the
    /// times of the run, so it is worked out from the report here.)
    fn assert_heaviest_case(&self, rule: &str) {
        let compared = self.json("rustport-partial-report.json");
        let ms = |case: &Value, key: &str| case[key].as_f64().unwrap();
        let case = compared["cases"]
            .as_array()
            .unwrap()
            .iter()
            .max_by(|a, b| ms(a, "original_ms").total_cmp(&ms(b, "original_ms")))
            .unwrap();
        let (original, partial) = (ms(case, "original_ms"), ms(case, "partial_ms"));
        let met = match rule {
            "faster" => partial < original,
            "within-10-percent" => partial <= original * 1.1,
            other => panic!("no speed rule {other}"),
        };
        let report = self.report();
        let heaviest = &report["speed"]["heaviest_case"];
        assert_eq!(heaviest["name"], case["name"], "{heaviest}");
        // The times went through JSON once more: the same to a millionth.
        let same = |a: f64, b: f64| (a - b).abs() <= 1e-6 * b.abs();
        assert!(same(ms(heaviest, "original_ms"), original), "{heaviest}");
        assert!(same(ms(heaviest, "partial_ms"), partial), "{heaviest}");
        assert_eq!(heaviest["met"], met, "{heaviest}");
    }
}

/// Converts dupfind (`project`) in this process with a scripted model.
fn fill(
    project: &Path,
    out: &Path,
    answers: Vec<Result<String, String>>,
    limits: Limits,
    record: Option<&Path>,
) -> Run {
    fill_of(SELECTION, project, out, answers, limits, record)
}

/// Converts `project` for `selection` in this process with a scripted
/// model.
fn fill_of(
    selection: &str,
    project: &Path,
    out: &Path,
    answers: Vec<Result<String, String>>,
    limits: Limits,
    record: Option<&Path>,
) -> Run {
    let options = ConvertOptions {
        project: project.to_path_buf(),
        out: out.to_path_buf(),
        lang: None,
        model: MODEL.into(),
        record_llm: record.map(Path::to_path_buf),
        replay: None,
        target_dir: Some(target()),
        skeleton_only: false,
    };
    let backend = Scripted::new(answers);
    let result = convert_partial_with(
        &options,
        selection,
        Some(Model {
            backend: &backend,
            recorder: record.map(ReplayBackend::new),
            limits,
        }),
    );
    let requests = backend.requests.into_inner();
    dump_run(&requests, out);
    Run {
        result,
        requests,
        out: out.to_path_buf(),
    }
}

/// With `RUSTPORT_DUMP_PROMPTS=<folder>` set, every request of a scripted
/// run is written into that folder (`<test>.<run>.<request>.txt`), to
/// read what a model would be sent before one is asked, and with them
/// the two reports the run left in `out` (`<test>.<run>.fill.json` and
/// `<test>.<run>.compare.json`), to read the times it measured.
fn dump_run(requests: &[LlmRequest], out: &Path) {
    static RUNS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let Some(dir) = std::env::var_os("RUSTPORT_DUMP_PROMPTS") else {
        return;
    };
    let dir = PathBuf::from(dir);
    let run = RUNS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let thread = std::thread::current();
    let test = thread.name().unwrap_or("test").replace("::", ".");
    for (n, request) in requests.iter().enumerate() {
        write(
            &dir.join(format!("{test}.{run}.{}.txt", n + 1)),
            &format!(
                "==== model\n{}\n==== system\n{}\n==== prompt\n{}",
                request.model, request.system, request.prompt
            ),
        );
    }
    for (file, name) in [
        ("rustport-partial-fill.json", "fill"),
        ("rustport-partial-report.json", "compare"),
    ] {
        if let Ok(text) = fs::read_to_string(out.join(file)) {
            write(&dir.join(format!("{test}.{run}.{name}.json")), &text);
        }
    }
}

/// The paths of this machine and this run: `dirs`, the target folder and
/// the home and cache folders of the environment.
fn local_texts(dirs: &[&Path]) -> Vec<String> {
    let mut local: Vec<String> = dirs.iter().map(|d| d.display().to_string()).collect();
    local.push(target().display().to_string());
    for name in ["HOME", "XDG_CACHE_HOME", "CARGO_HOME", "RUSTUP_HOME"] {
        if let Ok(value) = std::env::var(name)
            && value.len() > 3
        {
            local.push(value);
        }
    }
    local
}

/// `text` holds none of `local` and names no reference folder and no
/// folder an answer is checked in.
fn assert_clean(text: &str, local: &[String]) {
    for value in local {
        assert!(!text.contains(value.as_str()), "{value} in:\n{text}");
    }
    for word in [
        "reference-partial",
        "reference-rust",
        "rustport-partial-answer",
    ] {
        assert!(!text.contains(word), "{word} in:\n{text}");
    }
}

/// Nothing of this machine or this run may be in a request: a recording
/// is keyed on the text, and a prompt is sent to a model.
fn assert_no_local_text(requests: &[LlmRequest], dirs: &[&Path]) {
    let local = local_texts(dirs);
    for request in requests {
        for text in [&request.system, &request.prompt] {
            assert_clean(text, &local);
        }
    }
}

/// A recording is committed and replayed on other machines: no file of
/// it holds `marker` (what the reference folders of the run held),
/// anything of this machine or the name of a reference folder.
fn assert_recording_is_clean(recording: &Path, marker: &str, dirs: &[&Path]) {
    let local = local_texts(dirs);
    let mut files = 0;
    for entry in fs::read_dir(recording).unwrap() {
        let path = entry.unwrap().path();
        let text = fs::read_to_string(&path).unwrap();
        assert!(!text.contains(marker), "{marker} in {}", path.display());
        assert_clean(&text, &local);
        files += 1;
    }
    assert!(files >= 2, "{files} files in {}", recording.display());
}

fn read_json(path: &Path) -> Value {
    serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap()
}

/// Issue #110's completion, with a scripted model: the fill is accepted
/// on the five conditions, and what was recorded replays through the
/// command with no model. The recording is made on a copy that has a
/// marker where the hand-written references are and replayed on a copy
/// without those folders: a replay finds its answer only under the exact
/// prompt, so nothing of them is in any prompt.
#[test]
fn a_fill_is_accepted_and_its_recording_replays_without_the_reference_folders() {
    let _serial = serial();
    const MARKER: &str = "RUSTPORT_REFERENCE_MARKER_7f3a91";
    let dir = tempfile::tempdir().unwrap();
    let marked = dir.path().join("marked");
    copy_sample("samples/python/dupfind", &marked);
    for file in [
        "reference-partial/core/src/textcore.rs",
        "reference-partial/core/src/lib.rs",
        "reference-partial/rustport-partial.toml",
        "reference-rust/src/main.rs",
        "reference-rust/src/textcore.rs",
    ] {
        write(&marked.join(file), &format!("// {MARKER}\n"));
    }
    let recording = dir.path().join("recording");
    let run = fill(
        &marked,
        &dir.path().join("out"),
        vec![Ok(block(&dupfind_answer()))],
        DEFAULT_LIMITS,
        Some(&recording),
    );
    assert!(run.accepted(), "{}", run.report());

    // One request: the four functions of the one module.
    assert_eq!(run.requests.len(), 1);
    let request = &run.requests[0];
    assert_eq!(request.model, MODEL);
    assert!(
        request
            .system
            .starts_with("You translate Python functions into Rust for a partial conversion."),
        "{}",
        request.system
    );
    assert_no_local_text(&run.requests, &[dir.path()]);
    for text in [&request.system, &request.prompt] {
        assert!(!text.contains(MARKER), "{text}");
    }
    // The original of the bundle's functions, and of no other function
    // of the file.
    for shown in [
        "def normalize(name: str) -> str:",
        "def edit_distance(a: str, b: str) -> int:",
        "def near_pairs(names: list[str], max_distance: int)",
        "def group_pairs(count: int, pairs: list[tuple[int, int, int]])",
    ] {
        assert!(
            request.prompt.contains(shown),
            "{shown}:\n{}",
            request.prompt
        );
    }
    // `_NORMALIZED` is the cache of `cached_normalize`, which stays in
    // Python: no function of the core reads it, so its original is not
    // shown and it is not asked for (review of PR #179).
    for hidden in [
        "def fingerprint",
        "def sort_names",
        "def cached_normalize",
        "_NORMALIZED = {}",
        "free function `normalized`",
    ] {
        assert!(
            !request.prompt.contains(hidden),
            "{hidden}:\n{}",
            request.prompt
        );
    }
    // What it is asked, what it is told to leave alone, and how the
    // boundary calls it.
    for asked in [
        "Write these functions of src/textcore.rs, converted from `textcore.py`:",
        "- `pub fn edit_distance(a: &str, b: &str) -> i64` (free function, Python `edit_distance`).",
        "Not part of this conversion, because no function of the core reads them: `textcore::normalized` (Python `_NORMALIZED`). Do not write them and do not use them.\n\n",
        "- Python function `near_pairs` of `textcore.py` calls `partial_core::textcore::near_pairs`: `names`: `Vec<String>` by reference, `max_distance`: `i64` by value; the result is `Vec<(i64, i64, i64)>`, and an `Err` is raised in Python.",
    ] {
        assert!(
            request.prompt.contains(asked),
            "{asked}:\n{}",
            request.prompt
        );
    }

    // The fill's report: every condition, every function, one call.
    let report = run.report();
    assert_eq!(report["schema_version"], 1);
    assert_eq!(report["lang"], "python");
    assert_eq!(report["accepted"], true);
    for condition in [
        "compare_passed",
        "cases_same",
        "functions_same",
        "core_failures_none",
        "all_compared",
    ] {
        assert_eq!(report["conditions"][condition], true, "{condition}");
    }
    assert_eq!(report["conditions"]["reasons"], serde_json::json!([]));
    assert_eq!(report["reasons"], serde_json::json!([]));
    let functions = report["functions"].as_array().unwrap();
    let ids: Vec<&str> = functions
        .iter()
        .map(|f| f["id"].as_str().unwrap())
        .collect();
    assert_eq!(
        ids,
        [
            "textcore::normalize",
            "textcore::edit_distance",
            "textcore::near_pairs",
            "textcore::group_pairs"
        ]
    );
    for function in functions {
        assert_eq!(function["written"], true, "{function}");
        assert_eq!(function["asked"], 1, "{function}");
        assert_eq!(function["compile_fixes"], 0, "{function}");
        assert_eq!(function["signature_by"], "rules", "{function}");
        assert!(function.get("failure").is_none(), "{function}");
    }
    // What is in the folder, what the model was asked for and is not
    // there, and what it was not asked for.
    assert_eq!(report["core_left"], "accepted");
    assert_eq!(report["missing"], serde_json::json!([]));
    assert_eq!(
        report["not_asked"],
        serde_json::json!(["textcore::normalized"])
    );
    let notes = report["notes"].as_array().unwrap();
    assert!(
        notes.contains(&serde_json::json!(
            "core의 어떤 함수도 읽지 않는 모듈 값 1개는 모델에 묻지 않습니다(core에는 뼈대대로 남습니다): textcore::normalized"
        )),
        "{notes:?}"
    );
    assert_eq!(report["llm"]["model"], MODEL);
    assert_eq!(report["llm"]["calls"], 1);
    assert_eq!(report["llm"]["replay"], false);
    assert_eq!(run.purposes(), ["fill"]);
    assert_eq!(report["speed"]["rule"], "faster");
    assert!(report["speed"]["original_ms"].as_f64().unwrap() > 0.0);
    assert!(report["speed"]["partial_ms"].as_f64().unwrap() > 0.0);
    assert!(report["speed"]["met"].is_boolean());
    run.assert_heaviest_case("faster");

    // The comparison's own report, and the core the model wrote.
    let compared = run.json("rustport-partial-report.json");
    assert_eq!(compared["passed"], 15);
    assert_eq!(compared["unchecked_functions"], serde_json::json!([]));
    let core = run.core();
    assert!(
        core.contains("fn list_slot(") && !core.contains("todo!()"),
        "{core}"
    );
    // The value that was not asked for has no signature of the rules, so
    // the core holds neither a function for it nor its thread-local.
    assert!(
        !core.contains("fn normalized(") && !core.contains("NORMALIZED_STATE"),
        "{core}"
    );

    // The recording: its info and the one answer.
    let info: Value = serde_json::from_str(
        &fs::read_to_string(recording.join("rustport-recording.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(info["kind"], "partial");
    assert_eq!(info["lang"], "python");
    assert_eq!(info["selected"].as_array().unwrap().len(), 3);
    let recorded = |dir: &Path| -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|name| name != "rustport-recording.json")
            .collect();
        names.sort();
        names
    };
    let answers = recorded(&recording);
    assert_eq!(answers.len(), 1, "{answers:?}");
    assert_recording_is_clean(&recording, MARKER, &[dir.path()]);

    // The command replays it on a copy without the reference folders,
    // under another folder name and another temporary base.
    let plain = dir.path().join("plain");
    copy_sample("samples/python/dupfind", &plain);
    let replayed = dir.path().join("out-replayed");
    let out = rustport()
        .arg("convert")
        .arg(&plain)
        .args(["--partial", SELECTION, "--model", MODEL, "--replay"])
        .arg(&recording)
        .arg("--target-dir")
        .arg(target())
        .arg("--out")
        .arg(&replayed)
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
        stdout_text(&out).contains("수락했습니다"),
        "{}",
        stdout_text(&out)
    );
    assert_eq!(recorded(&recording), answers, "a replay adds no file");
    let again: Value = serde_json::from_str(
        &fs::read_to_string(replayed.join("rustport-partial-fill.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(again["accepted"], true);
    assert_eq!(again["llm"]["replay"], true);
    assert_eq!(again["llm"]["calls"], 1);
    assert_eq!(
        fs::read_to_string(replayed.join("core/src/textcore.rs")).unwrap(),
        core
    );
}

/// The feedback: a core whose `edit_distance` is wrong compiles, the
/// comparison finds the differences, and the next request shows them
/// (counts and calls, no times). The corrected function is accepted.
#[test]
fn what_the_comparison_finds_goes_into_the_next_request() {
    let _serial = serial();
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("dupfind");
    copy_sample("samples/python/dupfind", &project);
    let fixed = function_of(&dupfind_answer(), "edit_distance");
    let run = fill(
        &project,
        &dir.path().join("out"),
        vec![Ok(block(&wrong_distance())), Ok(block(&fixed))],
        DEFAULT_LIMITS,
        None,
    );
    assert!(run.accepted(), "{}", run.report());
    assert_eq!(run.purposes(), ["fill", "feedback"]);
    assert_eq!(run.requests.len(), 2);
    assert_no_local_text(&run.requests, &[dir.path()]);
    let feedback = &run.requests[1].prompt;
    // The same fixed start as the first request (a prompt cache keeps it).
    let shared = run.requests[0].prompt.find("The core crate:").unwrap();
    assert_eq!(feedback[..shared], run.requests[0].prompt[..shared]);
    for shown in [
        // The code as it stands, and what the comparison found.
        "// file: src/textcore.rs",
        "let cost = if ca == cb { 0 } else { 2 };",
        "of 15 give what the original gives.",
        "- `textcore.py:edit_distance`: calls ",
        "calls whose result differs from the original's:",
        "\"expected\":",
        "Find the functions that cause these differences",
    ] {
        assert!(feedback.contains(shown), "{shown}:\n{feedback}");
    }
    assert!(!feedback.contains("Cases: 15 of 15"), "{feedback}");
    // No time the comparison measured: the next run's would differ.
    for time in [
        "original_ms",
        "partial_ms",
        "original_us",
        "rust_us",
        "boundary_us",
        "speedup",
        "\"bench\"",
    ] {
        assert!(!feedback.contains(time), "{time}:\n{feedback}");
    }
    let core = run.core();
    assert!(
        core.contains("let cost = if ca == cb { 0 } else { 1 };"),
        "{core}"
    );
    let report = run.report();
    assert_eq!(report["llm"]["calls"], 2);
    assert_eq!(report["accepted"], true);
}

/// The answer check and the compiler: an answer a build of the core
/// would refuse never reaches the folder and its reasons are quoted in
/// the next request; a compile error goes back with the function it is
/// in, under the core's own file name.
#[test]
fn a_refused_answer_and_a_compile_error_are_asked_again() {
    let _serial = serial();
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("dupfind");
    copy_sample("samples/python/dupfind", &project);
    let answer = dupfind_answer();
    // Reads the environment: a core may not.
    let refused = with(
        &answer,
        "let lowered = name.to_lowercase();",
        "let lowered = std::env::var(\"HOME\").unwrap_or_default() + &name.to_lowercase();",
    );
    // Does not compile, inside `near_pairs`.
    let broken = with(
        &answer,
        "let mut pairs = Vec::new();",
        "let mut pairs: Vec<(i64, i64, i64)> = \"none\";",
    );
    let run = fill(
        &project,
        &dir.path().join("out"),
        vec![
            Ok(block(&refused)),
            Ok(block(&broken)),
            Ok(block(&function_of(&answer, "near_pairs"))),
        ],
        DEFAULT_LIMITS,
        None,
    );
    assert!(run.accepted(), "{}", run.report());
    assert_eq!(run.purposes(), ["fill", "fill", "compile_fix"]);
    assert_no_local_text(&run.requests, &[dir.path()]);

    // The refused answer: nothing of it was kept, so all four functions
    // are asked again, with the reason.
    let again = &run.requests[1].prompt;
    assert!(
        again.contains("Your previous answer was not accepted for these reasons:\n- "),
        "{again}"
    );
    let reasons = &again[again.find("Your previous answer").unwrap()..];
    let reasons = &reasons[..reasons.find("\n\n").unwrap()];
    assert!(reasons.contains("env"), "{reasons}");
    assert!(
        again.contains(
            "- `pub fn normalize(name: &str) -> String` (free function, Python `normalize`)."
        ),
        "{again}"
    );
    assert!(!run.requests[0].prompt.contains("Your previous answer"));

    // The compile error: in its function, under the core's file name.
    let fix = &run.requests[2].prompt;
    for shown in [
        "The current src/textcore.rs, with line numbers:",
        "`cargo check` reports these errors:\n\nIn `textcore::near_pairs`:\nerror[E0308]",
        "  --> src/textcore.rs:",
        "Reply with one ```rust block holding corrected versions of these functions",
    ] {
        assert!(fix.contains(shown), "{shown}:\n{fix}");
    }
    assert!(!fix.contains("Your previous answer"), "{fix}");

    let report = run.report();
    let near_pairs = report["functions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["id"] == "textcore::near_pairs")
        .unwrap();
    assert_eq!(near_pairs["asked"], 3, "{near_pairs}");
    assert_eq!(near_pairs["compile_fixes"], 1, "{near_pairs}");
    assert_eq!(report["llm"]["calls"], 3);
    let notes = report["notes"].to_string();
    assert!(notes.contains("응답을 받지 않았습니다"), "{notes}");
    assert!(!run.core().contains("std::env"), "{}", run.core());
}

/// A result that does not meet every condition is closed as a failure:
/// with no feedback round left, the wrong core is left with the
/// comparison's report and the conversion is not complete.
#[test]
fn a_core_the_comparison_does_not_pass_is_not_accepted() {
    let _serial = serial();
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("dupfind");
    copy_sample("samples/python/dupfind", &project);
    let run = fill(
        &project,
        &dir.path().join("out"),
        vec![Ok(block(&wrong_distance()))],
        Limits {
            fix_rounds: 0,
            ..DEFAULT_LIMITS
        },
        None,
    );
    assert!(!run.accepted(), "{}", run.report());
    assert_eq!(run.requests.len(), 1);
    let report = run.report();
    assert_eq!(report["accepted"], false);
    assert_eq!(report["conditions"]["compare_passed"], false);
    assert_eq!(report["conditions"]["all_compared"], true);
    assert!(
        report["conditions"]["cases_same"] == false
            || report["conditions"]["functions_same"] == false,
        "{report}"
    );
    let reasons: Vec<&str> = report["reasons"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r.as_str().unwrap())
        .collect();
    assert_eq!(
        reasons[0],
        "되먹임 0번 뒤에도 수락 조건을 채우지 못했습니다"
    );
    assert_eq!(reasons[1], "compare --partial이 통과하지 않았습니다");
    assert!(reasons.len() > 2, "{reasons:?}");
    // The state that was compared stays, with its report.
    assert!(run.core().contains("else { 2 }"));
    assert!(run.out.join("rustport-partial-report.json").is_file());
}

/// A chosen function no case calls. The copy keeps only the case with no
/// names, which reaches `near_pairs` and `group_pairs` and never
/// `edit_distance`: the case passes and no call differs, but no call of
/// `edit_distance` was compared, so the result is not accepted. Which
/// calls the cases make is not the core's doing, so the model is not
/// asked again: one request, and the filled core stays with the
/// comparison's report.
#[test]
fn a_chosen_function_no_case_calls_is_not_accepted_and_not_asked_again() {
    let _serial = serial();
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("dupfind");
    copy_sample("samples/python/dupfind", &project);
    for entry in fs::read_dir(project.join("cases")).unwrap() {
        let entry = entry.unwrap();
        if entry.file_name() != "empty-file" {
            fs::remove_dir_all(entry.path()).unwrap();
        }
    }
    let run = fill(
        &project,
        &dir.path().join("out"),
        vec![Ok(block(&dupfind_answer()))],
        DEFAULT_LIMITS,
        None,
    );
    assert!(!run.accepted(), "{}", run.report());
    // No feedback request went out (the script has no second answer).
    assert_eq!(run.requests.len(), 1, "{}", run.report());
    assert_eq!(run.purposes(), ["fill"]);
    let compared = run.json("rustport-partial-report.json");
    assert_eq!(compared["cases"].as_array().unwrap().len(), 1);
    assert_eq!(compared["passed"], 1, "{compared}");
    assert_eq!(
        compared["unchecked_functions"],
        serde_json::json!(["textcore.py:edit_distance"])
    );
    let report = run.report();
    assert_eq!(report["accepted"], false);
    assert_eq!(report["llm"]["calls"], 1);
    for (condition, holds) in [
        ("compare_passed", false),
        ("cases_same", true),
        ("functions_same", true),
        ("core_failures_none", true),
        ("all_compared", false),
    ] {
        assert_eq!(report["conditions"][condition], holds, "{condition}");
    }
    let reasons: Vec<&str> = report["reasons"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r.as_str().unwrap())
        .collect();
    assert_eq!(
        reasons[0],
        "원본과 다르거나 core에서 실패한 것은 없고 대조되지 않은 것만 남았습니다. 무엇이 대조되는지는 케이스와 원본 프로그램이 정하므로 모델에 다시 묻지 않았습니다"
    );
    assert_eq!(reasons[1], "compare --partial이 통과하지 않았습니다");
    assert!(
        reasons.contains(&"대조되지 않은 함수 1개: textcore.py:edit_distance"),
        "{reasons:?}"
    );
    // The filled core stays: nothing in it was found wrong.
    let core = run.core();
    assert!(
        core.contains("let cost = if ca == cb { 0 } else { 1 };") && !core.contains("todo!()"),
        "{core}"
    );
}

/// A recorded Python sample `rates` under `dir`: `rate` of `calc.py`
/// reads a constant of `consts.py` under another name, and `spare`,
/// which no test here chooses, reads another. `consts.py` holds no
/// function.
fn rates_project(dir: &Path) -> PathBuf {
    let project = dir.join("rates");
    write(
        &project.join("sample.toml"),
        "name = \"rates\"\nlang = \"python\"\ndescription = \"a constant of another module\"\n\n[original]\nrun = [\"python3\", \"-B\", \"{src}/main.py\"]\n\n[rust]\nbin = \"rates\"\n",
    );
    write(&project.join("cases/basic/case.toml"), "args = [\"3\"]\n");
    write(
        &project.join("src/consts.py"),
        "RATES = {str(i): i * 2 for i in range(5)}\nUNUSED = [n * n for n in range(3)]\n",
    );
    write(
        &project.join("src/calc.py"),
        "from consts import RATES as R, UNUSED\n\n\ndef rate(k: str) -> int:\n    return R.get(k, 0)\n\n\ndef spare() -> int:\n    return len(UNUSED)\n",
    );
    write(
        &project.join("src/main.py"),
        "import sys\n\nimport calc\n\nif __name__ == \"__main__\":\n    print(calc.rate(sys.argv[1]), calc.rate(\"zz\"), calc.spare())\n",
    );
    let out = rustport().arg("record").arg(&project).output().unwrap();
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}{}",
        stdout_text(&out),
        stderr_text(&out)
    );
    project
}

/// Review of PR #179: a function that reads a constant of another module
/// (`from consts import RATES as R` beside `R.get(k, 0)`) was asked for
/// with nothing of `R` in the request, and the constant was not asked for
/// either: `consts.py` holds no function of the core, so it was cut with
/// its import. The module now stays for the constant, which is shown and
/// asked for before the function that reads it. A constant of that
/// module that nothing of the core reads is still not asked for.
#[test]
fn a_constant_of_another_module_is_shown_and_asked_for_before_its_reader() {
    let _serial = serial();
    let dir = tempfile::tempdir().unwrap();
    let project = rates_project(dir.path());
    // A script without an answer: the run stops at its first request.
    let run = fill_of(
        "calc.py:rate",
        &project,
        &dir.path().join("out"),
        Vec::new(),
        DEFAULT_LIMITS,
        None,
    );
    assert!(!run.accepted());
    assert_eq!(run.requests.len(), 1);
    let prompt = &run.requests[0].prompt;
    for shown in [
        "Write these functions of src/consts.rs, converted from `consts.py`:",
        "RATES = {str(i): i * 2 for i in range(5)}",
        "Python `RATES`",
        // The reader's module names it by the name its import gives.
        "use crate::consts::{rates as r};",
        "Not part of this conversion, because no function of the core reads them: `consts::unused` (Python `UNUSED`). Do not write them and do not use them.\n\n",
    ] {
        assert!(prompt.contains(shown), "{shown}:\n{prompt}");
    }
    for hidden in [
        "UNUSED = [n * n for n in range(3)]",
        "def spare",
        "def rate",
    ] {
        assert!(!prompt.contains(hidden), "{hidden}:\n{prompt}");
    }
    let report = run.report();
    assert_eq!(report["not_asked"], serde_json::json!(["consts::unused"]));
    assert_eq!(
        report["missing"],
        serde_json::json!(["consts::rates", "calc::rate"])
    );
}

/// With the constant and its reader written, such a core is accepted:
/// the request for the reader shows the import and the signature the
/// constant was given, and the function reads it through that name.
#[test]
fn a_core_that_reads_a_constant_of_another_module_is_accepted() {
    let _serial = serial();
    let dir = tempfile::tempdir().unwrap();
    let project = rates_project(dir.path());
    // Written by hand from the two declarations above.
    let table = "pub fn rates() -> IndexMap<String, i64> {\n    (0..5_i64).map(|i| (i.to_string(), i * 2)).collect()\n}\n";
    let reader = "pub fn rate(k: &str) -> i64 {\n    r().get(k).copied().unwrap_or(0)\n}\n";
    let run = fill_of(
        "calc.py:rate",
        &project,
        &dir.path().join("out"),
        vec![Ok(block(table)), Ok(block(reader))],
        DEFAULT_LIMITS,
        None,
    );
    assert!(run.accepted(), "{}", run.report());
    assert_eq!(run.requests.len(), 2);
    let asked = &run.requests[1].prompt;
    for shown in [
        "Write these functions of src/calc.rs, converted from `calc.py`:",
        "use crate::consts::{rates as r};",
        "pub fn rates() -> IndexMap<String, i64>",
    ] {
        assert!(asked.contains(shown), "{shown}:\n{asked}");
    }
    let core = |file: &str| fs::read_to_string(run.out.join("core/src").join(file)).unwrap();
    assert!(
        core("consts.rs").contains("pub fn rates() -> IndexMap<String, i64> {"),
        "{}",
        core("consts.rs")
    );
    assert!(
        core("calc.rs").contains("use crate::consts::{rates as r};")
            && core("calc.rs").contains("r().get(k).copied().unwrap_or(0)"),
        "{}",
        core("calc.rs")
    );
    let report = run.report();
    assert_eq!(report["core_left"], "accepted");
    assert_eq!(report["missing"], serde_json::json!([]));
    assert_eq!(report["not_asked"], serde_json::json!(["consts::unused"]));
}

/// The model's limits: the call cap is counted before a request is sent,
/// a rate limit stops the run at once, and a replay folder without the
/// answer stops it with the request kept. No body is written.
#[test]
fn a_call_cap_a_rate_limit_and_a_missing_recording_stop_the_fill() {
    let _serial = serial();
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("dupfind");
    copy_sample("samples/python/dupfind", &project);

    let capped = fill(
        &project,
        &dir.path().join("capped"),
        vec![Ok(block(&dupfind_answer()))],
        Limits {
            max_calls: 0,
            ..DEFAULT_LIMITS
        },
        None,
    );
    assert!(!capped.accepted());
    assert_eq!(capped.requests.len(), 0, "nothing is sent past the cap");
    let report = capped.report();
    assert_eq!(report["accepted"], false);
    assert_eq!(report["llm"]["calls"], 0);
    assert_eq!(
        report["llm"]["stopped"],
        "LLM 호출 상한(0회)에 닿아 멈췄습니다"
    );
    assert_eq!(
        report["reasons"],
        serde_json::json!([
            "LLM 호출 상한(0회)에 닿아 멈췄습니다",
            "비교까지 가지 못했습니다"
        ])
    );
    assert_eq!(report["conditions"], Value::Null);
    assert_eq!(report["speed"], Value::Null);
    // A request the limit held back asked for nothing.
    let functions = report["functions"].as_array().unwrap();
    assert_eq!(functions.len(), 4);
    for function in functions {
        assert_eq!(function["asked"], 0, "{function}");
        assert_eq!(function["written"], false, "{function}");
        assert_eq!(function["failure"], "본문을 쓰지 못했습니다", "{function}");
    }
    // The skeleton is left as it was written, and the report names what
    // has no body.
    assert!(capped.core().contains("todo!()"));
    assert!(!capped.out.join("rustport-partial-report.json").exists());
    assert_eq!(report["core_left"], "skeleton");
    assert_eq!(
        report["missing"],
        serde_json::json!([
            "textcore::normalize",
            "textcore::edit_distance",
            "textcore::near_pairs",
            "textcore::group_pairs"
        ])
    );
    assert_eq!(
        report["not_asked"],
        serde_json::json!(["textcore::normalized"])
    );

    let limited = fill(
        &project,
        &dir.path().join("limited"),
        vec![
            Err("API Error: 429 Too Many Requests".into()),
            Ok(block(&dupfind_answer())),
        ],
        DEFAULT_LIMITS,
        None,
    );
    assert!(!limited.accepted());
    assert_eq!(limited.requests.len(), 1, "a rate limit is not retried");
    let report = limited.report();
    let stopped = report["llm"]["stopped"].as_str().unwrap();
    assert!(
        stopped.starts_with("사용 한도 오류(429)로 멈췄습니다"),
        "{stopped}"
    );
    assert!(limited.core().contains("todo!()"));
    assert_eq!(report["core_left"], "skeleton");

    // The command with an empty replay folder: the request is kept as
    // `<key>.missed.json` and no model is asked.
    let empty = dir.path().join("empty-recording");
    fs::create_dir(&empty).unwrap();
    let out_dir = dir.path().join("missed");
    let out = rustport()
        .arg("convert")
        .arg(&project)
        .args(["--partial", SELECTION, "--model", MODEL, "--replay"])
        .arg(&empty)
        .arg("--target-dir")
        .arg(target())
        .arg("--out")
        .arg(&out_dir)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1), "{}", stderr_text(&out));
    assert!(
        stderr_text(&out).contains("녹화된 응답이 없습니다"),
        "{}",
        stderr_text(&out)
    );
    let kept: Vec<String> = fs::read_dir(&empty)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(kept.len(), 1, "{kept:?}");
    assert!(kept[0].ends_with(".missed.json"), "{kept:?}");
    // The screen says what is in the folder and what has no body.
    let screen = stderr_text(&out);
    for line in [
        "수락하지 않았습니다:",
        "core는 뼈대 그대로입니다(받아들인 답이 없습니다)",
        "본문이 빠진 항목 4개(core에 todo!()로 남았거나 없습니다): textcore::normalize, textcore::edit_distance, textcore::near_pairs, textcore::group_pairs",
    ] {
        assert!(screen.contains(line), "{line}:\n{screen}");
    }
    let report: Value = serde_json::from_str(
        &fs::read_to_string(out_dir.join("rustport-partial-fill.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(report["accepted"], false);
    assert_eq!(report["llm"]["replay"], true);
    assert_eq!(report["core_left"], "skeleton");
}

/// The fill's report is a file people pass on. What stopped a replay
/// names the recording folder and the request kept in it, and that text
/// is in the report three times (what stopped the run, the reasons, the
/// call's own error): with the folder as `<replay>`, and no path of this
/// machine (security review of PR #179). The screen keeps the path.
#[test]
fn the_report_of_a_replay_that_stopped_names_no_path_of_this_machine() {
    let _serial = serial();
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("dupfind");
    copy_sample("samples/python/dupfind", &project);
    let empty = dir.path().join("empty-recording");
    fs::create_dir(&empty).unwrap();
    let out_dir = dir.path().join("out");
    let out = rustport()
        .arg("convert")
        .arg(&project)
        .args(["--partial", SELECTION, "--model", MODEL, "--replay"])
        .arg(&empty)
        .arg("--target-dir")
        .arg(target())
        .arg("--out")
        .arg(&out_dir)
        .output()
        .unwrap();
    let screen = stderr_text(&out);
    assert_eq!(out.status.code(), Some(1), "{screen}");
    let text = fs::read_to_string(out_dir.join("rustport-partial-fill.json")).unwrap();
    assert_clean(&text, &local_texts(&[dir.path()]));
    let report: Value = serde_json::from_str(&text).unwrap();
    let stopped = report["llm"]["stopped"].as_str().unwrap();
    assert!(
        stopped.contains("녹화된 응답이 없습니다: <replay>/")
            && stopped.contains("요청을 남겼습니다: <replay>/")
            && stopped.contains(".missed.json"),
        "{stopped}"
    );
    assert_eq!(report["reasons"][0], stopped);
    let error = report["llm"]["log"][0]["error"].as_str().unwrap();
    assert!(
        error.contains("녹화된 응답이 없습니다: <replay>/"),
        "{error}"
    );
    // The person at the screen is told where the request was kept.
    let kept = empty.display().to_string();
    assert!(screen.contains(&kept), "{kept}:\n{screen}");
}

/// The answers a run got before it stopped are paid for. When a rate
/// limit ends it before the first comparison they stay in the core as
/// they were received, and the report says that this code was not
/// compiled to the end. They used to go back to `todo!()`, and a rerun
/// asked for all of them again (review of PR #179).
#[test]
fn the_answers_received_before_a_stop_stay_in_the_core() {
    let _serial = serial();
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("dupfind");
    copy_sample("samples/python/dupfind", &project);
    // Does not compile, inside `near_pairs`; the request for the fix is
    // what the rate limit answers.
    let broken = with(
        &dupfind_answer(),
        "let mut pairs = Vec::new();",
        "let mut pairs: Vec<(i64, i64, i64)> = \"none\";",
    );
    let run = fill(
        &project,
        &dir.path().join("out"),
        vec![
            Ok(block(&broken)),
            Err("API Error: 429 Too Many Requests".into()),
        ],
        DEFAULT_LIMITS,
        None,
    );
    assert!(!run.accepted(), "{}", run.report());
    assert_eq!(run.requests.len(), 2, "a rate limit is not retried");
    assert_eq!(run.purposes(), ["fill", "compile_fix"]);
    // The four bodies are in the core, the one that does not compile too.
    let core = run.core();
    assert!(
        core.contains("let mut pairs: Vec<(i64, i64, i64)> = \"none\";")
            && core.contains("let cost = if ca == cb { 0 } else { 1 };")
            && !core.contains("todo!()"),
        "{core}"
    );
    let report = run.report();
    assert_eq!(report["accepted"], false);
    assert_eq!(report["core_left"], "received");
    assert_eq!(report["missing"], serde_json::json!([]));
    assert_eq!(report["conditions"], Value::Null);
    let functions = report["functions"].as_array().unwrap();
    assert_eq!(functions.len(), 4);
    for function in functions {
        assert_eq!(function["written"], true, "{function}");
        assert!(function.get("failure").is_none(), "{function}");
    }
    let notes = report["notes"].as_array().unwrap();
    assert!(
        notes.contains(&serde_json::json!(
            "컴파일도 비교도 끝내지 못해, 받은 답을 core에 그대로 남겼습니다(컴파일되는지 확인하지 못한 코드입니다)"
        )),
        "{notes:?}"
    );
    let reasons: Vec<&str> = report["reasons"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r.as_str().unwrap())
        .collect();
    assert!(
        reasons[0].starts_with("사용 한도 오류(429)로 멈췄습니다"),
        "{reasons:?}"
    );
    assert_eq!(reasons[1], "비교까지 가지 못했습니다");
    // No comparison ran: no report of one is left next to this core.
    assert!(!run.out.join("rustport-partial-report.json").exists());
}

/// A body the model was asked for and never gave is not accepted, even
/// when the comparison holds every condition: the cases of this copy
/// reach `near_pairs` and `group_pairs` with no names, so nothing calls
/// `normalize`, and a core in which it is still `todo!()` compares the
/// same as a whole one. Such a core used to be accepted without a word
/// (review of PR #179). The screen and the report name what is missing.
#[test]
fn a_core_with_a_body_missing_is_not_accepted_and_says_which() {
    let _serial = serial();
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("dupfind");
    copy_sample("samples/python/dupfind", &project);
    for entry in fs::read_dir(project.join("cases")).unwrap() {
        let entry = entry.unwrap();
        if entry.file_name() != "empty-file" {
            fs::remove_dir_all(entry.path()).unwrap();
        }
    }
    // `edit_distance` is left out of the selection: no call of it is
    // made in this case, and a chosen function nothing calls is refused
    // for that alone. The bundle still holds it and `normalize`.
    let selection = "textcore.py:near_pairs,textcore.py:group_pairs";
    let answer = dupfind_answer();
    let normalize = function_of(&answer, "normalize");
    let without = with(&answer, &normalize, "");
    let recording = dir.path().join("recording");
    let run = fill_of(
        selection,
        &project,
        &dir.path().join("out"),
        // The second answer holds no function either; a third request
        // would be the second one again and is not sent.
        vec![
            Ok(block(&without)),
            Ok(block("// normalize is not needed.\n")),
        ],
        DEFAULT_LIMITS,
        Some(&recording),
    );
    assert!(!run.accepted(), "{}", run.report());
    assert_eq!(run.purposes(), ["fill", "fill"]);
    let again = &run.requests[1].prompt;
    assert!(
        again.contains("- textcore::normalize: 응답에 이 함수가 없습니다"),
        "{again}"
    );

    // The comparison itself holds every condition.
    let compared = run.json("rustport-partial-report.json");
    assert_eq!(compared["passed"], 1, "{compared}");
    assert_eq!(compared["unchecked_functions"], serde_json::json!([]));
    let report = run.report();
    for condition in [
        "compare_passed",
        "cases_same",
        "functions_same",
        "core_failures_none",
        "all_compared",
    ] {
        assert_eq!(report["conditions"][condition], true, "{condition}");
    }
    assert_eq!(report["accepted"], false);
    assert_eq!(
        report["reasons"],
        serde_json::json!([
            "비교는 조건을 모두 채웠지만 본문이 빠진 항목이 1개 있습니다: textcore::normalize"
        ])
    );
    assert_eq!(
        report["missing"],
        serde_json::json!(["textcore::normalize"])
    );
    assert_eq!(report["core_left"], "compared");
    let normalize_entry = report["functions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["id"] == "textcore::normalize")
        .unwrap();
    assert_eq!(normalize_entry["written"], false, "{normalize_entry}");
    assert_eq!(normalize_entry["asked"], 2, "{normalize_entry}");
    assert_eq!(
        normalize_entry["failure"],
        "받아들일 수 있는 본문을 받지 못했습니다: 응답에 이 함수가 없습니다",
        "{normalize_entry}"
    );
    // The other bodies stay, next to the one that is still the skeleton's.
    let core = run.core();
    assert!(
        core.contains("fn list_slot(") && core.contains("todo!()"),
        "{core}"
    );

    // The command says it too, and ends with 1.
    let out_dir = dir.path().join("out-replayed");
    let out = rustport()
        .arg("convert")
        .arg(&project)
        .args(["--partial", selection, "--model", MODEL, "--replay"])
        .arg(&recording)
        .arg("--target-dir")
        .arg(target())
        .arg("--out")
        .arg(&out_dir)
        .output()
        .unwrap();
    let screen = stderr_text(&out);
    assert_eq!(out.status.code(), Some(1), "{}{screen}", stdout_text(&out));
    for line in [
        "수락하지 않았습니다:",
        "- 비교는 조건을 모두 채웠지만 본문이 빠진 항목이 1개 있습니다: textcore::normalize",
        "core에는 비교한 상태 가운데 수락 조건에 가장 가까운 것을 그 비교 보고서와 함께 남겼습니다",
        "본문이 빠진 항목 1개(core에 todo!()로 남았거나 없습니다): textcore::normalize",
    ] {
        assert!(screen.contains(line), "{line}:\n{screen}");
    }
    assert!(!stdout_text(&out).contains("수락했습니다"));
}

/// A compile error over a type too long to print: rustc writes the full
/// name to a file and names that file in a note, and the file's name
/// holds a hash that differs from run to run. The request for the fix
/// shows the error without that note, or its recording would never
/// replay (security review of PR #179: an answer that leaves out a
/// `collect()` is enough).
#[test]
fn a_compile_error_over_a_long_type_is_asked_about_without_the_file_rustc_names() {
    let _serial = serial();
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("dupfind");
    copy_sample("samples/python/dupfind", &project);
    // An iterator chain where a list is expected, inside `near_pairs`.
    let broken = with(
        &dupfind_answer(),
        "let mut pairs = Vec::new();",
        "let mut pairs: Vec<(i64, i64, i64)> = keys.iter().zip(lengths.iter()).enumerate().filter(|(i, _)| *i > 0).map(|(i, (key, length))| (i as i64, *length, key.len() as i64)).skip(1).step_by(2).take(100).chain(std::iter::empty()).peekable();",
    );
    let run = fill(
        &project,
        &dir.path().join("out"),
        // The script ends after the first answer: the fix is asked for
        // and not answered.
        vec![Ok(block(&broken))],
        DEFAULT_LIMITS,
        None,
    );
    assert!(!run.accepted(), "{}", run.report());
    assert_eq!(run.purposes(), ["fill", "compile_fix"]);
    assert_no_local_text(&run.requests, &[dir.path()]);
    let fix = &run.requests[1].prompt;
    assert!(
        fix.contains(
            "`cargo check` reports these errors:\n\nIn `textcore::near_pairs`:\nerror[E0308]"
        ),
        "{fix}"
    );
    for gone in ["long-type", "has been written to", "--verbose"] {
        assert!(!fix.contains(gone), "{gone}:\n{fix}");
    }
}

/// A core that takes the comparison's process down. An `edit_distance`
/// whose recursion does not end overflows the stack, and a signal ends
/// the process before it reports a call; no panic is caught. The model
/// is shown that much and asked again, like after a difference: the fill
/// used to end there with the answers thrown away (security review of PR
/// #179).
#[test]
fn a_core_that_ends_the_comparison_with_a_signal_is_asked_again() {
    let _serial = serial();
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("dupfind");
    copy_sample("samples/python/dupfind", &project);
    let answer = dupfind_answer();
    let right = function_of(&answer, "edit_distance");
    // A helper that calls itself twice, so the compiler cannot turn the
    // recursion into a loop, and whose end no run reaches.
    let endless = "fn sink(depth: u64, text: &str) -> i64 {\n    if depth == u64::MAX {\n        return 0;\n    }\n    let left = sink(depth + 1, text);\n    let right = sink(depth + 2, text);\n    left + right + text.len() as i64\n}\n\npub fn edit_distance(a: &str, b: &str) -> i64 {\n    sink(0, a) + b.len() as i64\n}\n";
    let run = fill(
        &project,
        &dir.path().join("out"),
        vec![
            Ok(block(&with(&answer, &right, endless))),
            Ok(block(&right)),
        ],
        DEFAULT_LIMITS,
        None,
    );
    assert!(run.accepted(), "{}", run.report());
    assert_eq!(run.purposes(), ["fill", "feedback"]);
    assert_no_local_text(&run.requests, &[dir.path()]);
    let feedback = &run.requests[1].prompt;
    for shown in [
        "    sink(0, a) + b.len() as i64",
        "It reports:\n\nThe comparison did not finish: `signal ",
        "` ended the process that calls the core's functions with the recorded calls, before it reported a call.",
        "Find the functions that cause these differences",
    ] {
        assert!(feedback.contains(shown), "{shown}:\n{feedback}");
    }
    let report = run.report();
    assert_eq!(report["llm"]["calls"], 2);
    assert_eq!(report["core_left"], "accepted");
    let notes = report["notes"].to_string();
    assert!(
        notes.contains(
            "채운 core로는 비교를 끝내지 못했습니다: 함수 대조가 실패했습니다(종료 코드 signal "
        ),
        "{notes}"
    );
    // The corrected function took the place of the one that fell.
    let core = run.core();
    assert!(
        core.contains("let cost = if ca == cb { 0 } else { 1 };") && !core.contains("sink(0, a)"),
        "{core}"
    );
}

/// What a fill refuses before it writes anything or starts a program.
#[test]
fn a_fill_is_refused_before_anything_is_written() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("dupfind");
    copy_sample("samples/python/dupfind", &project);
    let out_dir = dir.path().join("out");
    // No program can start in these runs: they must end before one would.
    let nowhere = dir.path().join("no-programs");
    fs::create_dir(&nowhere).unwrap();
    let refused = |project: &Path, args: &[&str], dir_arg: Option<(&str, &Path)>| -> String {
        let mut run = rustport();
        run.env("PATH", &nowhere)
            .arg("convert")
            .arg(project)
            .args(["--partial", SELECTION])
            .args(args);
        if let Some((flag, path)) = dir_arg {
            run.arg(flag).arg(path);
        }
        let out = run.arg("--out").arg(&out_dir).output().unwrap();
        assert_eq!(out.status.code(), Some(2), "{}", stderr_text(&out));
        assert!(!out_dir.exists(), "a refused fill wrote {out_dir:?}");
        stderr_text(&out)
    };

    // A recording folder that already holds something.
    let used = dir.path().join("used-recording");
    write(&used.join("old.json"), "{}\n");
    let text = refused(&project, &[], Some(("--record-llm", &used)));
    assert!(
        text.contains("--record-llm 폴더가 비어 있지 않습니다"),
        "{text}"
    );

    // A project without cases: nothing could be accepted.
    let plain = dir.path().join("plain");
    copy_tree(&project.join("src"), &plain.join("src"));
    let replay = dir.path().join("replay");
    fs::create_dir(&replay).unwrap();
    let text = refused(&plain, &["--lang", "python"], Some(("--replay", &replay)));
    assert!(
        text.contains("sample.toml이 없습니다") && text.contains("--skeleton-only"),
        "{text}"
    );

    // A sample whose cases folder is empty: its loader refuses it, here
    // and not after the calls.
    let no_cases = dir.path().join("no-cases");
    copy_tree(&project.join("src"), &no_cases.join("src"));
    fs::copy(project.join("sample.toml"), no_cases.join("sample.toml")).unwrap();
    fs::create_dir(no_cases.join("cases")).unwrap();
    let text = refused(&no_cases, &[], Some(("--replay", &replay)));
    assert!(text.contains("케이스가 하나도 없습니다"), "{text}");

    // Only the skeleton: no model, so nothing to record or replay.
    let text = refused(&project, &["--skeleton-only"], Some(("--replay", &replay)));
    assert!(
        text.contains("--skeleton-only에는 --record-llm과 --replay를 쓸 수 없습니다"),
        "{text}"
    );
    let fresh = dir.path().join("fresh-recording");
    let text = refused(
        &project,
        &["--skeleton-only"],
        Some(("--record-llm", &fresh)),
    );
    assert!(
        text.contains("--skeleton-only에는 --record-llm과 --replay를 쓸 수 없습니다"),
        "{text}"
    );
    assert!(!fresh.exists(), "{fresh:?}");
}

/// What `convert --partial --replay` says of a recording folder whose
/// recording info is `info`, for dupfind and [`SELECTION`] in the folder
/// `dir`. The command must refuse the folder: it ends with 2 and writes
/// no output folder.
fn refused_replay(dir: &Path, info: &str) -> String {
    let project = dir.join("dupfind");
    if !project.exists() {
        copy_sample("samples/python/dupfind", &project);
    }
    let out_dir = dir.join("out");
    let recording = dir.join("recording");
    write(&recording.join("rustport-recording.json"), info);
    let out = rustport()
        .arg("convert")
        .arg(&project)
        .args(["--partial", SELECTION, "--model", MODEL, "--replay"])
        .arg(&recording)
        .arg("--target-dir")
        .arg(target())
        .arg("--out")
        .arg(&out_dir)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2), "{}", stderr_text(&out));
    assert!(!out_dir.exists(), "a refused replay wrote {out_dir:?}");
    stderr_text(&out)
}

/// A replay folder made for something else is refused before the folder
/// is written: a whole conversion's recording, another selection's, and
/// the same selection's in another order.
#[test]
fn a_recording_of_something_else_is_not_replayed() {
    let _serial = serial();
    let dir = tempfile::tempdir().unwrap();
    let replay = |info: &str| refused_replay(dir.path(), info);
    let text = replay("{\"frontend\": \"python 3.13\"}\n");
    assert!(
        text.contains("부분 변환(convert --partial)의 녹화가 아닙니다"),
        "{text}"
    );
    let text = replay(
        "{\"kind\": \"partial\", \"lang\": \"python\", \"selected\": [\"textcore.py:fingerprint\"]}\n",
    );
    assert!(
        text.contains("다른 선택으로 만들었습니다")
            && text.contains("녹화: python textcore.py:fingerprint"),
        "{text}"
    );
    // The same functions in another order: the requests follow the order
    // of the selection, so no answer of the recording would be found
    // (review of PR #179).
    let text = replay(
        "{\"kind\": \"partial\", \"lang\": \"python\", \"selected\": [\"textcore.py:edit_distance\", \"textcore.py:near_pairs\", \"textcore.py:group_pairs\"]}\n",
    );
    assert!(
        text.contains("같은 함수를 다른 순서로 골라 만들었습니다(녹화: python textcore.py:edit_distance, textcore.py:near_pairs, textcore.py:group_pairs / 지금: python textcore.py:near_pairs, textcore.py:edit_distance, textcore.py:group_pairs)")
            && text.contains("녹화와 같은 순서로 고르세요"),
        "{text}"
    );
}

/// What a recording says of itself reaches the screen with its control
/// characters escaped: a forged recording folder cannot write an escape
/// sequence to the terminal. The language used to be printed as it was
/// (security review of PR #179).
#[test]
fn what_a_forged_recording_says_of_itself_reaches_the_screen_escaped() {
    let _serial = serial();
    let dir = tempfile::tempdir().unwrap();
    let text = refused_replay(
        dir.path(),
        "{\"kind\": \"partial\", \"lang\": \"py\\u001b[2Jthon\", \"selected\": [\"textcore.py:\\u001b[1mfingerprint\"]}\n",
    );
    assert!(!text.contains('\u{1b}'), "{text:?}");
    assert!(
        text.contains("녹화: py\\u{1b}[2Jthon textcore.py:\\u{1b}[1mfingerprint"),
        "{text}"
    );
}

/// The recordings of real partial conversions
/// (`tests/replay/partial-<py|ts|c>-<sample>/`, made with `--record-llm`)
/// replay through the command with no model, on a copy of the sample
/// without its reference folders, and are accepted on the five
/// conditions. A replay finds an answer only under the exact prompt, so
/// this holds the prompts of those conversions in place too. Until a
/// recording is committed there is none to replay: the test says so and
/// passes.
#[test]
fn every_recorded_partial_conversion_replays_and_is_accepted() {
    let _serial = serial();
    let replays = repo().join("tests/replay");
    let mut names: Vec<String> = fs::read_dir(&replays)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|name| name.starts_with("partial-"))
        .collect();
    names.sort();
    for name in &names {
        let rest = name.strip_prefix("partial-").unwrap();
        let (lang, sample) = rest
            .split_once('-')
            .unwrap_or_else(|| panic!("{name}: the name is partial-<py|ts|c>-<sample>"));
        let samples = match lang {
            "py" => "python",
            "ts" => "ts",
            "c" => "c",
            other => panic!("{name}: no language {other}"),
        };
        let recording = replays.join(name);
        let info = read_json(&recording.join("rustport-recording.json"));
        assert_eq!(info["kind"], "partial", "{name}");
        let selected: Vec<&str> = info["selected"]
            .as_array()
            .unwrap_or_else(|| panic!("{name}: no selection"))
            .iter()
            .map(|id| id.as_str().unwrap())
            .collect();
        assert!(!selected.is_empty(), "{name}");
        let selection = selected.join(",");
        // The model's name is part of a recording's key: the replay asks
        // under the name the recording was made with.
        let answer = fs::read_dir(&recording)
            .unwrap()
            .map(|e| e.unwrap().path())
            .find(|path| {
                let file = path.file_name().unwrap().to_string_lossy().into_owned();
                file.ends_with(".json")
                    && !file.ends_with(".missed.json")
                    && file != "rustport-recording.json"
            })
            .unwrap_or_else(|| panic!("{name}: no recorded answer"));
        let model = read_json(&answer)["request"]["model"]
            .as_str()
            .unwrap_or_else(|| panic!("{name}: no model in {answer:?}"))
            .to_string();

        let dir = tempfile::tempdir().unwrap();
        let project = dir.path().join("project");
        copy_sample(&format!("samples/{samples}/{sample}"), &project);
        // A copy of the recording: a request it does not hold is written
        // into the folder it is replayed from.
        let copy = dir.path().join("recording");
        copy_tree(&recording, &copy);
        let out_dir = dir.path().join("out");
        let out = rustport()
            .arg("convert")
            .arg(&project)
            .args(["--partial", &selection, "--model", &model, "--replay"])
            .arg(&copy)
            .arg("--target-dir")
            .arg(target())
            .arg("--out")
            .arg(&out_dir)
            .output()
            .unwrap();
        assert_eq!(
            out.status.code(),
            Some(0),
            "{name}:\n{}{}",
            stdout_text(&out),
            stderr_text(&out)
        );
        let report = read_json(&out_dir.join("rustport-partial-fill.json"));
        assert_eq!(report["accepted"], true, "{name}: {report}");
        for condition in [
            "compare_passed",
            "cases_same",
            "functions_same",
            "core_failures_none",
            "all_compared",
        ] {
            assert_eq!(report["conditions"][condition], true, "{name}: {condition}");
        }
        assert_eq!(report["llm"]["replay"], true, "{name}");
        let calls = report["llm"]["calls"].as_u64().unwrap();
        assert!((1..=40).contains(&calls), "{name}: {calls} calls");
    }
    eprintln!("partial recordings replayed: {}", names.len());
}

/// Until their own fills land, a TypeScript or C project is told so and
/// nothing is written.
#[test]
fn a_typescript_or_c_fill_is_refused_for_now() {
    let dir = tempfile::tempdir().unwrap();
    for (sample, selection) in [
        ("samples/ts/namematch", "matchcore.ts:distance"),
        ("samples/c/blockpack", "pack.c:rle_encode"),
    ] {
        let out_dir = dir.path().join("out");
        let replay = dir.path().join("replay");
        fs::create_dir_all(&replay).unwrap();
        let out = rustport()
            .arg("convert")
            .arg(repo().join(sample))
            .args(["--partial", selection, "--replay"])
            .arg(&replay)
            .arg("--out")
            .arg(&out_dir)
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(2), "{}", stderr_text(&out));
        assert!(
            stderr_text(&out).contains("아직 Python 프로젝트만 됩니다"),
            "{}",
            stderr_text(&out)
        );
        assert!(!out_dir.exists());
    }
}
