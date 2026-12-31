//! Filling the bodies of a Java program (issue #344) to the end, without
//! calling a model: a crate whose bodies are written goes through the
//! confined build and every case.
//!
//! The answers are written by hand (`tests/fixtures/java-bodies/`). They
//! are no recording of a real model, and say nothing of how well one does.
//!
//! Needs a JDK, as `tests/frontend_java.rs` does, and Landlock, as every
//! converted crate does.

mod common;

use std::cell::RefCell;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

use common::{repo, rustport, shared_target, stderr_text, stdout_text};
use rustport::convert::{self, ConvertOptions};
use rustport::fill::DEFAULT_LIMITS;
use rustport::llm::{LlmBackend, LlmError, LlmRequest, LlmResponse, ReplayBackend};

/// In place of a model. A request takes the first of the answers left whose
/// words it has.
struct ByHand {
    answers: RefCell<Vec<(String, String)>>,
    prompts: RefCell<Vec<String>>,
}

impl ByHand {
    fn new(answers: Vec<(String, String)>) -> ByHand {
        ByHand {
            answers: RefCell::new(answers),
            prompts: RefCell::new(Vec::new()),
        }
    }
}

impl LlmBackend for ByHand {
    fn complete(&self, request: &LlmRequest) -> Result<LlmResponse, LlmError> {
        self.prompts.borrow_mut().push(request.prompt.clone());
        let mut answers = self.answers.borrow_mut();
        match answers
            .iter()
            .position(|(words, _)| request.prompt.contains(words))
        {
            Some(at) => Ok(LlmResponse {
                text: answers.remove(at).1,
                usage: None,
            }),
            None => Err(LlmError::BadOutput("no answer is written for this".into())),
        }
    }
}

/// The code written by hand for a module of `program`.
fn code(program: &str, module: &str) -> String {
    let path = format!("tests/fixtures/java-bodies/{program}/{module}.rs");
    fs::read_to_string(repo().join(path)).unwrap()
}

/// `code` as an answer to the first request for `module`.
fn written(module: &str, code: &str) -> (String, String) {
    (
        format!("Write these functions of src/{module}.rs, "),
        format!("```rust\n{code}```\n"),
    )
}

struct Run {
    complete: bool,
    report: serde_json::Value,
    prompts: Vec<String>,
}

impl Run {
    /// What each request was for.
    fn requests(&self) -> Vec<&str> {
        let requests = self.report["llm"]["requests"].as_array().unwrap();
        let purposes = requests.iter().map(|r| r["purpose"].as_str().unwrap());
        purposes.collect()
    }
}

/// One test at a time, for the reason `tests/convert.rs` gives at its own.
static SERIAL: Mutex<()> = Mutex::new(());

fn serial() -> MutexGuard<'static, ()> {
    SERIAL.lock().unwrap_or_else(|e| e.into_inner())
}

/// `project` converted with `answers` in place of a model. `recordings`:
/// where the answers are kept for `--replay`.
fn convert(project: &Path, answers: Vec<(String, String)>, recordings: Option<PathBuf>) -> Run {
    let dir = tempfile::tempdir().unwrap();
    let options = ConvertOptions {
        project: project.to_path_buf(),
        out: dir.path().join("out"),
        lang: None,
        model: "by-hand".into(),
        record_llm: None,
        replay: None,
        target_dir: Some(shared_target("convert-java")),
        skeleton_only: false,
    };
    let isolation = convert::isolation().unwrap();
    let input = convert::read_input(&options.project, None).unwrap();
    convert::prepare_out(&options.out).unwrap();
    let skeleton = rustport::skeleton::generate(&input.program, &input.package);
    assert!(skeleton.is_java());
    let model = ByHand::new(answers);
    let complete = rustport::verify::run_with(
        &input,
        &skeleton,
        &options,
        isolation,
        &model,
        recordings.map(|dir| ReplayBackend::new(&dir)),
        DEFAULT_LIMITS,
    )
    .unwrap();
    let report = fs::read_to_string(options.out.join("rustport-report.json")).unwrap();
    Run {
        complete,
        report: serde_json::from_str(&report).unwrap(),
        prompts: model.prompts.into_inner(),
    }
}

fn tally() -> PathBuf {
    repo().join("tests/fixtures/convert/tally")
}

/// The sample: records, an interface, objects two maps share, a `HashMap`'s
/// order, `String.format`, exceptions and a file, each case as Java 25
/// recorded it.
///
/// This goes in below `rustport convert`, which stops at the sample: the
/// runtime has no `split("\\s+")` (`BookReader.java:52`), which the answer
/// writes out.
#[test]
fn the_java_sample_with_bodies_written_by_hand_passes_every_case() {
    let _serial = serial();
    let modules = [
        "book_reader",
        "csv_report",
        "line",
        "main_java",
        "options",
        "sort_key",
        "tab",
        "tab_book",
        "text_report",
    ];
    let answers = modules.map(|m| written(m, &code("tabbook", m)));
    let sample = repo().join("samples/java/tabbook");
    let run = convert(&sample, answers.into(), None);
    assert!(run.complete, "{:#}", run.report);
    assert_eq!(run.report["build_ok"], true);
    let cases = fs::read_dir(sample.join("cases")).unwrap().count();
    assert!(cases >= 27, "{cases}");
    assert_eq!(run.report["compare"]["passed"], cases, "{:#}", run.report);
    assert_eq!(run.report["counts"]["failed"], 0);
    // Each module once, and nothing to mend.
    assert_eq!(run.requests(), ["fill"; 9]);
}

