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
/// The chosen functions of namematch; the bundle adds `fold` and
/// `similarity`.
const TS_SELECTION: &str = "matchcore.ts:matchAll,matchcore.ts:rank,matchcore.ts:distance";
/// The chosen functions of blockpack; the bundle adds `adler32`,
/// `get_le32`, `put_le32` and `rle_decode`.
const C_SELECTION: &str = "pack.c:pack_block,pack.c:rle_encode,pack.c:unpack_block";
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

/// A hand-written answer of `tests/fixtures/partial-fill/`.
fn answer(file: &str) -> String {
    fs::read_to_string(repo().join("tests/fixtures/partial-fill").join(file)).unwrap()
}

/// The hand-written bodies of dupfind's core.
fn dupfind_answer() -> String {
    answer("dupfind/textcore.rs")
}

/// The hand-written bodies of namematch's core.
fn namematch_answer() -> String {
    answer("namematch/matchcore.rs")
}

/// The hand-written bodies of blockpack's core.
fn blockpack_answer() -> String {
    answer("blockpack/pack.rs")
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

    /// A file of the result folder.
    fn file(&self, path: &str) -> String {
        fs::read_to_string(self.out.join(path)).unwrap()
    }

    /// dupfind's core as the fill left it.
    fn core(&self) -> String {
        self.file("core/src/textcore.rs")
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

/// The answers a recording folder holds: its files without the
/// recording's info, sorted.
fn answers_in(recording: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(recording)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|name| name != "rustport-recording.json")
        .collect();
    names.sort();
    names
}

/// Replays the recording of a partial conversion with nothing but what
/// the recording holds, the way a committed one is replayed: on a copy of
/// `sample` without its reference folders (`work/project`), with the
/// selection its info names and under the model its answers were asked
/// of, through the command, into `work/out`. No model is asked, and the
/// fill must be accepted on the five conditions. Returns the fill's
/// report.
fn replay_recorded(name: &str, sample: &str, recording: &Path, work: &Path) -> Value {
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
    let answer = fs::read_dir(recording)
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

    let project = work.join("project");
    copy_sample(sample, &project);
    // A copy of the recording: a request it does not hold is written
    // into the folder it is replayed from.
    let copy = work.join("recording");
    copy_tree(recording, &copy);
    let out_dir = work.join("out");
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
    assert!(
        stdout_text(&out).contains("수락했습니다"),
        "{name}:\n{}",
        stdout_text(&out)
    );
    assert_eq!(
        answers_in(&copy),
        answers_in(recording),
        "{name}: a replay adds no file"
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
    report
}

/// The report of a fill that one request was enough for: accepted on all
/// five conditions, the functions `ids` in the skeleton's order, each
/// written by that request; the speed section under `speed_rule`.
fn assert_one_request_was_enough(run: &Run, lang: &str, ids: &[&str], speed_rule: &str) {
    let report = run.report();
    assert_eq!(report["schema_version"], 1);
    assert_eq!(report["lang"], lang);
    assert_eq!(report["accepted"], true, "{report}");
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
    let written: Vec<&str> = functions
        .iter()
        .map(|f| f["id"].as_str().unwrap())
        .collect();
    assert_eq!(written, ids);
    for function in functions {
        assert_eq!(function["written"], true, "{function}");
        assert_eq!(function["asked"], 1, "{function}");
        assert_eq!(function["compile_fixes"], 0, "{function}");
        assert!(function.get("failure").is_none(), "{function}");
    }
    // The folder holds the accepted core, with every body asked for.
    assert_eq!(report["core_left"], "accepted");
    assert_eq!(report["missing"], serde_json::json!([]));
    assert_eq!(report["llm"]["model"], MODEL);
    assert_eq!(report["llm"]["calls"], 1);
    assert_eq!(report["llm"]["replay"], false);
    assert_eq!(run.purposes(), ["fill"]);
    assert_eq!(report["speed"]["rule"], speed_rule);
    assert!(report["speed"]["original_ms"].as_f64().unwrap() > 0.0);
    assert!(report["speed"]["partial_ms"].as_f64().unwrap() > 0.0);
    assert!(report["speed"]["met"].is_boolean());
    run.assert_heaviest_case(speed_rule);
}

/// The times a comparison measures: none may be in a request, the next
/// run's would differ.
const MEASURED: [&str; 7] = [
    "original_ms",
    "partial_ms",
    "original_us",
    "rust_us",
    "boundary_us",
    "speedup",
    "\"bench\"",
];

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
    let answers = answers_in(&recording);
    assert_eq!(answers.len(), 1, "{answers:?}");
    assert_recording_is_clean(&recording, MARKER, &[dir.path()]);

    // The command replays it the way a committed recording is replayed:
    // from what the recording holds, on a copy without the reference
    // folders under another folder name.
    let work = dir.path().join("replayed");
    let again = replay_recorded("dupfind", "samples/python/dupfind", &recording, &work);
    assert_eq!(again["llm"]["calls"], 1);
    assert_eq!(
        fs::read_to_string(work.join("out/core/src/textcore.rs")).unwrap(),
        core
    );
}

/// A selection over two files (dupfind's `edit_distance` and the
/// `read_names` of `handlers.py`): each module of the core gets a request
/// of its own, in the skeleton's order, that shows the original of what
/// that module is asked and of no other function, while both show the
/// whole core's outline and how the boundary calls each chosen function.
/// Each answer lands in its module's file, and the recording of the two
/// replays. (`textcore.py` brings its module value `_NORMALIZED` along:
/// the skeleton keeps a module's values whether or not a chosen function
/// uses them. No function of this core reads it, so both requests say it
/// is left out and neither asks for it.)
#[test]
fn a_selection_over_two_files_is_asked_one_module_at_a_time() {
    let _serial = serial();
    const TWO_FILES: &str = "textcore.py:edit_distance,handlers.py:read_names";
    /// How the boundary calls the chosen functions, in the order chosen.
    const BOUNDARY: &str = "- Python function `edit_distance` of `textcore.py` calls `partial_core::textcore::edit_distance`: `a`: `String` by reference, `b`: `String` by reference; the result is `i64`.\n- Python function `read_names` of `handlers.py` calls `partial_core::handlers::read_names`: `body`: `String` by reference; the result is `Vec<String>`.\n";
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("dupfind");
    copy_sample("samples/python/dupfind", &project);
    let recording = dir.path().join("recording");
    let textcore_answer = function_of(&dupfind_answer(), "edit_distance");
    let run = fill_of(
        TWO_FILES,
        &project,
        &dir.path().join("out"),
        vec![
            Ok(block(&answer("dupfind/handlers.rs"))),
            Ok(block(&textcore_answer)),
        ],
        DEFAULT_LIMITS,
        Some(&recording),
    );
    assert!(run.accepted(), "{}", run.report());
    assert_eq!(run.purposes(), ["fill", "fill"]);
    assert_eq!(run.requests.len(), 2);
    assert_no_local_text(&run.requests, &[dir.path()]);

    // What each request shows of the original and asks, and what of the
    // original it leaves out. The first is whole: one function shown, one
    // asked.
    let asked: [(&[&str], &[&str]); 2] = [
        (
            &[
                "Python `handlers.py`, only the declarations to convert:\n\n```python\ndef read_names(body: str) -> list[str]:\n    return [line for line in body.splitlines() if line.strip()]\n```\n\nWrite these functions of src/handlers.rs, converted from `handlers.py`:\n- `pub fn read_names(body: &str) -> Vec<String>` (free function, Python `read_names`).\n\nReply with",
            ],
            &["def edit_distance", "def dupes", "def digest", "def stamp"],
        ),
        (
            &[
                "Python `textcore.py`, only the declarations to convert:\n\n```python\ndef edit_distance(a: str, b: str) -> int:\n",
                "Write these functions of src/textcore.rs, converted from `textcore.py`:\n- `pub fn edit_distance(a: &str, b: &str) -> i64` (free function, Python `edit_distance`).\n\nReply with",
            ],
            &[
                "def read_names",
                "def normalize",
                "def cached_normalize",
                "def near_pairs",
                "def group_pairs",
            ],
        ),
    ];
    for (request, (shown, hidden)) in run.requests.iter().zip(asked) {
        let prompt = &request.prompt;
        for &text in shown {
            assert!(prompt.contains(text), "{text}:\n{prompt}");
        }
        for &text in hidden {
            assert!(!prompt.contains(text), "{text}:\n{prompt}");
        }
        // Both see the whole core's outline, the value that is left out
        // of it, and how the boundary calls each chosen function. Neither
        // shows that value's original or asks for it.
        for text in [
            "pub fn read_names(body: &str) -> Vec<String>",
            "pub fn edit_distance(a: &str, b: &str) -> i64",
            "Not part of this conversion, because no function of the core reads them: `textcore::normalized` (Python `_NORMALIZED`). Do not write them and do not use them.\n\n",
            BOUNDARY,
        ] {
            assert!(prompt.contains(text), "{text}:\n{prompt}");
        }
        for text in ["_NORMALIZED = {}", "free function `normalized`"] {
            assert!(!prompt.contains(text), "{text}:\n{prompt}");
        }
    }

    // The report: every slot asked once, in the modules' order.
    let report = run.report();
    let functions = report["functions"].as_array().unwrap();
    let written: Vec<(&str, &str)> = functions
        .iter()
        .map(|f| {
            (
                f["id"].as_str().unwrap(),
                f["signature_by"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        written,
        [
            ("handlers::read_names", "rules"),
            ("textcore::edit_distance", "rules"),
        ]
    );
    for function in functions {
        assert_eq!(function["written"], true, "{function}");
        assert_eq!(function["asked"], 1, "{function}");
        assert_eq!(function["compile_fixes"], 0, "{function}");
        assert!(function.get("failure").is_none(), "{function}");
    }
    assert_eq!(report["core_left"], "accepted");
    assert_eq!(report["missing"], serde_json::json!([]));
    assert_eq!(
        report["not_asked"],
        serde_json::json!(["textcore::normalized"])
    );
    assert_eq!(report["llm"]["calls"], 2);
    let modules: Vec<&str> = report["llm"]["log"]
        .as_array()
        .unwrap()
        .iter()
        .map(|call| call["module"].as_str().unwrap())
        .collect();
    assert_eq!(modules, ["handlers", "textcore"]);
    let compared = run.json("rustport-partial-report.json");
    assert_eq!(compared["passed"], 15);
    assert_eq!(compared["unchecked_functions"], serde_json::json!([]));

    // Each answer is in its own module's file and nowhere else.
    let (handlers, textcore) = (
        run.file("core/src/handlers.rs"),
        run.file("core/src/textcore.rs"),
    );
    assert!(
        handlers.contains("py::splitlines(body, false)"),
        "{handlers}"
    );
    assert!(!handlers.contains("fn edit_distance"), "{handlers}");
    assert!(
        textcore.contains("let cost = if ca == cb { 0 } else { 1 };"),
        "{textcore}"
    );
    assert!(!textcore.contains("fn read_names"), "{textcore}");

    // The recording holds both answers and replays from itself.
    let info = read_json(&recording.join("rustport-recording.json"));
    assert_eq!(
        info["selected"],
        serde_json::json!(["textcore.py:edit_distance", "handlers.py:read_names"])
    );
    assert_eq!(answers_in(&recording).len(), 2);
    let work = dir.path().join("replayed");
    let again = replay_recorded("dupfind", "samples/python/dupfind", &recording, &work);
    assert_eq!(again["llm"]["calls"], 2);
    for (file, core) in [
        ("out/core/src/handlers.rs", &handlers),
        ("out/core/src/textcore.rs", &textcore),
    ] {
        assert_eq!(&fs::read_to_string(work.join(file)).unwrap(), core);
    }
}

/// An exception class in a chosen Python file (one the test adds to a copy
/// of dupfind's `textcore.py`; no function raises it): the request shows
/// the class whole, once, in place of its `__init__` alone, and asks for
/// the constructor with the functions. The TypeScript side of the same
/// rule is `an_exception_class_of_a_chosen_file_is_shown_whole`.
#[test]
fn a_python_exception_class_of_a_chosen_file_is_shown_whole() {
    let _serial = serial();
    const CLASS: &str = "\
class EmptyName(ValueError):
    def __init__(self, index: int):
        super().__init__(\"a name is empty\")
        self.index = index
";
    const CONSTRUCTOR: &str = "\
impl EmptyName {
    pub fn new(index: i64) -> Self {
        EmptyName {
            message: \"a name is empty\".to_string(),
            index,
        }
    }
}
";
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("dupfind");
    copy_sample("samples/python/dupfind", &project);
    let file = project.join("src/textcore.py");
    let original = fs::read_to_string(&file).unwrap();
    write(&file, &format!("{original}\n\n{CLASS}"));
    let run = fill(
        &project,
        &dir.path().join("out"),
        vec![Ok(block(&format!("{}\n{CONSTRUCTOR}", dupfind_answer())))],
        DEFAULT_LIMITS,
        None,
    );
    assert!(run.accepted(), "{}", run.report());
    assert_eq!(run.requests.len(), 1);
    let prompt = &run.requests[0].prompt;

    // The class as the file has it, last as in the file, and its
    // `__init__` nowhere a second time.
    assert!(
        prompt.contains(&format!(
            "\n\n{CLASS}```\n\nWrite these functions of src/textcore.rs, converted from `textcore.py`:\n"
        )),
        "{prompt}"
    );
    for once in [
        "class EmptyName(ValueError):",
        "def __init__(self, index: int):",
        "def near_pairs(",
    ] {
        assert_eq!(prompt.matches(once).count(), 1, "{once}:\n{prompt}");
    }
    assert!(
        prompt.contains(
            "- `pub fn new(index: i64) -> Self` (method of `EmptyName`, Python `constructor`). It is the Python constructor and returns the new value.\n\nReply with"
        ),
        "{prompt}"
    );

    assert_one_request_was_enough(
        &run,
        "python",
        &[
            "textcore::normalize",
            "textcore::edit_distance",
            "textcore::near_pairs",
            "textcore::group_pairs",
            "textcore::EmptyName::new",
        ],
        "faster",
    );
    let constructor = &run.report()["functions"][4];
    assert_eq!(constructor["kind"], "constructor", "{constructor}");
    // The frontend names a class's `__init__` as TypeScript's constructor.
    assert_eq!(constructor["original"], "constructor", "{constructor}");
    assert_eq!(constructor["signature_by"], "rules", "{constructor}");
    let compared = run.json("rustport-partial-report.json");
    assert_eq!(compared["passed"], 15);
    assert_eq!(compared["unchecked_functions"], serde_json::json!([]));
    let core = run.file("core/src/textcore.rs");
    assert!(
        core.contains("message: \"a name is empty\".to_string(),") && !core.contains("todo!()"),
        "{core}"
    );
}

/// A record class in a chosen Python file (one the test adds to a copy of
/// dupfind's `textcore.py`) whose constructor the rules leave to the
/// model, because a default is no literal, and that no function of the
/// core builds: the constructor is not asked for. Asked for, it stayed
/// without a body after the answer here (the functions alone), and a core
/// with a body missing is not accepted (second re-review of PR #179). The
/// request names it in a sentence and shows nothing of the class; the
/// note on the screen and the report name it too.
#[test]
fn the_constructor_of_a_record_class_the_core_does_not_build_is_not_asked_for() {
    let _serial = serial();
    const CLASS: &str = "\
from dataclasses import dataclass


@dataclass
class Tally:
    name: str
    weight: int = 2 * 3
";
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("dupfind");
    copy_sample("samples/python/dupfind", &project);
    let file = project.join("src/textcore.py");
    let original = fs::read_to_string(&file).unwrap();
    write(&file, &format!("{original}\n\n{CLASS}"));
    let run = fill(
        &project,
        &dir.path().join("out"),
        vec![Ok(block(&dupfind_answer()))],
        DEFAULT_LIMITS,
        None,
    );
    assert!(run.accepted(), "{}", run.report());
    assert_one_request_was_enough(
        &run,
        "python",
        &[
            "textcore::normalize",
            "textcore::edit_distance",
            "textcore::near_pairs",
            "textcore::group_pairs",
        ],
        "faster",
    );
    let prompt = &run.requests[0].prompt;
    assert!(
        prompt.contains(
            "Not written in this conversion, because no function of the core makes a value of their class: `textcore::Tally::new`. Do not write them and do not call them.\n\n"
        ),
        "{prompt}"
    );
    for hidden in ["weight: int = 2 * 3", "method of `Tally`"] {
        assert!(!prompt.contains(hidden), "{hidden}:\n{prompt}");
    }

    let report = run.report();
    let mut not_asked: Vec<&str> = report["not_asked"]
        .as_array()
        .unwrap()
        .iter()
        .map(|id| id.as_str().unwrap())
        .collect();
    not_asked.sort_unstable();
    assert_eq!(not_asked, ["textcore::Tally::new", "textcore::normalized"]);
    let notes = report["notes"].as_array().unwrap();
    assert!(
        notes.contains(&serde_json::json!(
            "core의 어떤 함수도 만들지 않는 클래스의 생성자 1개는 모델에 묻지 않습니다(core에는 뼈대대로 남습니다): textcore::Tally::new"
        )),
        "{notes:?}"
    );
    // The class is in the core as the rules wrote it.
    let core = run.file("core/src/textcore.rs");
    assert!(core.contains("pub struct Tally {"), "{core}");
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
    for time in MEASURED {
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

/// Issue #416: more modules to fill than calls stop the fill before the
/// first request, with the skeleton left and a report. (The constant the
/// function reads is in a module of its own; as many calls as modules
/// are enough, as the test above shows.)
#[test]
fn more_modules_to_fill_than_calls_stop_the_fill_before_the_first_call() {
    let _serial = serial();
    let dir = tempfile::tempdir().unwrap();
    let project = rates_project(dir.path());
    let table = "pub fn rates() -> IndexMap<String, i64> {\n    (0..5_i64).map(|i| (i.to_string(), i * 2)).collect()\n}\n";
    for (max_calls, sent) in [(1, 0), (2, 2)] {
        let run = fill_of(
            "calc.py:rate",
            &project,
            &dir.path().join(format!("out-{max_calls}")),
            vec![Ok(block(table)), Err("no more".into())],
            Limits {
                max_calls,
                ..DEFAULT_LIMITS
            },
            None,
        );
        assert!(!run.accepted());
        assert_eq!(run.requests.len(), sent);
        let report = run.report();
        assert_eq!(report["llm"]["calls"], sent);
        if sent > 0 {
            continue;
        }
        let why = "채울 모듈이 2개로 LLM 호출 상한(1회)보다 많아 모델을 부르지 않고 멈췄습니다(모듈마다 한 번은 물어야 합니다). --partial에 함수를 더 적게 고르거나, 뼈대만 쓰려면 --skeleton-only를 붙이세요";
        assert_eq!(report["llm"]["stopped"], why);
        assert_eq!(
            report["reasons"],
            serde_json::json!([why, "비교까지 가지 못했습니다"])
        );
        assert_eq!(report["core_left"], "skeleton");
        assert_eq!(
            report["missing"],
            serde_json::json!(["consts::rates", "calc::rate"])
        );
        assert!(run.file("core/src/calc.rs").contains("todo!()"));
    }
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
        // The first answer holds no function, and asking again is past
        // the cap. (A cap below the number of modules is the test above.)
        vec![Ok(block("")), Ok(block(&dupfind_answer()))],
        Limits {
            max_calls: 1,
            ..DEFAULT_LIMITS
        },
        None,
    );
    assert!(!capped.accepted());
    assert_eq!(capped.requests.len(), 1, "nothing is sent past the cap");
    let report = capped.report();
    assert_eq!(report["accepted"], false);
    assert_eq!(report["llm"]["calls"], 1);
    assert_eq!(
        report["llm"]["stopped"],
        "LLM 호출 상한(1회)에 닿아 멈췄습니다"
    );
    assert_eq!(
        report["reasons"],
        serde_json::json!([
            "LLM 호출 상한(1회)에 닿아 멈췄습니다",
            "비교까지 가지 못했습니다"
        ])
    );
    assert_eq!(report["conditions"], Value::Null);
    assert_eq!(report["speed"], Value::Null);
    // A request the limit held back asked for nothing: one was sent.
    let functions = report["functions"].as_array().unwrap();
    assert_eq!(functions.len(), 4);
    for function in functions {
        assert_eq!(function["asked"], 1, "{function}");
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
/// conditions ([`replay_recorded`], which the accepted fills above and
/// below also put their scripted recordings through). A replay finds an
/// answer only under the exact prompt, so this holds the prompts of
/// those conversions in place too.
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
    for name in ["c-blockpack", "py-dupfind", "ts-namematch"] {
        let name = format!("partial-{name}");
        assert!(names.contains(&name), "{name} in {names:?}");
    }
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
        let dir = tempfile::tempdir().unwrap();
        replay_recorded(
            name,
            &format!("samples/{samples}/{sample}"),
            &replays.join(name),
            dir.path(),
        );
    }
    eprintln!("partial recordings replayed: {}", names.len());
}

/// A TypeScript fill (namematch): the request shows the bundle's
/// functions with the `js` runtime and how the boundary calls them, the
/// hand-written bodies are accepted, and the recording replays through
/// the command on a copy without the reference folder.
#[test]
fn a_typescript_fill_is_accepted_and_its_recording_replays() {
    let _serial = serial();
    const MARKER: &str = "RUSTPORT_REFERENCE_MARKER_c41d07";
    let dir = tempfile::tempdir().unwrap();
    let marked = dir.path().join("marked");
    copy_sample("samples/ts/namematch", &marked);
    for file in [
        "reference-partial/core/src/matchcore.rs",
        "reference-partial/core/src/lib.rs",
        "reference-partial/rustport-partial.toml",
        "reference-rust/src/main.rs",
        "reference-rust/src/matchcore.rs",
    ] {
        write(&marked.join(file), &format!("// {MARKER}\n"));
    }
    let recording = dir.path().join("recording");
    let run = fill_of(
        TS_SELECTION,
        &marked,
        &dir.path().join("out"),
        vec![Ok(block(&namematch_answer()))],
        DEFAULT_LIMITS,
        Some(&recording),
    );
    assert!(run.accepted(), "{}", run.report());

    // One request: the five functions of the one module.
    assert_eq!(run.requests.len(), 1);
    let request = &run.requests[0];
    assert_eq!(request.model, MODEL);
    assert!(
        request
            .system
            .starts_with("You translate TypeScript functions into Rust for a partial conversion."),
        "{}",
        request.system
    );
    assert_no_local_text(&run.requests, &[dir.path()]);
    for text in [&request.system, &request.prompt] {
        assert!(!text.contains(MARKER), "{text}");
    }
    for shown in [
        // The runtime a core may use, and the original of the bundle's
        // functions.
        "The runtime module `crate::js` (src/js.rs), imported in every module as `js`:",
        "TypeScript `matchcore.ts`, only the declarations to convert:",
        "function fold(text: string): string {",
        "function distance(a: string, b: string): number {",
        "function similarity(a: string, b: string): number {",
        "function rank(catalog: string[], query: string, limit: number): Match[] {",
        "function matchAll(catalog: string[], queries: string[], limit: number): Map<string, Match[]> {",
        // What it is asked, and how the boundary calls it.
        "Write these functions of src/matchcore.rs, converted from `matchcore.ts`:",
        "- `pub fn distance(a: &str, b: &str) -> f64` (free function, TypeScript `distance`).",
        "- TypeScript function `matchAll` of `matchcore.ts` calls `partial_core::matchcore::match_all`: `catalog`: `Vec<String>` by reference (TypeScript `string[]`), `queries`: `Vec<String>` by reference (TypeScript `string[]`), `limit`: `f64` by value (TypeScript `number`); the result is `indexmap::IndexMap<String, Vec<partial_core::matchcore::Match>>` (TypeScript `Map<string, Match[]>`), and an `Err` is thrown in TypeScript.",
    ] {
        assert!(
            request.prompt.contains(shown),
            "{shown}:\n{}",
            request.prompt
        );
    }
    // No other function of the file.
    for hidden in ["function summarize", "no query reached the threshold"] {
        assert!(
            !request.prompt.contains(hidden),
            "{hidden}:\n{}",
            request.prompt
        );
    }

    assert_one_request_was_enough(
        &run,
        "ts",
        &[
            "matchcore::fold",
            "matchcore::distance",
            "matchcore::similarity",
            "matchcore::rank",
            "matchcore::match_all",
        ],
        "faster",
    );
    for function in run.report()["functions"].as_array().unwrap() {
        assert_eq!(function["signature_by"], "rules", "{function}");
    }
    let compared = run.json("rustport-partial-report.json");
    assert_eq!(compared["passed"], 14);
    assert_eq!(compared["unchecked_functions"], serde_json::json!([]));
    let core = run.file("core/src/matchcore.rs");
    assert!(
        core.contains("let longest = js::len(&x).max(js::len(&y));") && !core.contains("todo!()"),
        "{core}"
    );

    // The recording: its info and the one answer.
    let info = read_json(&recording.join("rustport-recording.json"));
    assert_eq!(info["kind"], "partial");
    assert_eq!(info["lang"], "ts");
    assert_eq!(info["selected"].as_array().unwrap().len(), 3);
    let answers = answers_in(&recording);
    assert_eq!(answers.len(), 1, "{answers:?}");
    assert_recording_is_clean(&recording, MARKER, &[dir.path()]);

    // The command replays it the way a committed recording is replayed.
    let work = dir.path().join("replayed");
    let again = replay_recorded("namematch", "samples/ts/namematch", &recording, &work);
    assert_eq!(again["llm"]["calls"], 1);
    assert_eq!(
        fs::read_to_string(work.join("out/core/src/matchcore.rs")).unwrap(),
        core
    );
}

/// An exception class in a chosen file (here one the test adds to a copy
/// of namematch's `matchcore.ts`; no function uses it): the rules keep
/// the class whole, so the request shows it whole, once, where its
/// constructor alone would say neither what it extends nor its fields,
/// and asks for the constructor with the functions.
#[test]
fn an_exception_class_of_a_chosen_file_is_shown_whole() {
    let _serial = serial();
    const CLASS: &str = "\
export class EmptyQuery extends Error {
  readonly query: string;

  constructor(query: string) {
    super(\"the query is empty\");
    this.name = \"EmptyQuery\";
    this.query = query;
  }
}
";
    const CONSTRUCTOR: &str = "\
impl EmptyQuery {
    pub fn new(query: &str) -> Self {
        EmptyQuery {
            name: \"EmptyQuery\".to_string(),
            message: \"the query is empty\".to_string(),
            query: query.to_string(),
        }
    }
}
";
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("namematch");
    copy_sample("samples/ts/namematch", &project);
    let file = project.join("src/matchcore.ts");
    let original = fs::read_to_string(&file).unwrap();
    write(&file, &format!("{original}\n{CLASS}"));
    let run = fill_of(
        TS_SELECTION,
        &project,
        &dir.path().join("out"),
        vec![Ok(block(&format!("{}\n{CONSTRUCTOR}", namematch_answer())))],
        DEFAULT_LIMITS,
        None,
    );
    assert!(run.accepted(), "{}", run.report());
    assert_eq!(run.requests.len(), 1);
    let prompt = &run.requests[0].prompt;

    // The class as the file has it, after the functions the file declares
    // before it, and the constructor nowhere a second time.
    assert!(
        prompt.contains(&format!(
            "\n\n{CLASS}```\n\nWrite these functions of src/matchcore.rs, converted from `matchcore.ts`:\n"
        )),
        "{prompt}"
    );
    for once in [
        "export class EmptyQuery extends Error {",
        "constructor(query: string) {",
        "function matchAll(",
    ] {
        assert_eq!(prompt.matches(once).count(), 1, "{once}:\n{prompt}");
    }
    assert!(
        prompt.contains(
            "- `pub fn new(query: &str) -> Self` (method of `EmptyQuery`, TypeScript `constructor`). It is the TypeScript constructor and returns the new value.\n\nReply with"
        ),
        "{prompt}"
    );

    assert_one_request_was_enough(
        &run,
        "ts",
        &[
            "matchcore::fold",
            "matchcore::distance",
            "matchcore::similarity",
            "matchcore::rank",
            "matchcore::match_all",
            "matchcore::EmptyQuery::new",
        ],
        "faster",
    );
    let constructor = &run.report()["functions"][5];
    assert_eq!(constructor["kind"], "constructor", "{constructor}");
    assert_eq!(constructor["original"], "constructor", "{constructor}");
    assert_eq!(constructor["signature_by"], "rules", "{constructor}");
    let compared = run.json("rustport-partial-report.json");
    assert_eq!(compared["passed"], 14);
    assert_eq!(compared["unchecked_functions"], serde_json::json!([]));
    let core = run.file("core/src/matchcore.rs");
    assert!(
        core.contains("message: \"the query is empty\".to_string(),") && !core.contains("todo!()"),
        "{core}"
    );
}

/// A TypeScript selection over two files: `matchAll`, `rank` and the
/// `text` of `minihttp.ts` (the three `suggest` put first for namematch
/// when this was written; the test names them and asks `suggest`
/// nothing). `text` returns an object with a field named by a Rust
/// keyword (`type`), and its module has an error class whose constructor
/// the skeleton keeps though `text` does not use it. Each module gets a
/// request of its own: the second shows that class whole and, of its
/// file, nothing else but `text`. Both answers are accepted and the
/// recording of the two replays.
#[test]
fn a_typescript_selection_over_two_files_is_accepted_and_replays() {
    let _serial = serial();
    const TWO_FILES: &str = "matchcore.ts:matchAll,matchcore.ts:rank,minihttp.ts:text";
    // What the second request shows of `minihttp.ts` and asks for.
    const MINIHTTP: &str = "\
TypeScript `minihttp.ts`, only the declarations to convert:

```ts
export class HttpError extends Error {
  readonly status: number;

  constructor(status: number, message: string) {
    super(message);
    this.name = \"HttpError\";
    this.status = status;
  }
}

export function text(status: number, body: string): Response {
  return { status, type: \"text/plain\", body };
}
```

Write these functions of src/minihttp.rs, converted from `minihttp.ts`:
- `pub fn new(status: f64, message: &str) -> Self` (method of `HttpError`, TypeScript `constructor`). It is the TypeScript constructor and returns the new value.
- `pub fn text(status: f64, body: &str) -> Response` (free function, TypeScript `text`).

Reply with";
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("namematch");
    copy_sample("samples/ts/namematch", &project);
    let recording = dir.path().join("recording");
    let run = fill_of(
        TWO_FILES,
        &project,
        &dir.path().join("out"),
        vec![
            Ok(block(&namematch_answer())),
            Ok(block(&answer("namematch/minihttp.rs"))),
        ],
        DEFAULT_LIMITS,
        Some(&recording),
    );
    assert!(run.accepted(), "{}", run.report());
    assert_eq!(run.purposes(), ["fill", "fill"]);
    assert_eq!(run.requests.len(), 2);
    assert_no_local_text(&run.requests, &[dir.path()]);

    // One module a request: the first has nothing of `minihttp.ts`, the
    // second its error class whole and `text`, and neither the router of
    // that file nor a function of the other.
    let (first, second) = (&run.requests[0].prompt, &run.requests[1].prompt);
    assert!(
        first.contains("Write these functions of src/matchcore.rs, converted from `matchcore.ts`:"),
        "{first}"
    );
    for hidden in ["class HttpError", "export function text("] {
        assert!(!first.contains(hidden), "{hidden}:\n{first}");
    }
    assert!(second.contains(MINIHTTP), "{second}");
    for hidden in ["class Router", "function matchAll(", "function rank("] {
        assert!(!second.contains(hidden), "{hidden}:\n{second}");
    }

    let report = run.report();
    let ids: Vec<&str> = report["functions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["id"].as_str().unwrap())
        .collect();
    assert_eq!(
        ids,
        [
            "matchcore::fold",
            "matchcore::distance",
            "matchcore::similarity",
            "matchcore::rank",
            "matchcore::match_all",
            "minihttp::HttpError::new",
            "minihttp::text",
        ]
    );
    assert_eq!(report["llm"]["calls"], 2);
    let compared = run.json("rustport-partial-report.json");
    assert_eq!(compared["passed"], 14);
    assert_eq!(compared["unchecked_functions"], serde_json::json!([]));

    // The recording holds both answers and replays from itself.
    assert_eq!(answers_in(&recording).len(), 2);
    let work = dir.path().join("replayed");
    let again = replay_recorded("namematch", "samples/ts/namematch", &recording, &work);
    assert_eq!(again["llm"]["calls"], 2);
}

/// A recorded TypeScript sample `ages` under `dir`: `age` of `ages.ts`
/// reads two constants of `consts.ts`, a number and a table under another
/// name, and `holidayCount`, which no test here chooses, reads a third.
/// `consts.ts` holds no function.
fn ages_project(dir: &Path) -> PathBuf {
    let project = dir.join("ages");
    write(
        &project.join("sample.toml"),
        "name = \"ages\"\nlang = \"ts\"\ndescription = \"constants of another file\"\n\n[original]\nrun = [\"node\", \"--disable-warning=ExperimentalWarning\", \"{src}/main.ts\"]\n\n[rust]\nbin = \"ages\"\n",
    );
    write(&project.join("cases/basic/case.toml"), "args = [\"400\"]\n");
    write(
        &project.join("src/package.json"),
        "{\"type\": \"module\"}\n",
    );
    write(
        &project.join("src/consts.ts"),
        "export const daysInYear = 365.2425;\nexport const monthDays = [31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];\nexport const holidays = [1, 15, 100];\n",
    );
    write(
        &project.join("src/ages.ts"),
        "import { daysInYear, holidays, monthDays as md } from \"./consts.ts\";\n\nexport function age(days: number, months: number): number {\n  let rest = days;\n  for (let i = 0; i < months; i++) rest -= md[i];\n  return rest / daysInYear;\n}\n\nexport function holidayCount(): number {\n  return holidays.length;\n}\n",
    );
    write(
        &project.join("src/main.ts"),
        "import { age, holidayCount } from \"./ages.ts\";\n\nprocess.stdout.write(`${age(Number(process.argv[2]), 2)} ${holidayCount()}\\n`);\n",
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

/// Review of PR #180: a TypeScript function that reads a constant of
/// another file (`import { daysInYear } from "./consts.ts"`) was asked for
/// with the value nowhere in the request. `consts.ts` holds no function of
/// the core, so it was cut with its import, as a Python core was before
/// PR #179. The file now stays for its constants: the number is in the
/// core's outline, the table is shown and asked for before the function
/// that reads it, under the name the import gives it there, and a
/// constant of that file that nothing of the core reads is not asked for.
/// The skeleton of such a core builds with its bind crate.
#[test]
fn a_typescript_constant_of_another_file_is_shown_and_asked_for_before_its_reader() {
    let _serial = serial();
    let dir = tempfile::tempdir().unwrap();
    let project = ages_project(dir.path());
    // A script without an answer: the run stops at its first request.
    let run = fill_of(
        "ages.ts:age",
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
        // The number, which the rules write, and the import of its reader.
        "pub const DAYS_IN_YEAR: f64 = 365.2425;",
        "use crate::consts::{DAYS_IN_YEAR, month_days as md};",
        // The table, which the model writes: its file is asked first.
        "Write these functions of src/consts.rs, converted from `consts.ts`:",
        "export const monthDays = [31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];",
        "TypeScript `monthDays`",
        "Not part of this conversion, because no function of the core reads them: `consts::holidays` (TypeScript `holidays`). Do not write them and do not use them.\n\n",
    ] {
        assert!(prompt.contains(shown), "{shown}:\n{prompt}");
    }
    for hidden in [
        "export const holidays",
        "function holidayCount",
        "function age(",
    ] {
        assert!(!prompt.contains(hidden), "{hidden}:\n{prompt}");
    }
    let report = run.report();
    assert_eq!(report["not_asked"], serde_json::json!(["consts::holidays"]));
    assert_eq!(
        report["missing"],
        serde_json::json!(["consts::month_days", "ages::age"])
    );

    // The skeleton of that core passes `cargo check` with the bind crate.
    let out = rustport()
        .arg("convert")
        .arg(&project)
        .args(["--partial", "ages.ts:age", "--skeleton-only"])
        .arg("--target-dir")
        .arg(target())
        .arg("--out")
        .arg(dir.path().join("skeleton"))
        .output()
        .unwrap();
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}{}",
        stdout_text(&out),
        stderr_text(&out)
    );
}

/// The runtime's outline in a TypeScript fill lists the functions of
/// `node:path` by what the whole program uses, as a full conversion's does
/// (issue #266), and none that a core may not name (issue #353).
///
/// `consts.ts` sets a constant with `join` of `node:path` and `isDataFile`
/// compares a name with it, so the constant is a value of the core that
/// the model writes, with `js::path_join`. A request shows the
/// declarations to write, not the file around them: the import that says
/// where `join` is from stands in no request, and the outline lists
/// `js::path_join` all the same.
///
/// `main.ts`, which no request shows, names `process.cwd()` and
/// `os.homedir()` (the sources are read as text, so a comment is enough).
/// A whole conversion lists `js::cwd` and `js::homedir` for that, and a
/// partial request did too, under a system prompt that forbids both: the
/// check refuses an answer that follows such an outline. They are not
/// listed now, nor are `js::path_resolve` and `js::path_relative`, which
/// read the current folder, nor what prints, reads or ends for a whole
/// program.
#[test]
fn a_typescript_fill_lists_the_node_functions_a_core_can_call() {
    const COMMENT: &str = "// Run in the folder of the data: process.cwd(), or os.homedir().\n";
    let _serial = serial();
    let dir = tempfile::tempdir().unwrap();
    let project = ages_project(dir.path());
    let src = project.join("src");
    let consts = fs::read_to_string(src.join("consts.ts")).unwrap();
    write(
        &src.join("consts.ts"),
        &format!(
            "import {{ join }} from \"node:path\";\n\n{consts}export const dataFile = join(\"data\", \"names.txt\");\n"
        ),
    );
    let ages = with(
        &fs::read_to_string(src.join("ages.ts")).unwrap(),
        "import { daysInYear, ",
        "import { dataFile, daysInYear, ",
    );
    write(
        &src.join("ages.ts"),
        &format!(
            "{ages}\nexport function isDataFile(name: string): boolean {{\n  return name === dataFile;\n}}\n"
        ),
    );
    let main = fs::read_to_string(src.join("main.ts")).unwrap();
    write(&src.join("main.ts"), &format!("{main}{COMMENT}"));
    // A script without an answer: the run stops at its first request.
    let run = fill_of(
        "ages.ts:isDataFile",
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
        // The constant, which the model writes: its file is asked first.
        "Write these functions of src/consts.rs, converted from `consts.ts`:",
        "export const dataFile = join(\"data\", \"names.txt\");",
        "TypeScript `dataFile`",
        // What it is written with.
        "pub fn path_join(",
        "pub fn path_basename(",
        "pub struct PathParts",
    ] {
        assert!(prompt.contains(shown), "{shown}:\n{prompt}");
    }
    for hidden in [
        // The import of `consts.ts` and `main.ts` itself.
        "from \"node:path\"",
        "the folder of the data",
        // What the system prompt forbids a core.
        "pub fn cwd(",
        "pub fn homedir(",
        "pub fn path_resolve(",
        "pub fn path_relative(",
        "pub fn console_log(",
        "pub fn read_file_utf8(",
        "pub fn argv(",
        "pub fn exit(",
        "pub fn exists(",
        "pub fn rt_",
    ] {
        assert!(!prompt.contains(hidden), "{hidden}:\n{prompt}");
    }
    // The system prompt of the same request forbids each of those names.
    let system = &run.requests[0].system;
    for name in [
        "`cwd`",
        "`homedir`",
        "`path_resolve`",
        "`path_relative`",
        "`console_log`",
        "`read_file_utf8`",
        "`argv`",
        "`exit`",
        "`exists`",
        "`rt_`",
    ] {
        assert!(system.contains(name), "{name}:\n{system}");
    }
    assert!(!system.contains("`path_join`"), "{system}");
}

/// A TypeScript difference: a `distance` that is wrong compiles, the
/// comparison finds the calls that differ, and the next request shows
/// them with what the original returned and what the core returned. The
/// corrected function is accepted.
#[test]
fn a_typescript_difference_goes_back_with_what_the_core_returned() {
    let _serial = serial();
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("namematch");
    copy_sample("samples/ts/namematch", &project);
    let answer = namematch_answer();
    // Counts a substitution as two.
    let wrong = with(
        &answer,
        "let cost = if ca == cb { 0 } else { 1 };",
        "let cost = if ca == cb { 0 } else { 2 };",
    );
    let run = fill_of(
        TS_SELECTION,
        &project,
        &dir.path().join("out"),
        vec![
            Ok(block(&wrong)),
            Ok(block(&function_of(&answer, "distance"))),
        ],
        DEFAULT_LIMITS,
        None,
    );
    assert!(run.accepted(), "{}", run.report());
    assert_eq!(run.purposes(), ["fill", "feedback"]);
    assert_eq!(run.requests.len(), 2);
    assert_no_local_text(&run.requests, &[dir.path()]);
    let feedback = &run.requests[1].prompt;
    for shown in [
        "// file: src/matchcore.rs",
        "let cost = if ca == cb { 0 } else { 2 };",
        "of 14 give what the original gives.",
        "- `matchcore.ts:distance`: calls ",
        "calls whose result differs from the original's:",
        "\"expected\":",
        "\"got\":",
        "Find the functions that cause these differences",
    ] {
        assert!(feedback.contains(shown), "{shown}:\n{feedback}");
    }
    for time in MEASURED {
        assert!(!feedback.contains(time), "{time}:\n{feedback}");
    }
    let core = run.file("core/src/matchcore.rs");
    assert!(
        core.contains("let cost = if ca == cb { 0 } else { 1 };"),
        "{core}"
    );
    let report = run.report();
    assert_eq!(report["llm"]["calls"], 2);
    assert_eq!(report["accepted"], true);
}

/// What a TypeScript fill refuses before it writes anything: a project
/// without cases, and a recording made for something else.
#[test]
fn a_typescript_fill_is_refused_before_anything_is_written() {
    let _serial = serial();
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("namematch");
    copy_sample("samples/ts/namematch", &project);
    let out_dir = dir.path().join("out");
    let refused = |project: &Path, lang: &[&str], recording: &Path| -> String {
        let out = rustport()
            .arg("convert")
            .arg(project)
            .args(["--partial", TS_SELECTION, "--model", MODEL])
            .args(lang)
            .arg("--replay")
            .arg(recording)
            .arg("--out")
            .arg(&out_dir)
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(2), "{}", stderr_text(&out));
        assert!(!out_dir.exists(), "a refused fill wrote {out_dir:?}");
        stderr_text(&out)
    };

    // No cases: nothing could be accepted.
    let plain = dir.path().join("plain");
    copy_tree(&project.join("src"), &plain.join("src"));
    let empty = dir.path().join("empty-recording");
    fs::create_dir(&empty).unwrap();
    let text = refused(&plain, &["--lang", "ts"], &empty);
    assert!(
        text.contains("sample.toml이 없습니다") && text.contains("--skeleton-only"),
        "{text}"
    );

    // A recording of another language's fill.
    let other = dir.path().join("other-recording");
    write(
        &other.join("rustport-recording.json"),
        "{\"kind\": \"partial\", \"lang\": \"python\", \"selected\": [\"textcore.py:fingerprint\"]}\n",
    );
    let text = refused(&project, &[], &other);
    assert!(
        text.contains("다른 선택으로 만들었습니다")
            && text.contains("녹화: python textcore.py:fingerprint / 지금: ts matchcore.ts:"),
        "{text}"
    );
}

/// A C fill (blockpack): the request shows the bundle's functions, the
/// `#define`s their bodies name, the `c` runtime and what each pointer
/// of the boundary reaches (the output buffers as `MaybeUninit`); the
/// hand-written bodies are accepted, and the recording replays through
/// the command on a copy without the reference folder.
#[test]
fn a_c_fill_is_accepted_and_its_recording_replays() {
    let _serial = serial();
    const MARKER: &str = "RUSTPORT_REFERENCE_MARKER_9be256";
    let dir = tempfile::tempdir().unwrap();
    let marked = dir.path().join("marked");
    copy_sample("samples/c/blockpack", &marked);
    for file in [
        "reference-partial/core/src/pack.rs",
        "reference-partial/core/src/lib.rs",
        "reference-partial/rustport-partial.toml",
        "reference-rust/src/main.rs",
        "reference-rust/src/pack.rs",
    ] {
        write(&marked.join(file), &format!("// {MARKER}\n"));
    }
    let recording = dir.path().join("recording");
    let run = fill_of(
        C_SELECTION,
        &marked,
        &dir.path().join("out"),
        vec![Ok(block(&blockpack_answer()))],
        DEFAULT_LIMITS,
        Some(&recording),
    );
    assert!(run.accepted(), "{}", run.report());

    // One request: the seven functions of the one module.
    assert_eq!(run.requests.len(), 1);
    let request = &run.requests[0];
    assert_eq!(request.model, MODEL);
    assert!(
        request
            .system
            .starts_with("You translate C functions into Rust for a partial conversion."),
        "{}",
        request.system
    );
    assert_no_local_text(&run.requests, &[dir.path()]);
    for text in [&request.system, &request.prompt] {
        assert!(!text.contains(MARKER), "{text}");
    }
    for shown in [
        // The runtime a core may use, the original of the bundle's
        // functions and the `#define`s of their files.
        "The runtime module `crate::c` (src/c.rs), imported in every module as `c` (and its `Arg` as `Arg`):",
        "C `pack.c`, only the declarations to convert:",
        "size_t rle_encode(const unsigned char *src, size_t src_len, unsigned char *dst, size_t dst_size)",
        "uint32_t get_le32(const unsigned char *at, size_t at_size)",
        "The `#define`s of C `pack.c` and its own header:",
        "#define ADLER_MOD 65521u",
        "#define PACK_HEADER 12",
        "#define PACK_FAILED ((size_t)-1)",
        // What it is asked, and what each pointer of the boundary reaches.
        "Write these functions of src/pack.rs, converted from `pack.c`:",
        "- `pub fn rle_encode(mut src: &[u8], mut src_len: usize, mut dst: &mut [std::mem::MaybeUninit<u8>], mut dst_size: usize) -> usize` (free function, C `rle_encode`).",
        "- `fn put_le32(mut at: &mut [u8], mut at_size: usize, mut v: u32)` (free function, C `put_le32`).",
        // The two totals are `pack_account`'s, which stays in C. The
        // rules write the type and the first value of a C global, so
        // the outline has the thread-local of each and the function it
        // starts from.
        "    pub static G_TOTAL_RAW_STATE: std::cell::RefCell<usize> = std::cell::RefCell::new(G_TOTAL_RAW());",
        "pub fn G_TOTAL_RAW() -> usize { ... }",
        "pub fn G_TOTAL_PACKED() -> usize { ... }",
        "- C function `pack_block` of `pack.c` calls `partial_core::pack::pack_block`: `src` (`const unsigned char *`): the `src_len` items it points to, a slice of `u8` to read; `src_len` (`size_t`): `usize` by value; `dst` (`unsigned char *`): the program's buffer of `dst_size` items, `std::mem::MaybeUninit<u8>` each, to write and never read; `dst_size` (`size_t`): `usize` by value; the result is `usize` (C `size_t`).",
    ] {
        assert!(
            request.prompt.contains(shown),
            "{shown}:\n{}",
            request.prompt
        );
    }
    // No other function of the file, nothing of the header but its
    // `#define`s, and of a total neither the original nor a line that
    // asks for it or says it is left out: a request names a value as
    // "C `g_total_raw`" in each of those lines, and the totals are the
    // rules' alone.
    for hidden in [
        "count_fields",
        "pack_account",
        "packed_bound",
        "cached_checksum",
        "static size_t g_total_raw",
        "C `g_total_raw`",
        "C `g_total_packed`",
        "Not part of this conversion",
    ] {
        assert!(
            !request.prompt.contains(hidden),
            "{hidden}:\n{}",
            request.prompt
        );
    }

    assert_one_request_was_enough(
        &run,
        "c",
        &[
            "pack::adler32",
            "pack::rle_encode",
            "pack::rle_decode",
            "pack::put_le32",
            "pack::get_le32",
            "pack::pack_block",
            "pack::unpack_block",
        ],
        "within-10-percent",
    );
    let report = run.report();
    let by: Vec<&str> = report["functions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["signature_by"].as_str().unwrap())
        .collect();
    assert_eq!(by, ["rules"; 7]);
    // Nothing is left out: every body the rules left open is one of the
    // seven functions.
    assert_eq!(report["not_asked"], serde_json::json!([]));
    let compared = run.json("rustport-partial-report.json");
    assert_eq!(compared["passed"], 14);
    assert_eq!(compared["unchecked_functions"], serde_json::json!([]));
    let core = run.file("core/src/pack.rs");
    assert!(
        core.contains("fn run_end(") && !core.contains("todo!()"),
        "{core}"
    );
    // The totals are in the core as the rules wrote them, though the
    // answer holds neither: the thread-local of each and the function it
    // starts from.
    assert!(!blockpack_answer().contains("G_TOTAL"));
    for written in [
        "    pub static G_TOTAL_RAW_STATE: std::cell::RefCell<usize> = std::cell::RefCell::new(G_TOTAL_RAW());",
        "    pub static G_TOTAL_PACKED_STATE: std::cell::RefCell<usize> = std::cell::RefCell::new(G_TOTAL_PACKED());",
        "pub fn G_TOTAL_RAW() -> usize {\n",
        "pub fn G_TOTAL_PACKED() -> usize {\n",
    ] {
        assert!(core.contains(written), "{written}:\n{core}");
    }

    // The recording: its info and the one answer.
    let info = read_json(&recording.join("rustport-recording.json"));
    assert_eq!(info["kind"], "partial");
    assert_eq!(info["lang"], "c");
    assert_eq!(info["selected"].as_array().unwrap().len(), 3);
    let answers = answers_in(&recording);
    assert_eq!(answers.len(), 1, "{answers:?}");
    assert_recording_is_clean(&recording, MARKER, &[dir.path()]);

    // The command replays it the way a committed recording is replayed.
    let work = dir.path().join("replayed");
    let again = replay_recorded("blockpack", "samples/c/blockpack", &recording, &work);
    assert_eq!(again["llm"]["calls"], 1);
    assert_eq!(
        fs::read_to_string(work.join("out/core/src/pack.rs")).unwrap(),
        core
    );
}

/// The line of a function's counts in a feedback request.
fn counts_line<'a>(feedback: &'a str, id: &str) -> &'a str {
    let start = feedback
        .find(&format!("- `{id}`: calls "))
        .unwrap_or_else(|| panic!("no counts of {id}:\n{feedback}"));
    feedback[start..].lines().next().unwrap()
}

/// A C difference: an `rle_encode` that is wrong is reached only by the
/// comparison build (the program calls `pack_block`, whose core does its
/// own encoding), so every case gives what the original gives and the
/// fill is still not accepted. The next request has the counts by
/// function and no call: a C comparison keeps no arguments. The
/// corrected function is accepted.
#[test]
fn a_c_difference_goes_back_as_counts_by_function() {
    let _serial = serial();
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("blockpack");
    copy_sample("samples/c/blockpack", &project);
    let answer = blockpack_answer();
    // Writes every run one longer than it is.
    let wrong = with(
        &answer,
        "dst[o].write((q - p) as u8);",
        "dst[o].write((q - p + 1) as u8);",
    );
    let run = fill_of(
        C_SELECTION,
        &project,
        &dir.path().join("out"),
        vec![
            Ok(block(&wrong)),
            Ok(block(&function_of(&answer, "rle_encode"))),
        ],
        DEFAULT_LIMITS,
        None,
    );
    assert!(run.accepted(), "{}", run.report());
    assert_eq!(run.purposes(), ["fill", "feedback"]);
    assert_eq!(run.requests.len(), 2);
    assert_no_local_text(&run.requests, &[dir.path()]);
    let feedback = &run.requests[1].prompt;
    for shown in [
        "// file: src/pack.rs",
        "dst[o].write((q - p + 1) as u8);",
        "Cases: 14 of 14 give what the original gives.",
        "Find the functions that cause these differences",
    ] {
        assert!(feedback.contains(shown), "{shown}:\n{feedback}");
    }
    let encode = counts_line(feedback, "pack.c:rle_encode");
    assert!(
        encode.contains(", different ") && !encode.contains(", different 0,"),
        "{encode}"
    );
    assert!(
        counts_line(feedback, "pack.c:pack_block").contains(", different 0,"),
        "{feedback}"
    );
    // Counts only: no call of a C comparison is shown.
    for absent in [
        "calls whose result differs from the original's:",
        "\"expected\":",
        "\"args\":",
    ] {
        assert!(!feedback.contains(absent), "{absent}:\n{feedback}");
    }
    for time in MEASURED {
        assert!(!feedback.contains(time), "{time}:\n{feedback}");
    }
    let core = run.file("core/src/pack.rs");
    assert!(core.contains("dst[o].write((q - p) as u8);"), "{core}");
    let report = run.report();
    assert_eq!(report["llm"]["calls"], 2);
    assert_eq!(report["accepted"], true);
}

/// Issue #246: a table another `.c` defines, which a header only declares,
/// and a `#define` past the part of the headers a request shows, are in the
/// request, and the rest of that file is not. Before the fix the request had
/// neither value, and a model could not write the function.
#[test]
fn a_c_fill_shows_the_values_the_functions_read_elsewhere() {
    let _serial = serial();
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("weights");
    write(
        &project.join("sample.toml"),
        "name = \"weights\"\nlang = \"c\"\ndescription = \"다른 파일의 표\"\n\n[original]\nbuild = [\"cc\", \"-std=c11\", \"-O2\", \"-o\", \"{bin}\", \"{src}/main.c\", \"{src}/weights.c\", \"{src}/tables.c\"]\nrun = [\"{bin}\"]\n\n[rust]\nbin = \"weights\"\n",
    );
    write(&project.join("cases/plain/case.toml"), "args = []\n");
    let long = "/* what the numbers mean, line by line, for whoever reads it */\n".repeat(600);
    for (file, text) in [
        ("notes.h", format!("#ifndef NOTES_H\n#define NOTES_H\n{long}#define UNNAMED 11\n#define STEP 3\n#define SCALED(x) \\\n    ((x) * STEP)\n#endif\n")),
        ("tables.h", "extern const int WEIGHTS[4];\nextern const int OTHERS[2];\n".into()),
        (
            "tables.c",
            "#include \"tables.h\"\n#define LAST (40 + 1)\nstatic int hidden(void)\n{\n    return 5;\n}\nconst int WEIGHTS[4] = {7, 1, 9, LAST};\nconst int OTHERS[2] = {77, 78};\nint other(void)\n{\n    return hidden();\n}\n".into(),
        ),
        ("weights.h", "int weigh(int n);\n".into()),
        (
            "weights.c",
            "#include \"notes.h\"\n#include \"tables.h\"\n#include \"weights.h\"\n\nint weigh(int n)\n{\n    return SCALED(WEIGHTS[n & 3]);\n}\n".into(),
        ),
        (
            "main.c",
            "#include <stdio.h>\n#include \"weights.h\"\nint other(void);\n\nint main(void)\n{\n    for (int i = 0; i < 5; i++)\n        printf(\"%d\\n\", weigh(i));\n    printf(\"%d\\n\", other());\n    return 0;\n}\n".into(),
        ),
    ] {
        write(&project.join("src").join(file), &text);
    }
    let recorded = rustport().arg("record").arg(&project).output().unwrap();
    assert!(recorded.status.success(), "{}", stderr_text(&recorded));
    let run = fill_of(
        "weights.c:weigh",
        &project,
        &dir.path().join("out"),
        vec![Ok(block(
            "pub fn weigh(mut n: i32) -> i32 {\n    [7, 1, 9, 41][(n & 3) as usize] * 3\n}\n",
        ))],
        DEFAULT_LIMITS,
        None,
    );
    let prompt = &run.requests[0].prompt;
    for shown in [
        "Constants of C `tables.c`, which is not in the core, that the functions read (write the ones you need as consts of your own):\n\n```c\n#define LAST (40 + 1)\nconst int WEIGHTS[4] = {7, 1, 9, LAST}\n```\n",
        "The `#define`s the functions name in the headers' parts that are not shown:\n\n```c\n#define STEP 3\n#define SCALED(x) \\\n    ((x) * STEP)\n```\n",
    ] {
        assert!(prompt.contains(shown), "{shown}:\n{prompt}");
    }
    for hidden in ["77, 78", "hidden", "UNNAMED"] {
        assert!(!prompt.contains(hidden), "{hidden}:\n{prompt}");
    }
    assert!(run.accepted(), "{}", run.report());
    assert_eq!(run.requests.len(), 1);

    // The screen says that a header is cut, before anything is asked (the
    // folder has no answer).
    let empty = dir.path().join("no-answers");
    fs::create_dir(&empty).unwrap();
    let out = rustport()
        .arg("convert")
        .arg(&project)
        .args(["--partial", "weights.c:weigh", "--model", MODEL, "--replay"])
        .arg(&empty)
        .arg("--out")
        .arg(dir.path().join("again"))
        .arg("--target-dir")
        .arg(target())
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(
        stdout_text(&out).contains("헤더가 커서 요청마다 앞부분만 넣습니다"),
        "{}",
        stdout_text(&out)
    );
}

/// What a C fill refuses before it writes anything: a project without
/// cases, and a recording made for something else.
#[test]
fn a_c_fill_is_refused_before_anything_is_written() {
    let _serial = serial();
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("blockpack");
    copy_sample("samples/c/blockpack", &project);
    let out_dir = dir.path().join("out");
    let refused = |project: &Path, lang: &[&str], recording: &Path| -> String {
        let out = rustport()
            .arg("convert")
            .arg(project)
            .args(["--partial", C_SELECTION, "--model", MODEL])
            .args(lang)
            .arg("--replay")
            .arg(recording)
            .arg("--out")
            .arg(&out_dir)
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(2), "{}", stderr_text(&out));
        assert!(!out_dir.exists(), "a refused fill wrote {out_dir:?}");
        stderr_text(&out)
    };

    // No cases: nothing could be accepted.
    let plain = dir.path().join("plain");
    copy_tree(&project.join("src"), &plain.join("src"));
    let empty = dir.path().join("empty-recording");
    fs::create_dir(&empty).unwrap();
    let text = refused(&plain, &["--lang", "c"], &empty);
    assert!(
        text.contains("sample.toml이 없습니다") && text.contains("--skeleton-only"),
        "{text}"
    );

    // A recording of another language's fill.
    let other = dir.path().join("other-recording");
    write(
        &other.join("rustport-recording.json"),
        "{\"kind\": \"partial\", \"lang\": \"python\", \"selected\": [\"textcore.py:fingerprint\"]}\n",
    );
    let text = refused(&project, &[], &other);
    assert!(
        text.contains("다른 선택으로 만들었습니다")
            && text.contains("녹화: python textcore.py:fingerprint / 지금: c pack.c:"),
        "{text}"
    );
}