/// The whole command on a small program within the range: a static field, a
/// `finally`, two exceptions in one `catch`, `System.exit`, sums that wrap
/// and the order of a `HashMap`.
#[test]
fn the_command_converts_a_java_program_from_recorded_answers() {
    let _serial = serial();
    let dir = tempfile::tempdir().unwrap();
    let recordings = dir.path().join("rec");
    let answers = ["bad_line", "main_java", "tally"].map(|m| written(m, &code("tally", m)));
    let run = convert(&tally(), answers.into(), Some(recordings.clone()));
    assert!(run.complete, "{:#}", run.report);

    let out = dir.path().join("tally-rs");
    let run = rustport()
        .arg("convert")
        .arg(tally())
        .args(["--model", "by-hand", "--replay"])
        .arg(&recordings)
        .arg("--out")
        .arg(&out)
        .arg("--target-dir")
        .arg(shared_target("convert-java"))
        .output()
        .unwrap();
    let stdout = stdout_text(&run);
    assert_eq!(run.status.code(), Some(0), "{stdout}{}", stderr_text(&run));
    assert!(stdout.contains("케이스: 4/4 통과\n"), "{stdout}");
    let main = fs::read_to_string(out.join("src/main_java.rs")).unwrap();
    assert!(
        main.contains("Main::set_lines(Main::lines().wrapping_add(1));"),
        "{main}"
    );
    assert!(!main.contains("todo!()"), "{main}");
}

/// A function that does not compile goes back with what rustc says of it,
/// and one that behaves otherwise with the difference.
#[test]
fn what_does_not_compile_or_differs_goes_back_to_the_model() {
    let _serial = serial();
    let good = code("tally", "tally");
    // `int` for `String`, and a sum that Java does not write.
    let broken = good.replace("line.substring(0, at)?", "at");
    assert_ne!(broken, good);
    let main = code("tally", "main_java");
    let other = main.replace("tally.counts(), \" \", tally.total()", "tally.total()");
    assert_ne!(other, main);
    let answers = vec![
        written("bad_line", &code("tally", "bad_line")),
        written("main_java", &other),
        written("tally", &broken),
        (
            "The current src/tally.rs, with line numbers:".into(),
            format!("```rust\n{good}```\n"),
        ),
        (
            "but these cases behave differently from the Java program compiled with javac and run with java:".into(),
            format!("```rust\n// file: src/main_java.rs\n{main}```\n"),
        ),
    ];
    let run = convert(&tally(), answers, None);
    assert!(run.complete, "{:#}", run.report);
    assert_eq!(
        run.requests(),
        ["fill", "fill", "fill", "compile_fix", "case_fix"]
    );
    let fix = &run.prompts[3];
    assert!(fix.contains("In `tally::Tally::add`:"), "{fix}");
    assert!(fix.contains("--> src/tally.rs:"), "{fix}");
    assert!(
        fix.contains("Java `tally/Tally.java`:\n\n```java\npackage tally;"),
        "{fix}"
    );
    // The rest of what Java printed is there to compare.
    let differs = &run.prompts[4];
    assert!(differs.contains("Case `hash-order`\n"), "{differs}");
    assert!(
        differs.contains("{banana=4, apple=1, pear=2, fig=2} 9"),
        "{differs}"
    );
    assert_eq!(run.report["compare"]["passed"], 4);
}

/// An answer that the check refuses is asked for again, with the reason.
#[test]
fn a_refused_answer_is_asked_for_again_with_the_reason() {
    let _serial = serial();
    let good = code("tally", "tally");
    let left = good.replace("self.total.get()\n", "todo!()\n");
    assert_ne!(left, good);
    let answers = vec![
        written("bad_line", &code("tally", "bad_line")),
        written("main_java", &code("tally", "main_java")),
        written("tally", &left),
        written("tally", &good),
    ];
    let run = convert(&tally(), answers, None);
    assert!(run.complete, "{:#}", run.report);
    assert_eq!(run.requests(), ["fill", "fill", "fill", "retry"]);
    let refused = "Your previous answer was not accepted for these reasons:\n- tally::Tally::total: todo!로 남긴 본문은 받지 않습니다";
    assert!(
        !run.prompts[2].contains("was not accepted"),
        "{}",
        run.prompts[2]
    );
    assert!(run.prompts[3].contains(refused), "{}", run.prompts[3]);
    // Only what was refused is asked for.
    let asked = |prompt: &str| prompt.matches("\n- `pub fn ").count();
    assert_eq!((asked(&run.prompts[2]), asked(&run.prompts[3])), (4, 1));
    assert_eq!(run.report["compare"]["passed"], 4);
}
