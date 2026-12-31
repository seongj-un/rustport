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
use rustport::fill::{DEFAULT_LIMITS, Limits};
use rustport::llm::{LlmBackend, LlmError, LlmRequest, LlmResponse};
use rustport::skeleton::{Skeleton, Slot};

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

/// One test at a time in this file. The scripted tests run the verify loop
/// in this test process, and `exec::run` ends every child of the process
/// it is not waiting for (docs/sandbox.md). Every child now starts through
/// `exec::run` (`clippy.toml`, `common::Run`), so none is such an orphan;
/// the lock stays so the tests' cargo builds do not run at the same time.
static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn serial() -> std::sync::MutexGuard<'static, ()> {
    SERIAL.lock().unwrap_or_else(|e| e.into_inner())
}

/// How a scripted conversion of the `shout` fixture is set up.
#[derive(Default)]
struct Setup {
    /// Another project of `tests/fixtures/convert` in place of `shout`.
    fixture: Option<&'static str>,
    /// Without sample.toml and cases: a plain project, nothing to run.
    plain: bool,
    /// A change to the skeleton before the loop (a body the rules wrote).
    edit: Option<fn(&mut rustport::skeleton::Skeleton)>,
}

struct Run {
    complete: bool,
    report: serde_json::Value,
    prompts: Vec<String>,
    /// The crate convert wrote.
    out: std::path::PathBuf,
    _dir: tempfile::TempDir,
}

/// Runs the verify loop with scripted answers on a copy of
/// `tests/fixtures/convert/shout` whose `reference-rust/` holds the marker,
/// and checks that no prompt (fill, compile fix or case fix) carries it.
fn convert_shout_with(answers: &[&str], limits: Limits, setup: Setup) -> Run {
    let _serial = serial();
    let dir = tempfile::tempdir().unwrap();
    let name = setup.fixture.unwrap_or("shout");
    let project = dir.path().join(name);
    copy_dir(&repo().join("tests/fixtures/convert").join(name), &project);
    fs::create_dir_all(project.join("reference-rust/src")).unwrap();
    fs::write(
        project.join("reference-rust/src/main.rs"),
        format!("// {MARKER}\nfn main() {{}}\n"),
    )
    .unwrap();
    if setup.plain {
        fs::remove_file(project.join("sample.toml")).unwrap();
        fs::remove_dir_all(project.join("cases")).unwrap();
    }
    let options = ConvertOptions {
        project,
        out: dir.path().join(format!("{name}-rs")),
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
    let mut skeleton = rustport::skeleton::generate(&input.program, &input.package);
    if let Some(edit) = setup.edit {
        edit(&mut skeleton);
    }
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
    for prompt in &prompts {
        assert!(!prompt.contains(MARKER), "{prompt}");
        assert!(!prompt.contains("reference-rust"), "{prompt}");
    }
    Run {
        complete,
        report,
        prompts,
        out: options.out,
        _dir: dir,
    }
}

fn convert_shout(answers: &[&str], limits: Limits) -> (bool, serde_json::Value, Vec<String>) {
    let run = convert_shout_with(answers, limits, Setup::default());
    (run.complete, run.report, run.prompts)
}

const SHOUT_OK: &str =
    "pub fn shout(word: &str) -> String {\n    format!(\"{}!\", word.to_uppercase())\n}";
/// `shout` without the "!": the "two" case fails, "none" passes.
const SHOUT_NO_BANG: &str = "pub fn shout(word: &str) -> String {\n    word.to_uppercase()\n}";
const SHOUT_BROKEN: &str = "pub fn shout(word: &str) -> String {\n    word.len()\n}";
const MAIN_OK: &str = "pub fn main(args: &[String]) -> f64 {\n    for arg in args {\n        js::stdout_write(&format!(\"{}\\n\", shout(arg)));\n    }\n    js::stderr_write(&format!(\"{} words\\n\", js::number_to_string(args.len() as f64)));\n    if args.is_empty() { 1.0 } else { 0.0 }\n}";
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

/// Converts `project` in this process, at most `max_calls` requests, with
/// an answer for every module of its skeleton (`body` writes each function
/// asked for). The skeleton, the report, and how often the model was asked.
fn convert_answering(
    project: &Path,
    out: &Path,
    max_calls: usize,
    body: impl Fn(&Slot) -> String,
) -> (Skeleton, serde_json::Value, usize) {
    let options = ConvertOptions {
        project: project.to_path_buf(),
        out: out.to_path_buf(),
        lang: None,
        model: "scripted".into(),
        record_llm: None,
        replay: None,
        target_dir: Some(shared_target("convert-shout")),
        skeleton_only: false,
    };
    let isolation = convert::isolation().unwrap();
    let input = convert::read_input(project, None).unwrap();
    convert::prepare_out(out).unwrap();
    let skeleton = rustport::skeleton::generate(&input.program, &input.package);
    let answers: Vec<String> = skeleton
        .modules
        .iter()
        .map(|m| skeleton.module_slots(&m.name))
        .map(|slots| slots.into_iter().filter(|s| s.rule_body.is_none()))
        .map(|slots| slots.map(&body).collect::<Vec<_>>().join("\n"))
        .filter(|code| !code.is_empty())
        .map(|code| format!("```rust\n{code}\n```"))
        .collect();
    let answers: Vec<&str> = answers.iter().map(String::as_str).collect();
    let backend = Scripted::new(&answers);
    let limits = Limits {
        max_calls,
        ..DEFAULT_LIMITS
    };
    let complete = rustport::verify::run_with(
        &input, &skeleton, &options, isolation, &backend, None, limits,
    )
    .unwrap();
    let report = fs::read_to_string(out.join("rustport-report.json")).unwrap();
    let report: serde_json::Value = serde_json::from_str(&report).unwrap();
    assert_eq!(report["complete"], complete);
    let asked = backend.prompts.borrow().len();
    (skeleton, report, asked)
}

/// Issue #416: each module with something to fill takes a request, so a
/// program with more of them than the call limit stops before the first
/// one. As many as the limit go on. A module the rules write whole is not
/// asked about and not counted.
#[test]
fn more_modules_to_fill_than_calls_stop_before_the_first_call() {
    let _serial = serial();
    for (to_fill, calls) in [(40, 40), (41, 0)] {
        let dir = tempfile::tempdir().unwrap();
        let mut files = vec![("limits.py".to_string(), "LIMIT = 3\n".to_string())];
        let mut main = "from limits import LIMIT\n".to_string();
        let mut sum = "LIMIT".to_string();
        for i in 1..to_fill {
            files.push((
                format!("m{i}.py"),
                format!("def f{i}(n: int) -> int:\n    return n\n"),
            ));
            main.push_str(&format!("from m{i} import f{i}\n"));
            sum.push_str(&format!(" + f{i}({i})"));
        }
        main.push_str(&format!("\n\ndef total() -> int:\n    return {sum}\n"));
        files.push(("main.py".to_string(), main));
        let files: Vec<(&str, &str)> = files
            .iter()
            .map(|(file, text)| (file.as_str(), text.as_str()))
            .collect();

        // The command, with an empty replay folder: a call would keep its
        // request there. A stop ends it like every other stop.
        let replay = dir.path().join("empty-replay");
        fs::create_dir_all(&replay).unwrap();
        let (code, stdout, report) = convert_python(
            dir.path(),
            &files,
            &["--replay".as_ref(), replay.as_os_str()],
        );
        assert_eq!(code, Some(1), "{stdout}");
        let kept = fs::read_dir(&replay).unwrap().count();
        assert_eq!(kept, usize::from(calls > 0), "{stdout}");
        assert_eq!(report["llm"]["calls"], usize::from(calls > 0));

        let (skeleton, report, asked) = convert_answering(
            &dir.path().join("project"),
            &dir.path().join("answered"),
            DEFAULT_LIMITS.max_calls,
            |slot| {
                let body = if slot.ts_name == "total" { "0" } else { "n" };
                format!("{} {{ {body} }}", slot.signature.as_deref().unwrap())
            },
        );
        assert_eq!(skeleton.modules.len(), to_fill + 1);
        assert_eq!(asked, calls, "{report:#}");
        assert_eq!(report["llm"]["calls"], calls);
        assert_eq!(report["complete"], calls > 0, "{report:#}");
        if calls > 0 {
            assert!(report["stopped"].is_null(), "{report:#}");
            continue;
        }
        let why = "채울 모듈이 41개로 LLM 호출 상한(40회)보다 많아 모델을 부르지 않고 멈췄습니다(모듈마다 한 번은 물어야 합니다). 케이스가 있는 샘플이면 함수를 골라 convert --partial로 옮길 수 있고(고를 함수는 suggest가 보여 줍니다), 뼈대만 쓰려면 --skeleton-only를 붙이세요";
        assert_eq!(report["stopped"], why);
        assert!(stdout.contains(&format!("멈춘 이유: {why}\n")), "{stdout}");
        assert_eq!(report["builds"], 0);
        assert_eq!(report["counts"]["failed"], to_fill);
        // The skeleton is left, as after a stop at the first call.
        let left = fs::read_to_string(dir.path().join("answered/src/m1.rs")).unwrap();
        assert!(left.contains("todo!()"), "{left}");

        // The skeleton alone asks nothing, so it does not stop.
        let alone = tempfile::tempdir().unwrap();
        let (code, stdout, _) = convert_python(alone.path(), &files, &["--skeleton-only".as_ref()]);
        assert_eq!(code, Some(0), "{stdout}");
    }
}

/// Issue #416: a C header whose type the rules leave to the model is asked
/// about without a function in it, and counts. A Go package is one module,
/// and Go has no partial conversion, so its stop does not name one.
#[test]
fn a_c_header_with_a_type_and_a_go_package_count_as_modules_to_fill() {
    let _serial = serial();
    let partial = "케이스가 있는 샘플이면 함수를 골라 convert --partial로 옮길 수 있고(고를 함수는 suggest가 보여 줍니다), 뼈대만 쓰려면 --skeleton-only를 붙이세요";
    let no_partial =
        "뼈대만 쓰려면 --skeleton-only를 붙이세요(이 언어는 부분 변환을 하지 않습니다)";
    let programs: [(&[(&str, &str)], &str); 2] = [
        (
            &[
                (
                    "pair.h",
                    "#ifndef PAIR_H\n#define PAIR_H\nstruct pair { char *name; int n; };\n#endif\n",
                ),
                (
                    "main.c",
                    "#include \"pair.h\"\n#include <stdio.h>\nint main(void) { struct pair p = {\"a\", 1}; printf(\"%s %d\\n\", p.name, p.n); return 0; }\n",
                ),
            ],
            partial,
        ),
        (
            &[
                ("go.mod", "module app\n\ngo 1.21\n"),
                (
                    "twice/twice.go",
                    "package twice\n\nfunc Twice(n int) int { return n * 2 }\n",
                ),
                (
                    "main.go",
                    "package main\n\nimport (\n\t\"app/twice\"\n\t\"fmt\"\n)\n\nfunc main() { fmt.Println(twice.Twice(2)) }\n",
                ),
            ],
            no_partial,
        ),
    ];
    for (files, instead) in programs {
        let dir = tempfile::tempdir().unwrap();
        let project = dir.path().join("two");
        for (file, text) in files {
            let path = project.join("src").join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        let convert = |max_calls: usize| {
            let out = dir.path().join(format!("out-{max_calls}"));
            convert_answering(&project, &out, max_calls, |_| "not Rust".into())
        };
        let (_, report, asked) = convert(1);
        assert_eq!(asked, 0, "{report:#}");
        let why = format!(
            "채울 모듈이 2개로 LLM 호출 상한(1회)보다 많아 모델을 부르지 않고 멈췄습니다(모듈마다 한 번은 물어야 합니다). {instead}"
        );
        assert_eq!(report["stopped"], why);
        // With a call for each it goes on.
        let (_, report, asked) = convert(2);
        assert_eq!(asked, 2, "{report:#}");
    }
}

/// Issue #206: the report names a function and its file in the characters
/// the screen would show, as its notes do.
#[test]
fn the_report_names_a_function_in_visible_characters() {
    let fill = format!("```rust\n{SHOUT_OK}\n\n{MAIN_OK}\n\n{MODULE_INIT}\n```");
    let run = convert_shout_with(
        &[&fill],
        rustport::fill::DEFAULT_LIMITS,
        Setup {
            edit: Some(|skeleton| {
                let slot = skeleton
                    .slots
                    .iter_mut()
                    .find(|s| s.id == "main_ts::shout")
                    .unwrap();
                slot.ts_name = "sh\u{202e}out".into();
                slot.ts_file = "ma\u{1b}[2Jin.ts".into();
            }),
            ..Setup::default()
        },
    );
    assert!(run.complete, "{:#}", run.report);
    let shout = function(&run.report, "main_ts::shout");
    assert_eq!(shout["ts_name"], "sh\\u{202e}out");
    assert_eq!(shout["ts_file"], "ma\\u{1b}[2Jin.ts");
    let main = function(&run.report, "main_ts::main");
    assert_eq!(main["ts_name"], "main");
    assert_eq!(main["ts_file"], "main.ts");
}

fn function<'a>(report: &'a serde_json::Value, id: &str) -> &'a serde_json::Value {
    report["functions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["id"] == id)
        .unwrap()
}

#[test]
fn a_function_left_as_todo_leaves_the_conversion_incomplete() {
    // A plain project: no case calls anything, the crate builds once
    // `shout` is given up, and the conversion is still not complete.
    let fill = format!("```rust\n{SHOUT_BROKEN}\n\n{MAIN_OK}\n\n{MODULE_INIT}\n```");
    let still_broken = format!("```rust\n{SHOUT_BROKEN}\n```");
    let run = convert_shout_with(
        &[&fill, &still_broken, "never asked"],
        Limits {
            max_calls: 10,
            compile_retries: 1,
            fix_rounds: 3,
        },
        Setup {
            plain: true,
            ..Setup::default()
        },
    );
    assert_eq!(run.prompts.len(), 2);
    assert_eq!(run.report["build_ok"], true, "{:#}", run.report);
    assert_eq!(run.report["counts"]["failed"], 1);
    assert!(run.report["stopped"].is_null(), "{:#}", run.report);
    assert!(!run.complete);
    assert_eq!(run.report["complete"], false);
}

/// `shout` writing a file, which the original TypeScript function does
/// not: the answer check refuses it (issue #82's shape).
const SHOUT_WRITES: &str = "pub fn shout(word: &str) -> String {\n    js::rt_write_file(\"log\", word);\n    format!(\"{}!\", word.to_uppercase())\n}";
const NOT_ACCEPTED: &str = "Your previous answer was not accepted for these reasons:\n";

/// `later` without the paragraph that quotes the refusal, which must be
/// the only difference from `earlier`.
fn without_refusal(later: &str) -> String {
    let start = later.find(NOT_ACCEPTED).unwrap();
    let end = start + later[start..].find("\n\n").unwrap() + 2;
    format!("{}{}", &later[..start], &later[end..])
}

#[test]
fn a_refused_compile_fix_answer_is_quoted_in_the_next_compile_fix() {
    // Issue #82: the first compile fix of `shout` is refused, so `shout`
    // still does not compile and the code and the errors are the same.
    // The next compile fix says why the answer was not taken, and that is
    // all that differs; the answer after it is taken.
    let fill = format!("```rust\n{SHOUT_BROKEN}\n\n{MAIN_OK}\n\n{MODULE_INIT}\n```");
    let refused = format!("```rust\n{SHOUT_WRITES}\n```");
    let fixed = format!("```rust\n{SHOUT_OK}\n```");
    let (complete, report, prompts) =
        convert_shout(&[&fill, &refused, &fixed], rustport::fill::DEFAULT_LIMITS);
    assert!(complete, "{report:#}");
    assert_eq!(prompts.len(), 3);
    assert!(!prompts[1].contains(NOT_ACCEPTED), "{}", prompts[1]);
    assert_ne!(prompts[1], prompts[2]);
    let quoted = &prompts[2][prompts[2].find(NOT_ACCEPTED).unwrap()..];
    assert!(
        quoted.starts_with(&format!(
            "{NOT_ACCEPTED}- main_ts::shout: 원본 TypeScript 함수가 파일을 바꾸지 않으므로 파일을 바꾸는 런타임 함수를 쓸 수 없습니다: rt_write_file"
        )),
        "{quoted}"
    );
    assert!(
        quoted.contains("\n\nReply with one ```rust block"),
        "{quoted}"
    );
    assert_eq!(without_refusal(&prompts[2]), prompts[1]);
    assert_eq!(function(&report, "main_ts::shout")["compile_fixes"], 2);
}

#[test]
fn the_same_refusal_on_the_same_code_is_not_asked_again() {
    // Issue #82: the second compile fix is refused the same way as the
    // first. The third would be the second prompt again, so it is not
    // asked: `shout` is given up at the next build, without a call.
    let fill = format!("```rust\n{SHOUT_BROKEN}\n\n{MAIN_OK}\n\n{MODULE_INIT}\n```");
    let refused = format!("```rust\n{SHOUT_WRITES}\n```");
    let run = convert_shout_with(
        &[&fill, &refused, &refused, "never asked"],
        Limits {
            max_calls: 10,
            compile_retries: 5,
            fix_rounds: 3,
        },
        Setup {
            plain: true,
            ..Setup::default()
        },
    );
    assert_eq!(run.prompts.len(), 3, "{:#}", run.report);
    assert_eq!(without_refusal(&run.prompts[2]), run.prompts[1]);
    let requests: Vec<&str> = run.report["llm"]["requests"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["purpose"].as_str().unwrap())
        .collect();
    assert_eq!(requests, ["fill", "compile_fix", "compile_fix"]);
    let notes = run.report["notes"].to_string();
    assert!(
        notes.contains("컴파일 수정 요청(main_ts)이 바로 앞 요청과 같아 다시 묻지 않았습니다"),
        "{notes}"
    );
    let shout = function(&run.report, "main_ts::shout");
    assert_eq!(shout["origin"], "failed", "{:#}", run.report);
    assert_eq!(shout["compile_fixes"], 2);
    assert_eq!(run.report["build_ok"], true);
    assert!(run.report["stopped"].is_null(), "{:#}", run.report);
    assert!(!run.complete);
}

#[test]
fn a_refusal_the_build_after_it_made_moot_is_not_quoted_later() {
    // Issue #86: the compile fix of `shout` also rewrites `main`, which was
    // not asked (refused); `shout` is taken and the crate builds. A case fix
    // then breaks `shout`, and the compile fix after it is about the new
    // errors only: the old refusal is not quoted there.
    let fill = format!("```rust\n{SHOUT_BROKEN}\n\n{MAIN_OK}\n\n{MODULE_INIT}\n```");
    let partly = format!("```rust\n{SHOUT_NO_BANG}\n\n{MAIN_OK}\n```");
    let breaks = format!("```rust\n// file: src/main_ts.rs\n{SHOUT_BROKEN}\n```");
    let fixed = format!("```rust\n{SHOUT_OK}\n```");
    let (complete, report, prompts) = convert_shout(
        &[&fill, &partly, &breaks, &fixed],
        rustport::fill::DEFAULT_LIMITS,
    );
    assert!(complete, "{report:#}");
    let requests: Vec<&str> = report["llm"]["requests"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["purpose"].as_str().unwrap())
        .collect();
    assert_eq!(
        requests,
        ["fill", "compile_fix", "case_fix", "compile_fix"],
        "{report:#}"
    );
    let notes = report["notes"].to_string();
    assert!(
        notes.contains("main_ts::main): 이번에 묻지 않은 함수입니다"),
        "{notes}"
    );
    assert!(!prompts[3].contains(NOT_ACCEPTED), "{}", prompts[3]);
}

#[test]
fn a_refused_case_fix_part_is_quoted_in_the_next_case_fix() {
    // Issue #82 for case fixes: the first case fix rewrites `main` (taken)
    // and `shout` (refused); the "two" case still fails, and the second
    // case fix says why `shout` was not taken.
    let fill = format!("```rust\n{SHOUT_NO_BANG}\n\n{MAIN_OK}\n\n{MODULE_INIT}\n```");
    let partly = format!("```rust\n// file: src/main_ts.rs\n{SHOUT_WRITES}\n\n{MAIN_OK}\n```");
    let fixed = format!("```rust\n// file: src/main_ts.rs\n{SHOUT_OK}\n```");
    let (complete, report, prompts) =
        convert_shout(&[&fill, &partly, &fixed], rustport::fill::DEFAULT_LIMITS);
    assert!(complete, "{report:#}");
    assert_eq!(prompts.len(), 3);
    assert!(!prompts[1].contains(NOT_ACCEPTED), "{}", prompts[1]);
    assert!(
        prompts[2].contains(&format!("{NOT_ACCEPTED}- main_ts::shout: ")),
        "{}",
        prompts[2]
    );
    assert!(prompts[2].contains("rt_write_file"), "{}", prompts[2]);
    assert_eq!(without_refusal(&prompts[2]), prompts[1]);
}

#[test]
fn an_error_in_code_the_rules_wrote_stops_at_once() {
    // `shout`'s body comes from the rules here and does not compile: the
    // model cannot fix it and giving it up changes nothing.
    let fill = format!("```rust\n{MAIN_OK}\n\n{MODULE_INIT}\n```");
    let run = convert_shout_with(
        &[&fill, "never asked"],
        rustport::fill::DEFAULT_LIMITS,
        Setup {
            edit: Some(|skeleton| {
                let slot = skeleton
                    .slots
                    .iter_mut()
                    .find(|s| s.id == "main_ts::shout")
                    .unwrap();
                slot.rule_body = Some("{\n    word.len()\n}".into());
            }),
            ..Setup::default()
        },
    );
    assert!(!run.complete);
    assert_eq!(run.prompts.len(), 1);
    assert_eq!(run.report["builds"], 1, "{:#}", run.report);
    let stopped = run.report["stopped"].as_str().unwrap();
    assert!(
        stopped.contains("main_ts::shout") && stopped.contains("규칙의 버그"),
        "{stopped}"
    );
    let notes = run.report["notes"].to_string();
    assert!(notes.contains("mismatched types"), "{notes}");
}

#[test]
fn helpers_that_repeat_skeleton_items_are_left_out_without_a_compile_fix() {
    // The skeleton has a literal constant and a tuple alias; the answer
    // writes both out again. A second copy would be E0428, which the model
    // cannot fix, so they are left out when the answer is read.
    let fill = format!(
        "```rust\npub const LIMIT: f64 = 3.0;\n\npub type Pair = (String, f64);\n\n{SHOUT_OK}\n\n{MAIN_OK}\n\n{MODULE_INIT}\n```"
    );
    let run = convert_shout_with(
        &[&fill],
        rustport::fill::DEFAULT_LIMITS,
        Setup {
            edit: Some(|skeleton| {
                let module = skeleton
                    .modules
                    .iter_mut()
                    .find(|m| m.name == "main_ts")
                    .unwrap();
                module
                    .header
                    .push_str("\npub const LIMIT: f64 = 3.0;\npub type Pair = (String, f64);\n");
            }),
            ..Setup::default()
        },
    );
    assert!(run.complete, "{:#}", run.report);
    assert_eq!(run.prompts.len(), 1);
    assert_eq!(run.report["builds"], 1, "{:#}", run.report);
    let notes = run.report["notes"].to_string();
    for key in ["main_ts::const LIMIT", "main_ts::type Pair"] {
        assert!(
            notes.contains(&format!("{key}: 뼈대에 이미 있는 이름이라")),
            "{notes}"
        );
    }
}

#[test]
fn an_error_the_models_helper_causes_in_rules_code_is_not_called_a_rules_bug() {
    // `shout`'s body comes from the rules and compiles on its own; the
    // model's helper `type String = u8;` breaks it. The run stops as well
    // (asking cannot fix the rules' code), but says whose code it was.
    let fill = format!("```rust\n{MAIN_OK}\n\n{MODULE_INIT}\n\ntype String = u8;\n```");
    let run = convert_shout_with(
        &[&fill, "never asked"],
        rustport::fill::DEFAULT_LIMITS,
        Setup {
            edit: Some(|skeleton| {
                let slot = skeleton
                    .slots
                    .iter_mut()
                    .find(|s| s.id == "main_ts::shout")
                    .unwrap();
                slot.rule_body = Some("{\n    word.to_uppercase() + \"!\"\n}".into());
            }),
            ..Setup::default()
        },
    );
    assert!(!run.complete);
    assert_eq!(run.prompts.len(), 1);
    let stopped = run.report["stopped"].as_str().unwrap();
    assert!(
        stopped.contains("모델이 더한 코드 때문에") && !stopped.contains("(규칙의 버그)"),
        "{stopped}"
    );
    let notes = run.report["notes"].to_string();
    assert!(notes.contains("모델 코드 때문(main_ts::shout)"), "{notes}");
}

#[test]
fn a_last_fix_that_breaks_the_build_leaves_the_best_crate() {
    // 1/2 after the fill; the case fix breaks `shout`, and its compile fix
    // is past the call limit.
    let fill = format!("```rust\n{SHOUT_NO_BANG}\n\n{MAIN_OK}\n\n{MODULE_INIT}\n```");
    let breaks = format!("```rust\n// file: src/main_ts.rs\n{SHOUT_BROKEN}\n```");
    let run = convert_shout_with(
        &[&fill, &breaks, "never asked"],
        Limits {
            max_calls: 2,
            compile_retries: 3,
            fix_rounds: 3,
        },
        Setup::default(),
    );
    assert!(!run.complete);
    assert_eq!(run.prompts.len(), 2);
    // The crate on disk and the report are the 1/2 state that built.
    assert_eq!(run.report["build_ok"], true, "{:#}", run.report);
    assert_eq!(run.report["compare"]["passed"], 1);
    let code = fs::read_to_string(run.out.join("src/main_ts.rs")).unwrap();
    assert!(
        code.contains("word.to_uppercase()") && !code.contains("word.len()"),
        "{code}"
    );
    assert!(run.report["notes"].to_string().contains("되돌렸습니다"));
    assert_eq!(function(&run.report, "main_ts::shout")["origin"], "llm");
}

#[test]
fn case_fixes_stop_after_their_rounds() {
    // The case fix changes nothing that matters; one round is the limit,
    // well before the call limit.
    let fill = format!("```rust\n{SHOUT_NO_BANG}\n\n{MAIN_OK}\n\n{MODULE_INIT}\n```");
    let same = format!("```rust\n// file: src/main_ts.rs\n{SHOUT_NO_BANG}\n```");
    let run = convert_shout_with(
        &[&fill, &same, &same, "never asked"],
        Limits {
            max_calls: 10,
            compile_retries: 3,
            fix_rounds: 1,
        },
        Setup::default(),
    );
    assert_eq!(run.prompts.len(), 2, "{:#}", run.report);
    assert!(run.report["stopped"].is_null(), "{:#}", run.report);
    assert_eq!(run.report["compare"]["passed"], 1);
    assert_eq!(function(&run.report, "main_ts::shout")["case_fixes"], 1);
}

/// Issue #189, with `js::json_as` and `js::json_as_declared` in one program:
/// printing two fields of a package.json works whatever other keys the file
/// has; writing the todos back stops at a key that would be lost. What a
/// declared field cannot hold stops both.
#[test]
fn undeclared_json_keys_stop_only_a_program_that_would_lose_them() {
    const ABOUT: &str = "pub fn about() -> Result<String, Exception> {
    let text = js::read_file_utf8(\"package.json\")?;
    let pkg = js::json_as_declared::<Package>(js::json_parse(&text)?);
    Ok(format!(\"{} {}\\n\", pkg.name, pkg.repository.url))
}";
    const FINISH: &str = "pub fn finish() -> Result<String, Exception> {
    let text = js::read_file_utf8(\"todos.json\")?;
    let mut todos = js::json_as::<Vec<Todo>>(js::json_parse(&text)?);
    for todo in &mut todos {
        todo.done = true;
    }
    js::rt_write_file(\"todos.json\", &(js::json_stringify(&todos, 2) + \"\\n\"), None)?;
    Ok(format!(\"{} done\\n\", js::number_to_string(todos.len() as f64)))
}";
    const INIT: &str = "pub fn module_init() {
    let about_it = js::argv().get(2).is_some_and(|a| a == \"about\");
    match if about_it { about() } else { finish() } {
        Ok(text) => js::stdout_write(&text),
        Err(e) => panic!(\"{e:?}\"),
    }
}";
    let fill = format!("```rust\n{ABOUT}\n\n{FINISH}\n\n{INIT}\n```");
    // The case fix changes nothing: its prompt shows how the cases failed.
    let same = format!("```rust\n// file: src/main_ts.rs\n{ABOUT}\n```");
    let run = convert_shout_with(
        &[&fill, &same],
        Limits {
            max_calls: 2,
            compile_retries: 0,
            fix_rounds: 1,
        },
        Setup {
            fixture: Some("reads"),
            ..Setup::default()
        },
    );
    assert_eq!(run.prompts.len(), 2, "{:#}", run.report);
    assert!(
        run.prompts[0].contains(
            "For `Package` write js::json_as_declared::<T>(value) instead, with the same signature; js::json_as is for `Todo[]` and any type not named here."
        ),
        "{}",
        run.prompts[0]
    );
    assert_eq!(run.report["compare"]["passed"], 2, "{:#}", run.report);
    assert_eq!(
        run.report["compare"]["failing"],
        serde_json::json!(["about-no-url", "about-null", "finish-note"])
    );
    for why in [
        "missing field `url`",
        "invalid type: null, expected a string",
        "$[0].note would not be written back as it was read",
    ] {
        assert!(run.prompts[1].contains(why), "{why}\n{}", run.prompts[1]);
    }
}

/// Issue #224: the program makes a todo in another order than it declares.
/// Its file has the keys in the order of the original, and it can read back
/// what it or the original wrote: with the fields as declared, the first case
/// wrote another file, and the second stopped at the order of the keys.
#[test]
fn a_program_reads_the_json_it_wrote_in_the_order_it_makes_objects() {
    const FILL: &str = "```rust
pub fn load() -> Result<Vec<Todo>, Exception> {
    let text = js::read_file_utf8(\"todos.json\")?;
    Ok(js::json_as::<Vec<Todo>>(js::json_parse(&text)?))
}

pub fn save(todos: &[Todo]) -> Result<(), Exception> {
    js::rt_write_file(\"todos.json\", &(js::json_stringify(todos, 2) + \"\\n\"), None)?;
    Ok(())
}

pub fn add(todos: &[Todo], title: &str) -> Vec<Todo> {
    let mut all = todos.to_vec();
    all.push(Todo { id: todos.len() as f64 + 1.0, title: title.to_string(), done: false });
    all
}

fn run() -> Result<usize, Exception> {
    let argv = js::argv();
    let start = if argv[2] == \"new\" { Vec::new() } else { load()? };
    save(&add(&start, &argv[3]))?;
    Ok(load()?.len())
}

pub fn module_init() {
    match run() {
        Ok(n) => js::stdout_write(&format!(\"{} todos\\n\", js::number_to_string(n as f64))),
        Err(e) => panic!(\"{e:?}\"),
    }
}
```";
    let run = convert_shout_with(
        &[FILL],
        Limits {
            max_calls: 1,
            compile_retries: 0,
            fix_rounds: 0,
        },
        Setup {
            fixture: Some("keyorder"),
            ..Setup::default()
        },
    );
    assert_eq!(run.report["compare"]["passed"], 2, "{:#}", run.report);
    assert_eq!(run.report["compare"]["failing"], serde_json::json!([]));
}

/// Issue #244: the tag of a union is the value its literal enum has for it,
/// also where values have one name before they are numbered (`+`, `-` and `*`
/// are `V`, `a` and `A` are `A`) and the union lists them in another order.
/// Every variant gave the first value, and the crate still built.
#[test]
fn a_union_gives_the_tag_its_literal_enum_declares() {
    let answer = r#"```rust
pub fn show(e: &Expr) -> String {
    format!("{} {} {}", js::number_to_string(e.left()), e.op(), js::number_to_string(e.right()))
}

pub fn spell(w: &Word) -> String {
    format!("{} {}", w.size(), w.text())
}

pub fn module_init() {
    let add = Expr::V3 { left: 1.0, right: 2.0 };
    let sub = Expr::V2 { left: 5.0, right: 3.0 };
    let mul = Expr::V { left: 4.0, right: 6.0 };
    for e in [add, sub, mul] {
        js::stdout_write(&format!("{}\n", show(&e)));
    }
    let low = Word::A2 { text: "low".to_string() };
    let high = Word::A { text: "HIGH".to_string() };
    for w in [low, high] {
        js::stdout_write(&format!("{}\n", spell(&w)));
    }
}
```"#;
    let limits = Limits {
        fix_rounds: 0,
        ..rustport::fill::DEFAULT_LIMITS
    };
    let setup = Setup {
        fixture: Some("tags"),
        ..Setup::default()
    };
    let run = convert_shout_with(&[answer], limits, setup);
    let code = fs::read_to_string(run.out.join("src/main_ts.rs")).unwrap();
    let compared = &run.report["compare"];
    for expected in [
        "pub enum Op {\n    #[serde(rename = \"+\")]\n    V,\n    #[serde(rename = \"-\")]\n    V2,\n    #[serde(rename = \"*\")]\n    V3,\n}",
        "pub enum Size {\n    #[serde(rename = \"a\")]\n    A,\n    #[serde(rename = \"A\")]\n    A2,\n}",
        // `*`, `-`, `+`, then `A`, `a`.
        "    pub fn op(&self) -> Op {\n        match self {\n            Expr::V { .. } => Op::V3,\n            Expr::V2 { .. } => Op::V2,\n            Expr::V3 { .. } => Op::V,\n        }\n",
        "    pub fn size(&self) -> Size {\n        match self {\n            Word::A { .. } => Size::A2,\n            Word::A2 { .. } => Size::A,\n        }\n",
    ] {
        assert!(code.contains(expected), "{expected}\n{code}\n{compared:#}");
    }
    // The built crate prints the tags the TypeScript program prints.
    assert_eq!(run.report["build_ok"], true, "{:#}", run.report);
    assert_eq!(compared["passed"], 1, "{:#}", run.report);
    assert!(run.complete, "{:#}", run.report);
}

/// Issue #398: an object may have a value of its own where its class has one
/// (`Bad("too big", 422)` below `status_code = 400`). Both are read, and the
/// crate prints what Python printed.
#[test]
fn a_class_value_and_the_value_of_an_object_are_two() {
    let answer = r#"```rust
impl ApiError {
    pub fn new(message: &str, status_code: Option<i64>, detail: Option<&str>) -> Self {
        ApiError {
            message: message.to_string(),
            status_code: status_code.unwrap_or(ApiError::STATUS_CODE),
            detail: detail.filter(|d| !d.is_empty()).map(str::to_string),
        }
    }
}

impl Bad {
    pub fn new(message: &str, status_code: Option<i64>, detail: Option<&str>) -> Self {
        let base = ApiError::new(message, status_code, detail);
        Bad {
            message: base.message,
            status_code: status_code.unwrap_or(Bad::STATUS_CODE),
            detail: base.detail,
        }
    }
}

impl Counter {
    pub fn add(&mut self, step: Option<i64>) {
        if let Some(step) = step {
            self.step = step;
        }
        self.count += self.step;
    }

    pub fn name(&mut self, label: &str) {
        self.label = Some(label.to_string());
    }
}

pub fn check(size: i64) -> Result<i64, Exception> {
    if size > 9 {
        return Err(Bad::new("too big", Some(422), Some("at most 9")).into());
    }
    if size < 0 {
        return Err(Bad::new("negative", None, None).into());
    }
    Ok(size)
}

fn show(message: &str, status_code: i64, detail: &Option<String>) {
    py::print(&format!("{message} {status_code} {}", detail.as_deref().unwrap_or("None")));
}

pub fn main() {
    for size in [3, 12, -1] {
        match check(size) {
            Ok(size) => py::print(&format!("size {size}")),
            Err(Exception::ApiError(e)) => show(&e.message, e.status_code, &e.detail),
            Err(Exception::Bad(e)) => show(&e.message, e.status_code, &e.detail),
            Err(e) => panic!("{}", e.message()),
        }
    }
    let plain = ApiError::new("plain", None, None);
    let zero = ApiError::new("zero", Some(0), Some(""));
    show(&plain.message, plain.status_code, &plain.detail);
    show(&zero.message, zero.status_code, &zero.detail);
    show(&format!("classes {}", ApiError::STATUS_CODE), Bad::STATUS_CODE, &ApiError::DETAIL);
    let mut one = Counter::new();
    let mut two = Counter::new();
    one.add(Some(5));
    one.add(None);
    two.name("second");
    show(&format!("one {}", one.count), one.step, &one.label);
    show(&format!("two {}", two.count), two.step, &two.label);
    show(&format!("class {}", Counter::COUNT), Counter::STEP, &Counter::LABEL);
}

pub fn main_guard() {
    main();
}
```"#;
    let limits = Limits {
        fix_rounds: 0,
        ..rustport::fill::DEFAULT_LIMITS
    };
    let setup = Setup {
        fixture: Some("own-values"),
        ..Setup::default()
    };
    let run = convert_shout_with(&[answer], limits, setup);
    assert_eq!(run.report["build_ok"], true, "{:#}", run.report);
    assert_eq!(run.report["compare"]["passed"], 1, "{:#}", run.report);
    assert!(run.complete, "{:#}", run.report);
    for expected in [
        " Its `status_code` starts as `400`, as a class below the one that sets it says.",
        "    /// The value of the class itself, which the field `status_code` of an object starts with.\n    pub const STATUS_CODE: i64 = 500;\n",
    ] {
        assert!(run.prompts[0].contains(expected), "{}", run.prompts[0]);
    }
}

/// Runs `answer` as the bodies of the fixture `name`, whose cases Node
/// recorded: all three must match.
fn fills_like_node(name: &'static str, answer: &str) {
    let limits = Limits {
        fix_rounds: 0,
        ..rustport::fill::DEFAULT_LIMITS
    };
    let setup = Setup {
        fixture: Some(name),
        ..Setup::default()
    };
    let run = convert_shout_with(&[answer], limits, setup);
    assert_eq!(run.report["build_ok"], true, "{:#}", run.report);
    assert_eq!(run.report["compare"]["passed"], 3, "{:#}", run.report);
    assert!(run.complete, "{:#}", run.report);
    assert!(
        run.prompts[0].contains("Everything here runs in order, without promises"),
        "{}",
        run.prompts[0]
    );
}

/// Issue #269: `async` functions, `await` and `fs/promises` are plain
/// functions and calls. The file is read, changed and written, and the
/// `.catch` of the last call gets what a function below it threw.
#[test]
fn async_functions_run_as_plain_ones() {
    let answer = r#"```rust
pub fn load(path: &str) -> Result<Vec<Task>, Exception> {
    let text = js::read_file_utf8(path).unwrap_or_else(|_| "[]".to_string());
    Ok(js::json_as::<Vec<Task>>(js::json_parse(&text)?))
}

pub fn save(path: &str, tasks: &[Task]) -> Result<(), Exception> {
    let text = format!("{}\n", js::json_stringify(tasks, 0));
    js::rt_write_file(path, &text, None)?;
    Ok(())
}

pub fn finish(tasks: &mut Vec<Task>, title: &str) -> Result<(), Exception> {
    match tasks.iter_mut().find(|t| t.title == title) {
        Some(task) => {
            task.done = true;
            Ok(())
        }
        None => Err(js::JsError::new("Error", &format!("no task {title}")).into()),
    }
}

pub fn main(command: &str, title: &str) -> Result<(), Exception> {
    let mut tasks = load("tasks.json")?;
    if command == "add" {
        tasks.push(Task { title: title.to_string(), done: false });
    } else if command == "done" {
        finish(&mut tasks, title)?;
    } else {
        return Err(js::JsError::new("Error", &format!("unknown command {command}")).into());
    }
    save("tasks.json", &tasks)?;
    for task in &tasks {
        js::console_log(&format!("{} {}", if task.done { "x" } else { "-" }, task.title));
    }
    Ok(())
}

pub fn module_init() {
    let args = js::argv();
    let at = |i: usize| args.get(i).map_or("", String::as_str);
    if let Err(error) = main(at(2), at(3)) {
        js::console_error(&format!("error: {}", error.message()));
        js::set_exit_code(1);
    }
}
```"#;
    fills_like_node("async-tasks", answer);
}

/// Issue #269: a last call that nothing catches ends the program with exit
/// code 1, after what it printed before it failed.
#[test]
fn an_uncaught_rejection_ends_with_exit_code_1() {
    let answer = r#"```rust
pub fn total(path: &str) -> Result<f64, Exception> {
    let text = js::read_file_utf8(path)?;
    let mut sum = 0.0;
    for line in js::trim(&text).split('\n') {
        let n = js::parse_number(line);
        if n.is_nan() {
            return Err(js::JsError::new("Error", &format!("not a number: {line}")).into());
        }
        sum += n;
    }
    Ok(sum)
}

pub fn main() -> Result<(), Exception> {
    for path in &js::argv()[2..] {
        js::console_log(&format!("{path}: {}", js::number_to_string(total(path)?)));
    }
    Ok(())
}

pub fn module_init() {
    if let Err(error) = main() {
        js::console_error(&format!("{}: {}", error.name(), error.message()));
        js::set_exit_code(1);
    }
}
```"#;
    fills_like_node("async-fails", answer);
}

/// Every TypeScript fixture, the frontend's and the skeleton's own (one per
/// construct that once broke the skeleton: prelude names, number keys,
/// Infinity and NaN fields, a generic class, types that hold themselves,
/// stored callbacks, those in Python too), written out with `todo!()`
/// bodies, passes the confined `cargo check`.
#[test]
fn every_fixture_skeleton_passes_cargo_check() {
    let _serial = serial();
    let dir = tempfile::tempdir().unwrap();
    let mut projects = Vec::new();
    for parent in ["tests/fixtures/ts", "tests/fixtures/skeleton"] {
        for entry in fs::read_dir(repo().join(parent)).unwrap() {
            projects.push(entry.unwrap().path());
        }
    }
    projects.sort();
    assert!(projects.len() >= 8, "{projects:?}");
    for project in projects {
        let name = project.file_name().unwrap().to_string_lossy().to_string();
        let run = rustport()
            .arg("convert")
            .arg(&project)
            .arg("--skeleton-only")
            .arg("--out")
            .arg(dir.path().join(&name))
            .arg("--target-dir")
            .arg(shared_target("skeletons"))
            .output()
            .unwrap();
        assert_eq!(
            run.status.code(),
            Some(0),
            "{name}:\n{}{}",
            stdout_text(&run),
            stderr_text(&run)
        );
    }
    // Issue #189: in a program that reads JSON into its types, those JSON
    // can give derive `Deserialize`, which `js::json_as` needs; a class, a
    // `Date` and what holds one do not.
    let code = fs::read_to_string(dir.path().join("jsonreads/src/main_ts.rs")).unwrap();
    let reads = |code: &str, name: &str| {
        let at = ["pub struct", "pub enum"]
            .iter()
            .find_map(|item| code.find(&format!("{item} {name} {{")))
            .or_else(|| code.find(&format!("pub struct {name}(")))
            .expect(name);
        let head = &code[code[..at].rfind("#[derive").expect(name)..at];
        head.contains("serde::Deserialize")
    };
    for name in [
        "Level", "Todo", "Store", "Shape", "Page<T>", "Tree", "Nest", "Wood",
    ] {
        assert!(reads(&code, name), "{name}\n{code}");
    }
    for name in ["Cart", "Order", "Dated"] {
        assert!(!reads(&code, name), "{name}\n{code}");
    }
    for project in ["process-names/src/process_ts.rs", "types/src/shapes.rs"] {
        let code = fs::read_to_string(dir.path().join(project)).unwrap();
        assert!(code.contains("serde::Serialize"), "{project}\n{code}");
        assert!(!code.contains("Deserialize"), "{project}\n{code}");
    }
    // A module and a field named `process` get other Rust names; the
    // field keeps its JSON name.
    let out = dir.path().join("process-names/src");
    assert!(out.join("process_ts.rs").is_file());
    let main = fs::read_to_string(out.join("main_ts.rs")).unwrap();
    assert!(main.contains("use crate::process_ts::{"), "{main}");
    let jobs = fs::read_to_string(out.join("process_ts.rs")).unwrap();
    assert!(
        jobs.contains("    #[serde(rename = \"process\")]\n    pub process_: String,"),
        "{jobs}"
    );
    // Issue #169: names the checks of the crate refuse wherever they
    // stand get a `_` in every language, and fields keep their JSON names.
    for (file, expected) in [
        (
            "refused-names/src/include_ts.rs",
            &[
                "    #[serde(rename = \"include\")]\n    pub include_: Vec<String>,",
                "    #[serde(rename = \"unsafe\")]\n    pub unsafe_: bool,",
                "    #[serde(rename = \"extern\")]\n    pub extern_: f64,",
                "    pub r#type: String,\n    #[serde(rename = \"Type\")]\n    pub type2: String,\n    #[serde(rename = \"type2\")]\n    pub type22: String,",
                "pub fn include_(config: &Config, unsafe_: &str) -> Config",
                "pub fn macro_(&self) -> &'static str",
            ][..],
        ),
        (
            "refused-names/src/main_ts.rs",
            &[
                "use crate::include_ts::{",
                "pub fn include_(&mut self, macro_: &crate::include_ts::Part) -> String",
            ],
        ),
        (
            "refused-names-py/src/include_py.rs",
            &[
                "    pub unsafe_: bool,",
                "    pub include_: Vec<String>,",
                "pub fn macro_(&self, include_: &str) -> String",
                "pub fn include_(config: &mut Config, unsafe_: &str) -> i64",
            ],
        ),
        (
            "refused-names-c/src/main_c.rs",
            &[
                "    pub include_: i32,\n    pub unsafe_: i32,\n    pub macro_: i32,",
                "\nfn include_(mut config: &mut Config, mut unsafe_: i32) -> i32",
            ],
        ),
        (
            "refused-names-go/src/main_go.rs",
            &[
                "    pub include_: Vec<String>,",
                "    pub unsafe_: bool,",
                "    pub extern_: i64,",
                "pub fn include_(",
                "macro_(",
            ],
        ),
    ] {
        let code = fs::read_to_string(dir.path().join(file)).unwrap();
        for expect in expected {
            assert!(code.contains(expect), "{expect}\n{code}");
        }
    }
    // Issue #220: an unnamed type declares the type parameters it uses, and
    // every place that names it hands them on.
    let code = fs::read_to_string(dir.path().join("generic-unnamed/src/main_ts.rs")).unwrap();
    for expect in [
        "pub struct BaseSub<T> {\n    pub t: Option<Box<Base<T>>>,\n}",
        "pub struct PageMeta<T> {\n    pub first: T,\n    pub total: f64,\n}",
        "    pub entries: IndexMap<String, StoreEntriesValue<T>>,",
        "        to: StepGoTo<T>,",
        "    pub state: CellState<T>,",
        "    pub pair: TrioPair<W, K>,",
        "    pub on: Rc<dyn Fn(&HookOnArg<T>) -> HookOnResult>,",
        "pub struct PlainAt {\n    pub line: f64,\n}",
        "    pub last: Option<ShelfLast<T>>,",
        "    pub fn put(&mut self, entry: &PutEntry<T>) -> String {",
    ] {
        assert!(code.contains(expect), "{expect}\n{code}");
    }
    // A const and a type, a function and an interface of one name (issue
    // #144): both come with an import, `import type` brings the type
    // only, and the interface is one struct wherever it is used.
    let out = dir.path().join("const-types/src");
    let main = fs::read_to_string(out.join("main_ts.rs")).unwrap();
    for expect in [
        "use crate::color::{Color, Point, color, flip, point};",
        "use crate::color::{Color as Paint, color as paint};",
        "pub fn shift(p: &crate::color::Point, dx: f64) -> crate::color::Point",
    ] {
        assert!(main.contains(expect), "{expect}\n{main}");
    }
    assert!(!main.contains("pub struct"), "{main}");
    let label = fs::read_to_string(out.join("label.rs")).unwrap();
    for expect in [
        "use crate::color::{Color};\nuse crate::color::{Color as Tint};",
        "pub fn color() -> IndexMap<crate::color::Color, String>",
    ] {
        assert!(label.contains(expect), "{expect}\n{label}");
    }
    // An imported value whose Rust name the module has itself.
    let clash = fs::read_to_string(out.join("clash.rs")).unwrap();
    for expect in [
        "use crate::color::{Color, Point, color as color2, point as point2};",
        "pub fn color() -> IndexMap<crate::color::Color, f64>",
        "pub fn point(p: &crate::color::Point) -> String",
    ] {
        assert!(clash.contains(expect), "{expect}\n{clash}");
    }
    let color = fs::read_to_string(out.join("color.rs")).unwrap();
    assert!(
        color.contains("pub fn point(x: f64, y: f64) -> Point {"),
        "{color}"
    );
    // A quoted field name (issue #147) is the JSON key without quotes.
    assert!(
        color.contains("    #[serde(rename = \"content-type\")]\n    pub content_type: String,"),
        "{color}"
    );
    // Issue #182: a counter and a registry of a class, a counter behind
    // `global`, and patterns with a `$` (a constant, a class attribute, a
    // local, a call) are the rules' own, with their first values.
    let out = dir.path().join("py-small-cli/src");
    let accounts = fs::read_to_string(out.join("accounts.rs")).unwrap();
    for expect in [
        "pub static ACCOUNT_COUNT_STATE: std::cell::RefCell<i64> = std::cell::RefCell::new(1000);",
        "pub static ACCOUNT_OWNERS_STATE: std::cell::RefCell<Vec<String>> = std::cell::RefCell::new(Vec::new());",
        "pub static ACCOUNT_LABEL_STATE: std::cell::RefCell<String> = std::cell::RefCell::new(\"acct \\\"x\\\"\".to_string());",
        "pub static NEXT_CODE_STATE: std::cell::RefCell<i64>",
        "pub struct Account {\n    pub number: i64,\n    pub owner: String,\n    pub balance: i64,\n}",
    ] {
        assert!(accounts.contains(expect), "{expect}\n{accounts}");
    }
    let main = fs::read_to_string(out.join("main_py.rs")).unwrap();
    for expect in [
        "pub static LINE: py::pattern::Pattern = py::pattern::Pattern::translated(\n",
        "[[\\s\\x1c-\\x1f]\\x{0}]*([^\\n\\x{0}]*)(?m:$)\",\n    &[(\"amount\", 2)],\n    true,\n);",
        "pub static NOTES_NOTE: py::pattern::Pattern",
        "pub static RX_LINE_24: py::pattern::Pattern",
        "pub static REGEX_LINE_34: py::pattern::Pattern",
    ] {
        assert!(main.contains(expect), "{expect}\n{main}");
    }
    // Issue #315: names that a package hands on are used from the files that
    // define them, each once, with what their definitions say.
    let out = dir.path().join("reexported-names/src");
    for (file, expected) in [
        (
            "main_py.rs",
            &[
                "use crate::zoo_animal::{Herd, oldest};\nuse crate::zoo_errors::{MissingError, ZooError};\nuse crate::zoo_animal::{Animal};\n",
                "pub fn feed_all(herd: &mut crate::zoo_animal::Herd, names: &[String]) -> i64 {",
                "pub fn birthday(animal: &mut crate::zoo_animal::Animal) {",
                "pub fn checked(herd: &crate::zoo_animal::Herd, name: &str) -> Result<String, Exception> {",
            ][..],
        ),
        (
            "zoo_animal.rs",
            &[
                "pub fn feed(&mut self, name: &str) -> Result<(), Exception> {",
                "pub fn show(&self, name: &str) -> Result<String, Exception> {",
            ],
        ),
    ] {
        let code = fs::read_to_string(out.join(file)).unwrap();
        for expect in expected {
            assert!(code.contains(expect), "{expect}\n{code}");
        }
    }
    // Issue #256: a program that looks for its file and waits. Only the
    // functions that may raise give a `Result`: `getsize`, and `sleep` with
    // a number that may be negative.
    let out = dir.path().join("py-todo/src");
    for (file, expected) in [
        (
            "store.rs",
            &[
                "pub fn load(path: &str) -> Result<Vec<IndexMap<String, String>>, Exception> {",
                "pub fn backup_name(path: &str) -> String {",
                "pub fn size(path: &str) -> Result<i64, Exception> {",
            ][..],
        ),
        (
            "main_py.rs",
            &[
                "pub fn wait(ticks: i64) {",
                "pub fn pause(seconds: f64) -> Result<(), Exception> {",
            ],
        ),
        ("py/ospath.rs", &["pub fn exists(path: &str) -> bool {"]),
        ("py/time.rs", &["pub fn sleep("]),
    ] {
        let code = fs::read_to_string(out.join(file)).unwrap();
        for expect in expected {
            assert!(code.contains(expect), "{expect}\n{code}");
        }
    }
    // Dictionaries by an index signature or a named `Record`, and types
    // declared in functions (issues #148, #149).
    let out = dir.path().join("index-types/src");
    let tally = fs::read_to_string(out.join("tally.rs")).unwrap();
    for expect in [
        "pub type Counts = IndexMap<String, f64>;",
        "pub type ByKind = IndexMap<Kind, f64>;",
        "pub type Lines = IndexMap<String, Vec<f64>>;",
        "pub type Table<T> = IndexMap<String, T>;",
        "pub type Compare = Rc<dyn Fn(&str, &str) -> f64>;",
        "pub type Marks = IndexMap<String, String>;",
        "pub fn tally(words: &[String]) -> Counts {",
        "pub fn rows(counts: &IndexMap<String, f64>, by: &Compare) -> Vec<Row> {",
        // Types that hold themselves are a struct around their type.
        "pub struct Tree(pub IndexMap<String, Tree>);",
        "pub struct Dir(pub IndexMap<String, Entries>);",
        "pub struct Entries(pub Vec<Dir>);",
        "pub struct Next(pub Rc<dyn Fn(&Ctx, &Next) -> String>);",
        "pub struct Ctx {\n    pub path: String,\n    pub next: Option<Next>,\n}",
        "pub fn leaves(tree: &Tree) -> f64 {",
        // `host?: never` is a field nothing fills in.
        "pub struct Url {\n    pub url: String,\n    #[serde(skip_serializing_if = \"Option::is_none\")]\n    pub host: Option<()>,\n}",
        "pub fn show(url: &Url) -> String {",
    ] {
        assert!(tally.contains(expect), "{expect}\n{tally}");
    }
    // A function with a type parameter of its own is no Rust type.
    assert!(!tally.contains("Same"), "{tally}");
    let main = fs::read_to_string(out.join("main_ts.rs")).unwrap();
    for expect in [
        // The key of a `{ [id: number]: string }` is a property name.
        "pub fn names() -> IndexMap<String, String> {",
        "pub fn named(id: f64, fallback: &crate::tally::Table<String>) -> String {",
        "pub struct LongestRow {\n    pub word: String,\n    pub size: f64,\n}",
        "pub fn longest(words: &[String]) -> Longest {",
        "pub struct Boxed {\n    pub v: f64,\n    pub all: Vec<f64>,\n    pub name: String,\n}",
    ] {
        assert!(main.contains(expect), "{expect}\n{main}");
    }
    // `let` and destructuring at the top of a module, and first values
    // computed at their place (issue #155).
    let out = dir.path().join("top-level-names/src");
    let main = fs::read_to_string(out.join("main.rs")).unwrap();
    assert!(
        main.contains("    main_ts::x();\n    main_ts::module_init();\n    main_ts::before();\n    main_ts::seen();\n    main_ts::module_init_2();\n    main_ts::after();\n    main_ts::module_init_3();\n    js::exit("),
        "{main}"
    );
    let main = fs::read_to_string(out.join("main_ts.rs")).unwrap();
    for expect in [
        "use crate::counter::{TOTAL_STATE, count, total};",
        "pub static NEXT_ID_STATE: std::cell::RefCell<f64> = std::cell::RefCell::new(next_id());",
        "pub fn next_id() -> f64 {\n    1.0\n}",
        "pub const INDENT: &str = \"  \";",
        "pub static UNSET_STATE: std::cell::RefCell<Option<String>>",
        "pub fn second() -> Option<String> {\n    FIRST_SECOND_VALUES.with(|cell| cell.get_or_init(init_values_of_first_second).1.clone())\n}",
        "pub fn init_values_of_first_second() -> (String, Option<String>) {",
        "pub static LOW_STATE: std::cell::RefCell<f64> = std::cell::RefCell::new(low());",
        "pub fn rest() -> Rest {",
        "pub fn seen() -> f64 {\n    SEEN_CELL.with(|cell| cell.get_or_init(init_value_of_seen).clone())\n}",
    ] {
        assert!(main.contains(expect), "{expect}\n{main}");
    }
    assert!(!main.contains("fn floor"), "{main}");
    let order = fs::read_to_string(out.join("order.rs")).unwrap();
    for expect in [
        "pub static DECK_STATE: std::cell::RefCell<Vec<f64>> = std::cell::RefCell::new(deck());",
        "pub fn swap(xs: &mut Vec<f64>, i: f64, j: f64) {",
        "pub fn init_value_of_code() -> f64 {",
    ] {
        assert!(order.contains(expect), "{expect}\n{order}");
    }
    // A function made by a call that prints, or that keeps something
    // between its calls, is made once (issue #239).
    let out = dir.path().join("made-functions/src");
    let main = fs::read_to_string(out.join("main.rs")).unwrap();
    assert!(
        main.contains("    counter::shared();\n    main_ts::SAY_CELL.with(|_| ());\n    main_ts::module_init();\n    main_ts::FIB_CELL.with(|_| ());\n    main_ts::next();\n    main_ts::ticks();\n    main_ts::CHECK_CELL.with(|_| ());\n    main_ts::module_init_2();\n"),
        "{main}"
    );
    let main = fs::read_to_string(out.join("main_ts.rs")).unwrap();
    for expect in [
        "pub static FIB_CELL: Rc<dyn Fn(f64) -> f64> = init_value_of_fib();",
        "pub fn fib(n: f64) -> f64 {\n    FIB_CELL.with(|made| made.clone())(n)\n}",
        "pub fn init_value_of_fib() -> Rc<dyn Fn(f64) -> f64> {",
        "pub fn say(text: &str) {\n    SAY_CELL.with(|made| made.clone())(text)\n}",
        // One that throws, with a name Rust reserves.
        "pub fn check(r#type: &str, sizes: &[f64]) -> Result<String, Exception> {\n    CHECK_CELL.with(|made| made.clone())(r#type, sizes)\n}",
        // Through an alias of its type it is a value.
        "pub fn next() -> crate::counter::Step {\n    NEXT_CELL.with(|cell| cell.get_or_init(init_value_of_next).clone())\n}",
        "pub fn ticks() -> Clock {\n    TICKS_CELL.with(",
        // Nothing is kept here: the function as ever.
        "pub fn add_two(n: f64) -> f64 {\n    todo!()\n}",
    ] {
        assert!(main.contains(expect), "{expect}\n{main}");
    }
    assert!(!main.contains("ADD_TWO"), "{main}");
    // A type parameter no field uses has a field of its own, which the
    // constructors the rules write set.
    let code = fs::read_to_string(dir.path().join("unused-params/src/main_ts.rs")).unwrap();
    for expect in [
        "pub struct Event<T> {\n    pub name: String,\n    pub size: f64,\n    #[serde(skip)]\n    pub unused_params: std::marker::PhantomData<T>,\n}",
        "            count: 0.0,\n            unused_params: std::marker::PhantomData,\n",
        "pub struct Stack<T> {\n    pub items: Vec<T>,\n}",
    ] {
        assert!(code.contains(expect), "{expect}\n{code}");
    }
    let code = fs::read_to_string(dir.path().join("unused-params-py/src/main_py.rs")).unwrap();
    for expect in [
        "            size: size.unwrap_or_else(|| 1),\n            unused_params: std::marker::PhantomData,\n",
        "    pub unused_params: std::marker::PhantomData<(K, T)>,\n",
    ] {
        assert!(code.contains(expect), "{expect}\n{code}");
    }
    // Issue #226: an error class with type parameters and the class that
    // extends it are not written (`src/thrown.rs` named the first without
    // its argument, E0107), nor is a function type with type parameters of
    // its own; the plain error class is the only variant.
    let thrown = fs::read_to_string(dir.path().join("generic-errors/src/thrown.rs")).unwrap();
    assert!(
        thrown.contains(
            "pub enum Exception {\n    Plain(crate::main_ts::Plain),\n    /// A runtime error"
        ),
        "{thrown}"
    );
    let code = fs::read_to_string(dir.path().join("generic-errors/src/main_ts.rs")).unwrap();
    assert!(code.contains("pub struct Plain {"), "{code}");
    for gone in [
        "Failure",
        "struct Sub",
        "Pick1",
        "struct Ops",
        "struct Report",
    ] {
        assert!(!code.contains(gone), "{gone}\n{code}");
    }
    // Issue #150: a type that names a refused one is refused with it, and a
    // refused one leaves no unnamed struct behind.
    let holder = |rel: &str| fs::read_to_string(dir.path().join(rel)).unwrap();
    let code = holder("refused-holder/src/main_ts.rs");
    assert!(code.contains("pub struct CardScore {"), "{code}");
    for gone in ["struct Team", "struct Player", "struct Bad"] {
        assert!(!code.contains(gone), "{gone}\n{code}");
    }
    let report = holder("refused-holder/rustport-report.json");
    assert!(
        report.contains("main.ts: Player: 필드 team: 필드 budget: bigint"),
        "{report}"
    );
    let code = holder("refused-holder-py/src/main_py.rs");
    assert!(code.contains("pub struct Card {"), "{code}");
    for gone in ["struct Team", "struct Player"] {
        assert!(!code.contains(gone), "{gone}\n{code}");
    }
    // A class of a `NamedTuple(...)` call has its fields and the
    // constructor the rules write; one whose fields nothing types and one
    // of a base nothing knows are left out.
    let bases = fs::read_to_string(dir.path().join("tuple-bases/src/main_py.rs")).unwrap();
    for expect in [
        "pub struct Item {\n    pub name: String,\n    pub price: f64,\n    pub count: i64,\n}",
        "    pub fn new(name: String, price: f64, count: i64) -> Self {",
        "    pub fn cost(&self) -> f64 {",
        "pub fn bill(items: &[Item]) -> f64 {",
    ] {
        assert!(bases.contains(expect), "{expect}\n{bases}");
    }
    for class in ["Point", "Other"] {
        assert!(!bases.contains(&format!("pub struct {class}")), "{bases}");
    }
    // Classes that hold themselves (issues #154 and #161): the `Box`, and
    // the bound where a type parameter is a key.
    let nodes = fs::read_to_string(dir.path().join("python-nodes/src/main_py.rs")).unwrap();
    for expect in [
        "pub struct Node<T> {\n    pub data: T,\n    pub next: Option<Box<Node<T>>>,\n}",
        "    pub top: Option<Node<T>>,",
        "pub struct Link {\n    pub name: String,\n    pub next: Option<Box<Link>>,\n}",
        "pub struct Scope<K: Eq + std::hash::Hash, V> {\n    pub values: IndexMap<K, V>,\n    pub outer: Option<Box<Scope<K, V>>>,\n}",
    ] {
        assert!(nodes.contains(expect), "{expect}\n{nodes}");
    }
    // Issue #161: Python's type variables are type parameters (hashed where
    // the class uses one as a key, itself or through a class it holds), an
    // `OrderedDict` is an `IndexMap`, and `float("-inf")` raises nothing.
    let kinds = fs::read_to_string(dir.path().join("python-generics/src/kinds.rs")).unwrap();
    let code = fs::read_to_string(dir.path().join("python-generics/src/main_py.rs")).unwrap();
    for (file, expect) in [
        (
            &kinds,
            "pub struct Pair<K, V> {\n    pub key: K,\n    pub value: V,\n}",
        ),
        (
            &kinds,
            "impl<K: Clone + PartialEq + std::fmt::Debug, V: Clone + PartialEq + std::fmt::Debug> Pair<K, V> {",
        ),
        (&kinds, "    pub fn swap(&self, value: &V) -> Pair<K, V> {"),
        (&code, "use crate::kinds::{Pair, Total};"),
        (&code, "    pub fn push(&mut self, item: &T) {"),
        (&code, "    pub fn pop(&mut self) -> Option<T> {"),
        (
            &code,
            "pub struct Cache<K: Eq + std::hash::Hash, V> {\n    pub capacity: i64,\n    pub data: IndexMap<K, V>,\n}",
        ),
        (
            &code,
            "impl<K: Clone + Eq + std::hash::Hash + std::fmt::Debug, V: Clone + PartialEq + std::fmt::Debug> Cache<K, V> {",
        ),
        (&code, "    pub fn get(&mut self, key: &K) -> Option<V> {"),
        (
            &code,
            "pub struct Shelf<K: Eq + std::hash::Hash> {\n    pub cache: Cache<K, i64>,\n}",
        ),
        (&code, "impl Stats {\n\n    pub fn new() -> Self {"),
        (
            &code,
            "pub fn oldest(order: &mut IndexMap<String, i64>) -> String {",
        ),
        (&code, "pub fn farthest() -> f64 {"),
    ] {
        assert!(file.contains(expect), "{expect}\n{file}");
    }
    // No type variable is left as a function that gives a value.
    for name in ["k", "v", "n", "t"] {
        let slot = format!("pub fn {name}(");
        assert!(!kinds.contains(&slot) && !code.contains(&slot), "{slot}");
    }
    // Values from `process` and `node:fs` have types (issue #159).
    let code = fs::read_to_string(dir.path().join("node-values/src/main_ts.rs")).unwrap();
    for expect in [
        "pub fn args() -> Vec<String> {",
        "pub fn command() -> Option<String> {",
        "pub fn init_values_of_path_others() -> (String, Vec<String>) {",
        "pub fn init_value_of_lines() -> Vec<String> {",
        "pub fn init_value_of_there() -> bool {",
        "pub fn log(line: &str) -> Result<(), Exception> {",
        "pub fn say(line: &str) -> bool {",
        "pub fn option(at: f64) -> Option<String> {",
        "pub fn fail(message: &str) {",
    ] {
        assert!(code.contains(expect), "{expect}\n{code}");
    }
    // Getters, setters, static fields, methods that return `this` and the
    // names of error classes (issue #156).
    let out = dir.path().join("class-members/src");
    let shelf = fs::read_to_string(out.join("shelf.rs")).unwrap();
    for expect in [
        "use crate::id::{ID_MADE_STATE, ID_NEXT_STATE, ID_PREFIX, Id, id_label, id_made, id_next};",
        // No getter is a field: JSON.stringify prints none.
        "pub struct Shelf {\n    #[serde(rename = \"_items\")]\n    pub items: Vec<f64>,\n    #[serde(skip)]\n    pub reads: f64,\n    pub id: crate::id::Id,\n}",
        "pub static SHELF_OPEN_STATE: std::cell::RefCell<f64> = std::cell::RefCell::new(shelf_open());",
        "pub static SHELF_LAST_STATE: std::cell::RefCell<Option<String>>",
        "pub fn open() -> f64 {",
        "pub fn size(&self) -> f64 {",
        "pub fn first(&mut self) -> Result<f64, Exception> {",
        "pub fn set_first(&mut self, v: f64) {",
        "pub fn set_limit2(&mut self, n: f64) {",
        "pub fn set_limit(&mut self, n: f64) -> &mut Shelf {",
        "pub fn add(&mut self, v: f64) -> &mut Shelf {",
        "pub fn say(&mut self, text: &str) -> &mut Shelf {",
        "pub fn take(&mut self, n: f64) -> Result<&mut Shelf, Exception> {",
        "pub fn copy(&self) -> Shelf {",
        "pub fn put(&mut self, v: &T) -> &mut Pile<T> {",
        "pub fn size_of(shelf: &Shelf) -> f64 {",
        "pub fn first_of(shelf: &mut Shelf) -> Result<f64, Exception> {",
        "pub fn chain(shelf: &mut Shelf) {",
    ] {
        assert!(shelf.contains(expect), "{expect}\n{shelf}");
    }
    let id = fs::read_to_string(out.join("id.rs")).unwrap();
    for expect in [
        "pub static ID_NEXT_STATE: std::cell::RefCell<f64> = std::cell::RefCell::new(id_next());",
        "/// TypeScript `Id.PREFIX`.\npub const ID_PREFIX: &str = \"id-\";",
        "pub static ID_MADE_STATE: std::cell::RefCell<Vec<String>>",
        "pub static ID_LAST_STATE: std::cell::RefCell<String>",
        "pub fn id_label(n: f64) -> String {",
        "pub fn peek() -> String {",
    ] {
        assert!(id.contains(expect), "{expect}\n{id}");
    }
    let errors = fs::read_to_string(out.join("errors.rs")).unwrap();
    for expect in [
        "        NotFound {\n            message: message.to_string(),\n            name: \"NotFound\".to_string(),\n",
        "        Gone {\n            message: message.to_string(),\n            name: \"NotFound\".to_string(),\n",
        "        Plain {\n            name: \"Error\".to_string(),\n",
    ] {
        assert!(errors.contains(expect), "{expect}\n{errors}");
    }
    // An error class has the fields of those above it, and their constructor
    // when it has none of its own (issue #388). What the rules cannot make
    // alike in every class is the model's: `kind`, and a type without a name.
    let out = dir.path().join("error-subclasses/src");
    let code = fs::read_to_string(out.join("main_ts.rs")).unwrap();
    for expect in [
        "pub struct Missing {\n    pub name: String,\n    pub message: String,\n    pub code: f64,\n    pub hint: Option<String>,\n}",
        "        Late {\n            name: \"Error\".to_string(),\n            message: message.to_string(),\n            code: 7.0,\n            hint: None,\n            days: 3.0,\n",
        "pub struct Gone {\n    pub name: String,\n    pub message: String,\n    pub status: f64,\n",
        "    pub fn new(message: &str, status: f64, path: Option<&str>) -> Self {\n        let base = NotFound::new(message, status, path);\n        NoPage {\n            name: base.name,\n            message: base.message,\n            status: base.status,\n            path: base.path,\n            tags: base.tags,\n            reason: \"no page\".to_string(),\n",
        "        let base = crate::errors::Named::new(message);\n        Renamed {\n            name: \"Renamed\".to_string(),\n            message: base.message,\n",
        "        let base = crate::errors::Checked::new(limit)?;\n        Ok(Below {\n            name: base.name,\n            message: base.message,\n            limit: base.limit,\n",
        "impl Typed {\n\n    pub fn new(message: &str) -> Self {\n        todo!()\n",
        "impl BadToken {\n\n    pub fn new(message: &str, at: &ConstructorAt) -> Self {\n        todo!()\n",
    ] {
        assert!(code.contains(expect), "{expect}\n{code}");
    }
    let out = dir.path().join("error-subclasses-py/src");
    let code = fs::read_to_string(out.join("main_py.rs")).unwrap();
    for expect in [
        "        let base = NotFound::new(message, code);\n        NoPage {\n            message: base.message,\n            code: base.code,\n",
        "pub struct Calls {\n    pub message: String,\n    pub code: i64,\n    pub path: String,\n}",
        "pub struct Leaves {\n    pub message: String,\n    pub path: String,\n}",
        "        Loud {\n            message: message.to_string(),\n            level: 2,\n",
        "impl Missing {\n\n    pub fn new(message: &str) -> Self {\n        todo!()\n",
        "impl Same {\n\n    pub fn new(code: i64) -> Self {\n        todo!()\n",
    ] {
        assert!(code.contains(expect), "{expect}\n{code}");
    }
    // A class attribute that a method gives the object as well is a constant
    // of the class and a field of the object (issue #398).
    let out = dir.path().join("own-values-py/src");
    let code = fs::read_to_string(out.join("main_py.rs")).unwrap();
    for expect in [
        "pub struct Worse {\n    pub status_code: i64,\n    pub detail: Option<String>,\n    pub retry: bool,\n    pub message: String,\n}",
        "pub struct Teapot {\n    pub status_code: Option<i64>,\n",
        "    pub const STATUS_CODE: Option<i64> = None;\n",
        "    pub r#fn: i64,\n    #[serde(rename = \"__step\")]\n    pub step: i64,\n}",
        "    pub const FN: i64 = 1;\n",
        "    pub const KIND: &'static str = \"meter\";\n",
    ] {
        assert!(code.contains(expect), "{expect}\n{code}");
    }
    // An interface that stands for objects of classes is a trait, and a
    // parameter property a field (issue #157).
    let out = dir.path().join("class-interfaces/src");
    let sink = fs::read_to_string(out.join("sink.rs")).unwrap();
    for expect in [
        "pub trait Sink {\n    fn name(&self) -> String;\n    fn lines(&self) -> &Vec<String>;\n    fn lines_mut(&mut self) -> &mut Vec<String>;\n    fn write(&mut self, line: &str, level: Option<f64>) -> Result<(), Exception>;\n    fn flush(&mut self) -> f64;\n}",
        "impl Sink for Memory {\n    fn name(&self) -> String {\n        self.name.clone()\n    }",
        "    fn lines_mut(&mut self) -> &mut Vec<String> {\n        &mut self.lines\n    }",
        "    fn write(&mut self, line: &str, level: Option<f64>) -> Result<(), Exception> {\n        Memory::write(self, line);\n        Ok(())\n    }",
        "impl Sink for Strict {\n    fn name(&self) -> String {\n        Strict::name(self)\n    }",
        "        Strict::write(self, line, level)\n",
        "    pub fn write(&mut self, line: &str) {",
        "pub struct Memory {\n    pub name: String,\n    pub lines: Vec<String>,\n}",
    ] {
        assert!(sink.contains(expect), "{expect}\n{sink}");
    }
    let logger = fs::read_to_string(out.join("logger.rs")).unwrap();
    for expect in [
        "    pub sink: Rc<std::cell::RefCell<dyn crate::sink::Sink>>,\n    pub prefix: String,\n    pub count: f64,",
        "pub fn new(sink: Rc<std::cell::RefCell<dyn crate::sink::Sink>>, prefix: &str) -> Self {",
        "pub fn log(&mut self, text: &str) -> Result<(), Exception> {",
        "pub fn both(sink: Rc<std::cell::RefCell<dyn crate::sink::Sink>>, logger: &mut Logger) -> Result<f64, Exception> {",
        "pub fn report(sink: &dyn crate::sink::Sink) -> String {",
        "pub fn fill(sink: &mut dyn crate::sink::Sink, n: f64) -> Result<(), Exception> {",
    ] {
        assert!(logger.contains(expect), "{expect}\n{logger}");
    }
    // A function its methods take has one form in all of them (issue #158).
    let events = fs::read_to_string(out.join("events.rs")).unwrap();
    for expect in [
        "    fn on(&mut self, run: Rc<dyn Fn(f64) -> Result<(), Exception>>) -> Result<(), Exception>;\n",
        "    pub fn on(&mut self, run: Rc<dyn Fn(f64) -> Result<(), Exception>>) {",
        "    pub fn on(&self, run: Rc<dyn Fn(f64) -> Result<(), Exception>>) -> Result<(), Exception> {",
    ] {
        assert!(events.contains(expect), "{expect}\n{events}");
    }
    let shapes = fs::read_to_string(out.join("shapes.rs")).unwrap();
    for expect in [
        "    fn kind(&self) -> String;\n    fn corners(&self) -> &Vec<f64>;\n    fn area(&self) -> f64;\n    fn name(&self) -> String;\n}",
        "pub fn shapes() -> Vec<Rc<dyn Shape>> {\n    SHAPES_CELL.with(",
        "pub fn largest(all: &[Rc<dyn Shape>]) -> Option<Rc<dyn Shape>> {",
    ] {
        assert!(shapes.contains(expect), "{expect}\n{shapes}");
    }
    let props = fs::read_to_string(out.join("props.rs")).unwrap();
    for expect in [
        "    pub id: f64,\n    pub label: String,\n    #[serde(skip_serializing_if = \"Option::is_none\")]\n    pub note: Option<String>,\n    pub tags: Vec<String>,\n    pub count: f64,\n    pub twice: f64,\n}",
        "pub struct Failure {\n    pub name: String,\n    pub message: String,\n    pub code: f64,\n}",
        "pub struct Refused {\n    pub name: String,\n    pub message: String,\n    pub retry: bool,\n}",
    ] {
        assert!(props.contains(expect), "{expect}\n{props}");
    }
    // Constants that functions change live in thread-locals; a
    // TypeScript-private field is printed by JSON.stringify, a #field not.
    let code = fs::read_to_string(dir.path().join("shared-state/src/main_ts.rs")).unwrap();
    for expect in [
        "pub static SEEN_STATE: std::cell::RefCell<IndexSet<String>> = std::cell::RefCell::new(seen());",
        "pub static TOTALS_STATE: std::cell::RefCell<IndexMap<String, f64>>",
        "    pub count: f64,",
        "    #[serde(skip)]\n    pub secret: String,",
    ] {
        assert!(code.contains(expect), "{expect}\n{code}");
    }
    assert!(!code.contains("#[serde(skip)]\n    pub count"), "{code}");
    // `stats.bump()`: `bump` changes `this`.
    assert!(
        code.contains("pub static STATS_STATE: std::cell::RefCell<Stats>"),
        "{code}"
    );
    // Issue #160, C: an enum named by its typedef types what uses it, in
    // both files; tables of string literals that are only read are
    // constants, the changed ones stay the model's, each with a note.
    let out = dir.path().join("c-tables");
    let names = fs::read_to_string(out.join("src/names.rs")).unwrap();
    let main = fs::read_to_string(out.join("src/main_c.rs")).unwrap();
    for (code, expect) in [
        (&names, "pub enum Level {\n    /// C `LOW`.\n    Low = 0,"),
        (&names, "pub type Paint = Color;"),
        (&names, "pub fn parse_level(mut text: &[u8]) -> Level {"),
        (&names, "pub fn show_paint(mut p: Paint) {"),
        (&main, "fn next(mut l: Level) -> Level {"),
        // `option` and `vec` do not hide Rust's (PR #174 review).
        (&main, "fn area(mut v: Vec2, mut o: Option2) -> i32 {"),
        (
            &main,
            "pub fn main(mut argc: i32, mut argv: &[Vec<u8>]) -> i32 {",
        ),
        (
            &names,
            "pub const LEVELS: &[&[u8]] = &[\n    b\"low\",\n    b\"mid\",\n    b\"high\",\n];",
        ),
        (&main, "LEVELS, "),
        (
            &main,
            "pub const WORDS: &[Option<&[u8]>] = &[\n    Some(b\"alpha\"),\n    Some(b\"\\\"b\\\"\\n\"),\n    Some(b\"\\xed\\x95\\x9c\\xea\\xb8\\x80\"),\n    None,\n];",
        ),
        (
            &main,
            "pub const GRID: &[[u8; 4]] = &[\n    *b\"ab\\x00\\x00\",\n    *b\"wxyz\",\n    *b\"\\x00\\x00\\x00\\x00\",\n];",
        ),
        (&main, "pub const MARKS: &[[u8; 3]] = &["),
        (&main, "pub const STEPS: &[&[u8]] = &["),
        // Rows that change have a type of their own (issue #181).
        (
            &main,
            "pub static BUF_STATE: std::cell::RefCell<[[u8; 4]; 2]>",
        ),
    ] {
        assert!(code.contains(expect), "{expect}\n{code}");
    }
    let report: serde_json::Value =
        serde_json::from_slice(&fs::read(out.join("rustport-report.json")).unwrap()).unwrap();
    let notes: Vec<&str> = report["notes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|n| n.as_str().unwrap())
        .collect();
    let left = [
        ("main.c: 전역 변수 SWAP의", "바꿀 수 있는 포인터로"),
        ("main.c: 전역 변수 ORDER의", "바꿀 수 있는 포인터로"),
        ("main.c: 전역 변수 AGAIN의", "바꿀 수 있는 포인터로"),
        ("main.c: 전역 변수 MIXED의", "문자열 리터럴과 NULL로만"),
        ("main.c: 전역 변수 CUT의", "문자열 안에 NUL이나"),
        ("main.c: show의 시그니처를", "포인터의 포인터"),
        (
            "main.c: word의 시그니처를",
            "포인터(const char *)를 돌려주는",
        ),
        ("names.c: 전역 변수 UNITS의", "바꿀 수 있는 포인터로"),
    ];
    for (start, why) in left {
        assert!(
            notes
                .iter()
                .any(|n| n.starts_with(start) && n.contains(why)),
            "{start} {why}\n{notes:#?}"
        );
    }
    assert_eq!(report["signature_by_model"], left.len(), "{notes:#?}");
    // Issue #181, C: enum constants, types of one name in two files, an
    // enum used as bits, tables of numbers and structs, changed globals of
    // both files, and function pointers.
    let out = dir.path().join("c-globals");
    let shop = fs::read_to_string(out.join("src/shop.rs")).unwrap();
    let main = fs::read_to_string(out.join("src/main_c.rs")).unwrap();
    for (code, expect) in [
        (&shop, "pub const MAX_ITEMS: u32 = 6;"),
        (&shop, "pub const HALF: u32 = 3;"),
        (&shop, "pub const TOP_BIT: u32 = 2147483648;"),
        (&shop, "pub type Marks = u32;"),
        (&shop, "pub const PAID: i32 = 2;"),
        (&shop, "    pub state: Marks,\n    pub shelf: Shelf,\n}"),
        (
            &shop,
            "pub type ItemOrder = Option<fn(&Item, &Item) -> i32>;",
        ),
        (&shop, "pub fn list(mut order: ItemOrder) {"),
        (&shop, "    Empty = 0,"),
        (&shop, "fn cost(mut e: Entry) -> f64 {"),
        (
            &shop,
            "pub static NSOLD_STATE: std::cell::RefCell<i32> = std::cell::RefCell::new(NSOLD());",
        ),
        (&shop, "pub fn NSOLD() -> i32 {\n    0\n}"),
        (
            &shop,
            "pub static SOLD_STATE: std::cell::RefCell<[Item; 6]>",
        ),
        (
            &shop,
            "pub fn LAST() -> Entry {\n    Entry { id: -1, cost: 0.5 }\n}",
        ),
        (&shop, "pub fn NOW() -> Status {\n    Status::Empty\n}"),
        (&shop, "pub fn RATE() -> f32 {\n    0.1\n}"),
        (&main, "NSOLD_STATE"),
        (&main, "TAKINGS_STATE"),
        (&main, "TOP_BIT"),
        (&main, "pub type Status = u32;"),
        (&main, "pub const TOP: i32 = 2;"),
        (&main, "fn height(mut p: Point) -> f64 {"),
        (
            &main,
            "pub const DAYS: &[i32] = &[\n    31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31,\n];",
        ),
        (
            &main,
            "    Item { name: *b\"chair\\x00\\x00\\x00\", price: 90, state: 0, shelf: Shelf::Front },\n",
        ),
        (
            &main,
            "    Item { name: *b\"desk\\x00\\x00\\x00\\x00\", price: 199, state: 0, shelf: Shelf::Front },\n",
        ),
        (
            &main,
            "pub const STEPS: &[[f64; 3]] = &[\n    [0.5, 1.0, 0.0],\n    [0.001, 0.0, 0.0],\n];",
        ),
        (
            &main,
            "pub const NONE: Item = Item { name: [0; 8], price: 0, state: 0, shelf: Shelf::Front };",
        ),
        (&main, "pub const WIDTH: i32 = 8;"),
        (&main, "pub const MARK: u8 = 233;"),
        (
            &main,
            "pub fn GRID() -> [[i32; 3]; 2] {\n    [[1, 2, 3], [4, 0, 0]]\n}",
        ),
        (&main, "pub fn EARLY() -> i32 {\n    3\n}"),
        (
            &main,
            "pub static CURRENT_STATE: std::cell::RefCell<ItemOrder>",
        ),
        (&main, "pub fn SIZES() -> [usize; 2] {\n    todo!()\n}"),
        (
            &main,
            "fn apply(mut op: fn(i32, i32) -> i32, mut a: i32, mut b: i32) -> i32 {",
        ),
    ] {
        assert!(code.contains(expect), "{expect}\n{code}");
    }
    let report: serde_json::Value =
        serde_json::from_slice(&fs::read(out.join("rustport-report.json")).unwrap()).unwrap();
    let notes = report["notes"].to_string();
    for (name, why) in [
        ("전역 변수 pool의", "64KiB가 넘어"),
        ("fold의 시그니처를", "타입이 같은 함수 sum의 매개변수가"),
        ("twice의 시그니처를", "길이 매개변수가 뒤따르지 않습니다"),
        ("count의 시그니처를", "모델이 정하는 타입 Entry"),
    ] {
        assert!(
            notes.contains(name) && notes.contains(why),
            "{name} {why}\n{notes}"
        );
    }
    // Changes through a project method called from two functions, one
    // level inside, through a function that changes its parameter, and
    // through other names (a `for ... of` variable, `forEach` and
    // `filter(...).forEach` callbacks, a local set from `find`, a
    // parameter passed on, `Object.assign` on a parameter, an import alias
    // and a namespace import); a constant that is only read stays a plain
    // function, also when read through other names.
    let code = fs::read_to_string(dir.path().join("shared-registry/src/main_ts.rs")).unwrap();
    let data = fs::read_to_string(dir.path().join("shared-registry/src/data.rs")).unwrap();
    for (state, file) in [
        ("REGISTRY_STATE", &code),
        ("STATE_STATE", &code),
        ("ROOMS_STATE", &code),
        ("SEEN_STATE", &code),
        ("FLOORS_STATE", &code),
        ("DESKS_STATE", &code),
        ("HALLS_STATE", &code),
        ("TABLES_STATE", &code),
        ("TAGS_STATE", &code),
        ("NOTES_STATE", &data),
        ("TALLY_STATE", &data),
        ("CONFIG_STATE", &data),
    ] {
        assert!(
            file.contains(&format!("pub static {state}: std::cell::RefCell<")),
            "{state}\n{file}"
        );
    }
    for state in [
        "LIMITS_STATE",
        "LABELS_STATE",
        "LEVELS_STATE",
        "ORDER_STATE",
    ] {
        assert!(!code.contains(state) && !data.contains(state), "{state}");
    }
    // Passing `this.names` to a function (declared after the class) that
    // changes its parameter.
    assert!(code.contains("pub fn reset(&mut self)"), "{code}");
    assert!(code.contains("pub fn limits() -> "), "{code}");
    // The other module imports the state with the constant.
    assert!(
        code.contains("CONFIG_STATE") && code.contains("NOTES_STATE"),
        "{code}"
    );
    // A changed constant without a Rust type: the thread-local follows the
    // return type of the function the model writes (here the placeholder).
    assert!(
        code.contains(
            "pub static MARKS_STATE: std::cell::RefCell<()> = std::cell::RefCell::new(marks());"
        ),
        "{code}"
    );
    // A function called `process` is `process_`, imported as is and under
    // an alias.
    let lines = fs::read_to_string(dir.path().join("prelude-names/src/lines.rs")).unwrap();
    assert!(
        lines.contains("pub fn process_(line: &str) -> String"),
        "{lines}"
    );
    let main = fs::read_to_string(dir.path().join("prelude-names/src/main_ts.rs")).unwrap();
    assert!(
        main.contains("use crate::lines::{process_ as tidy, process_all};"),
        "{main}"
    );
    // A generic function the model types, imported by another module: a
    // placeholder keeps the skeleton's import resolving.
    let util = fs::read_to_string(dir.path().join("generic-import/src/util.rs")).unwrap();
    assert!(
        util.contains("pub fn first_of() {\n    todo!()\n}"),
        "{util}"
    );
    let main = fs::read_to_string(dir.path().join("generic-import/src/main_ts.rs")).unwrap();
    assert!(main.contains("first_of"), "{main}");
    // Stored callbacks (issue #158): a parameter that outlives the call is
    // an `Rc`, one that is only called stays borrowed, and a function type
    // takes and returns what the functions of that type do.
    let code = fs::read_to_string(dir.path().join("stored-callbacks/src/main_ts.rs")).unwrap();
    for expect in [
        "pub type Command = Rc<dyn Fn(&mut Store, &[String]) -> Result<String, Exception>>;",
        "pub fn register(name: &str, run: Rc<dyn Fn(&mut Store, &[String]) -> Result<String, Exception>>) {",
        "pub fn dispatch(store: &mut Store, line: &str) -> Result<String, Exception> {",
        "    pub fn on(&mut self, name: &str, handler: Rc<dyn Fn(f64)>) {",
        "pub fn compose(f: Rc<dyn Fn(f64) -> f64>, g: Rc<dyn Fn(f64) -> f64>) -> Rc<dyn Fn(f64) -> f64> {",
        "pub fn thrice(f: Rc<dyn Fn(f64) -> f64>) -> Rc<dyn Fn(f64) -> f64> {",
        "pub fn count(list: &[f64], keep: &dyn Fn(f64) -> bool) -> f64 {",
    ] {
        assert!(code.contains(expect), "{expect}\n{code}");
    }
    let code = fs::read_to_string(dir.path().join("stored-callbacks-py/src/main_py.rs")).unwrap();
    for expect in [
        "pub fn commands() -> IndexMap<String, Rc<dyn Fn(&mut Store, &[String]) -> Result<String, Exception>>> {",
        "pub fn register(name: &str, run: Rc<dyn Fn(&mut Store, &[String]) -> Result<String, Exception>>) {",
        "    pub handlers: IndexMap<String, Vec<Rc<dyn Fn(i64)>>>,\n    pub any: Option<Rc<dyn Fn(&str)>>,",
        "    pub fn on(&mut self, name: &str, handler: Rc<dyn Fn(i64)>) {",
        "    pub fn new(times: i64, work: Rc<dyn Fn(i64) -> bool>, on_fail: Option<Rc<dyn Fn(i64)>>) -> Self {",
        "pub fn compose(f: Rc<dyn Fn(i64) -> i64>, g: Rc<dyn Fn(i64) -> i64>) -> Rc<dyn Fn(i64) -> i64> {",
        "pub fn count(items: &[i64], keep: &dyn Fn(i64) -> bool) -> i64 {",
    ] {
        assert!(code.contains(expect), "{expect}\n{code}");
    }
    // Unions told apart by a boolean or a number, and type parameters that
    // are keys (issue #162).
    let code = fs::read_to_string(dir.path().join("literal-tags/src/main_ts.rs")).unwrap();
    for expect in [
        "pub enum Result2<T> {\n    True {\n        value: T,\n    },\n    False {\n        reason: String,\n    },\n}",
        "    pub fn ok(&self) -> bool {\n",
        "pub enum Reply {\n    V200 {\n        body: String,\n    },\n    V301 {\n        to: String,\n    },\n    V302 {\n        to: String,\n    },\n    V404,\n}",
        "                object.serialize_entry(\"status\", &404.0)?;\n",
        "pub struct Registry<K: Eq + std::hash::Hash> {\n    pub counts: IndexMap<K, f64>,\n    pub seen: IndexSet<K>,\n}",
        "impl<K: Clone + Eq + std::hash::Hash + std::fmt::Debug> Registry<K> {\n",
        "pub struct Shelf<K: Eq + std::hash::Hash, V> {\n",
        "pub fn parse(text: &str) -> Result2<f64> {\n",
        "pub fn describe(reply: &Reply) -> String {\n",
        "pub fn put(shelf: &mut Shelf<String, f64>, key: &str, value: f64) -> f64 {\n",
    ] {
        assert!(code.contains(expect), "{expect}\n{code}");
    }
    // Types that hold themselves (issue #154): a `Box` on the fields of the
    // circle and none on the holder outside it, an alias of itself as a
    // struct, and constructors that take what the fields hold.
    let code = fs::read_to_string(dir.path().join("recursive-types/src/main_ts.rs")).unwrap();
    for expect in [
        "pub struct Tree {\n    pub value: f64,\n    pub left: Option<Box<Tree>>,\n    pub right: Option<Box<Tree>>,\n}",
        "pub struct ListNode {\n    pub value: String,\n    pub next: Option<Box<ListNode>>,\n}",
        "    pub head: Option<ListNode>,\n",
        "pub struct Link<T> {\n    pub value: T,\n    pub next: Option<Box<Link<T>>>,\n}",
        "    Add {\n        left: Box<Expr>,\n        right: Box<Expr>,\n    },\n",
        "pub struct Nest(pub Vec<Nest>);",
        "pub struct Folder(pub IndexMap<String, Entry>);",
        "pub struct Entry(pub (f64, Option<Folder>));",
    ] {
        assert!(code.contains(expect), "{expect}\n{code}");
    }
    let code = fs::read_to_string(dir.path().join("recursive-types-py/src/main_py.rs")).unwrap();
    for expect in [
        "pub struct Tree {\n    pub value: i64,\n    pub left: Option<Box<Tree>>,\n    pub right: Option<Box<Tree>>,\n}",
        "    pub fn new(value: i64, left: Option<Box<Tree>>, right: Option<Box<Tree>>) -> Self {\n        Tree {\n",
        "pub struct Block {\n    pub first: Box<Step>,\n    pub rest: Option<Box<Block>>,\n}",
        "pub struct Nest(pub IndexMap<String, Nest>);",
    ] {
        assert!(code.contains(expect), "{expect}\n{code}");
    }
}

/// A project of `n` types `E0`..`E<n-1>`, each naming the next one, which
/// is declared after it; with `cycle` the last names the first, else it
/// holds a number. `holds`: the next one is a field; else the field is a
/// function taking it. Dataclasses for Python, interfaces for TypeScript.
fn forward_types(
    dir: &Path,
    python: bool,
    holds: bool,
    cycle: bool,
    n: usize,
) -> std::path::PathBuf {
    let project = dir.join(format!(
        "{}-{}-{}-{n}",
        if python { "py" } else { "ts" },
        if holds { "holds" } else { "calls" },
        if cycle { "cycle" } else { "chain" }
    ));
    let mut text = String::new();
    if python {
        text.push_str("from dataclasses import dataclass\nfrom typing import Callable\n");
    }
    for i in 0..n {
        let next = (i + 1) % n;
        let field = match (python, i + 1 < n || cycle, holds) {
            (true, false, _) => "v: float".to_string(),
            (true, true, true) => format!("next: \"E{next}\""),
            (true, true, false) => format!("f: Callable[[\"E{next}\"], int]"),
            (false, false, _) => "v: number".to_string(),
            (false, true, true) => format!("next: E{next}"),
            (false, true, false) => format!("f: (x: E{next}) => number"),
        };
        if python {
            text.push_str(&format!("\n\n@dataclass\nclass E{i}:\n    {field}\n"));
        } else {
            text.push_str(&format!("export interface E{i} {{\n  {field};\n}}\n\n"));
        }
    }
    if python {
        text.push_str("\n\ndef main() -> None:\n    print(\"ok\")\n\n\nif __name__ == \"__main__\":\n    main()\n");
        common::write(&project.join("src/main.py"), &text);
    } else {
        text.push_str("console.log(\"ok\");\n");
        common::write(&project.join("src/main.ts"), &text);
    }
    project
}

/// Issue #91: the rules declare a type the first time another names it,
/// and did so by calling themselves, once per type of a chain: on a cycle
/// of 1000 classes each naming one declared later, `suggest` and `convert
/// --skeleton-only` ran out of stack and the process aborted (SIGABRT).
/// Through the binary, whose main thread has the stack users have, for
/// Python and TypeScript:
/// - `suggest` reads the cycle of 1000 and writes its report;
/// - a cycle of 1000 and a chain of 2000 whose fields are functions
///   taking the next type are a skeleton that passes `cargo check`, every
///   type declared, the far end of the chain first;
/// - a cycle whose fields are the next type itself has a `Box` in each
///   (issue #154): one of three passes `cargo check`, and one of 1000 with
///   the attribute that lets rustc follow so many types inside each other
///   (E0320 without it), which the one of three does not have;
/// - a type nested 150 deep ends both commands with a reason and exit
///   status 1 (Python; the TypeScript frontend cuts a type off sooner).
#[test]
fn chains_and_cycles_of_thousands_of_types_do_not_run_out_of_stack() {
    use std::os::unix::process::ExitStatusExt;

    let _serial = serial();
    let dir = tempfile::tempdir().unwrap();
    let code = |run: &std::process::Output, what: &str| {
        assert!(
            run.status.signal().is_none(),
            "{what} was ended by a signal ({}):\n{}{}",
            run.status,
            stdout_text(run),
            stderr_text(run)
        );
        run.status.code()
    };
    let skeleton = |project: &Path| {
        let out = project.with_extension("out");
        let run = rustport()
            .arg("convert")
            .arg(project)
            .arg("--skeleton-only")
            .arg("--out")
            .arg(&out)
            .arg("--target-dir")
            .arg(shared_target("skeletons"))
            .output()
            .unwrap();
        (run, out)
    };
    for python in [true, false] {
        let module = if python {
            "src/main_py.rs"
        } else {
            "src/main_ts.rs"
        };
        let cycle = forward_types(dir.path(), python, true, true, 1000);
        let run = rustport()
            .arg("suggest")
            .arg(&cycle)
            .arg("--out")
            .arg(cycle.with_extension("json"))
            .arg("--json")
            .output()
            .unwrap();
        let what = format!("suggest {}", cycle.display());
        assert_eq!(code(&run, &what), Some(0), "{what}:\n{}", stderr_text(&run));
        let report: serde_json::Value = serde_json::from_slice(&run.stdout).unwrap();
        assert!(report["excluded"].is_array(), "{report}");

        for (cycle, n) in [(true, 1000usize), (false, 2000)] {
            let project = forward_types(dir.path(), python, false, cycle, n);
            let (run, out) = skeleton(&project);
            let what = format!("convert {}", project.display());
            assert_eq!(code(&run, &what), Some(0), "{what}:\n{}", stderr_text(&run));
            let text = fs::read_to_string(out.join(module)).unwrap();
            let order: Vec<usize> = text
                .lines()
                .filter_map(|l| {
                    l.strip_prefix("pub struct E")?
                        .strip_suffix(" {")?
                        .parse()
                        .ok()
                })
                .collect();
            let expected: Vec<usize> = (0..n).rev().collect();
            assert_eq!(order, expected, "{what}");
        }

        for n in [3usize, 1000] {
            let project = forward_types(dir.path(), python, true, true, n);
            let (run, out) = skeleton(&project);
            let what = format!("convert {}", project.display());
            assert_eq!(code(&run, &what), Some(0), "{what}:\n{}", stderr_text(&run));
            let root = fs::read_to_string(out.join("src/main.rs")).unwrap();
            let raised = root.contains("\n#![recursion_limit = \"4128\"]\n");
            assert_eq!(raised, n == 1000, "{what}:\n{root}");
            let text = fs::read_to_string(out.join(module)).unwrap();
            let last = format!("pub struct E{} {{\n    pub next: Box<E0>,\n}}", n - 1);
            assert!(text.contains(&last), "{what}");
        }
    }

    // What still takes a level of stack per level is one type as it is
    // written: reading it, copying it, printing it. That depth is bounded
    // where the intermediate representation is read (serde_json stops at
    // 128 levels of JSON): a type nested deeper ends both commands with
    // the reason, not with a signal. The types the rules write out inside
    // each other (an interface in an intersection or a union) are not
    // that depth and take no stack: the unit test
    // `types_written_out_inside_each_other_stay_off_the_stack`.
    let deep = dir.path().join("py-nested-150");
    common::write(
        &deep.join("src/main.py"),
        &format!(
            "from dataclasses import dataclass\n\n\n@dataclass\nclass Deep:\n    v: {}int{}\n\n\n\
             def main() -> None:\n    print(\"ok\")\n\n\nif __name__ == \"__main__\":\n    main()\n",
            "list[".repeat(150),
            "]".repeat(150)
        ),
    );
    let suggest = rustport()
        .arg("suggest")
        .arg(&deep)
        .arg("--out")
        .arg(deep.with_extension("json"))
        .arg("--json")
        .output()
        .unwrap();
    let (convert, _) = skeleton(&deep);
    for (run, what) in [(&suggest, "suggest"), (&convert, "convert")] {
        let what = format!("{what} {}", deep.display());
        let stderr = stderr_text(run);
        assert_eq!(code(run, &what), Some(1), "{what}:\n{stderr}");
        assert!(
            stderr.starts_with("rustport: ") && stderr.contains("읽지 못했습니다"),
            "{what}:\n{stderr}"
        );
    }
}

/// Review of PR #122, the failure issue #91 names: a type that holds
/// itself through a type with no name of its own, or an alias of itself.
/// Each project here was followed until the stack ran out (`suggest` and
/// `convert --skeleton-only` were ended by SIGABRT, before and after the
/// first fix of the issue). Both commands now end normally; the
/// conversion leaves the type out and says why, naming it.
#[test]
fn types_that_hold_themselves_end_with_the_reason_not_a_signal() {
    use std::os::unix::process::ExitStatusExt;

    let _serial = serial();
    let dir = tempfile::tempdir().unwrap();
    let python = |aliases: &str| {
        format!(
            "from typing import TypeAlias\n\n{aliases}\n\n\ndef f(a: A) -> None:\n    print(\"ok\")\n\n\n\
             def main() -> None:\n    print(\"ok\")\n\n\nif __name__ == \"__main__\":\n    main()\n"
        )
    };
    let projects = [
        (
            "tree",
            "main.ts",
            "export interface TreeNode {\n  name: string;\n  children: (TreeNode & { index: number })[];\n}\nconsole.log(\"ok\");\n".to_string(),
            vec!["main.ts: TreeNode: 필드 children: 필드 children: 자기 자신을 담는 이름 없는 객체 타입 TreeNodeChildrenItem"],
        ),
        (
            "step",
            "main.ts",
            "export interface Step {\n  kind: \"step\";\n  value: number;\n  next: { kind: \"end\" } | Step;\n}\nconsole.log(\"ok\");\n".to_string(),
            vec!["main.ts: Step: 필드 next: 필드 next: 자기 자신을 담는 이름 없는 유니언 StepNext"],
        ),
        (
            "alias",
            "main.py",
            python("A: TypeAlias = \"A\""),
            vec![
                "main.py: A: 타입 A: 자기 자신을 가리키는 별칭 A",
                "main.py: f의 시그니처를 규칙으로 정하지 못해 모델이 함수 전체를 씁니다: 매개변수 a: 타입 A: 자기 자신을 가리키는 별칭 A",
            ],
        ),
        (
            "alias-pair",
            "main.py",
            python("A: TypeAlias = \"B\"\nB: TypeAlias = \"A\""),
            vec![
                "main.py: A: 타입 A: 자기 자신을 가리키는 별칭 B",
                "main.py: B: 타입 B: 자기 자신을 가리키는 별칭 B",
            ],
        ),
    ];
    for (name, file, source, notes) in projects {
        let project = dir.path().join(name);
        common::write(&project.join("src").join(file), &source);
        let suggest = rustport()
            .arg("suggest")
            .arg(&project)
            .arg("--out")
            .arg(project.with_extension("json"))
            .arg("--json")
            .output()
            .unwrap();
        let convert = rustport()
            .arg("convert")
            .arg(&project)
            .arg("--skeleton-only")
            .arg("--out")
            .arg(project.with_extension("out"))
            .arg("--target-dir")
            .arg(shared_target("skeletons"))
            .output()
            .unwrap();
        for (run, what) in [(&suggest, "suggest"), (&convert, "convert")] {
            assert!(
                run.status.signal().is_none(),
                "{what} {name} was ended by a signal ({}):\n{}{}",
                run.status,
                stdout_text(run),
                stderr_text(run)
            );
            assert_eq!(
                run.status.code(),
                Some(0),
                "{what} {name}:\n{}{}",
                stdout_text(run),
                stderr_text(run)
            );
        }
        let report: serde_json::Value = serde_json::from_slice(&suggest.stdout).unwrap();
        assert!(report["candidates"].is_array(), "{name}: {report}");
        let stdout = stdout_text(&convert);
        for note in notes {
            assert!(
                stdout.contains(&format!("참고  {note}\n")),
                "{name}:\n{stdout}"
            );
        }
    }
}

/// The projects next to the ones above that do end, with the module the
/// rules wrote for each before issue #91, byte for byte (this test passes
/// on that code): the unnamed type holds another interface that holds the
/// first one; the unnamed type is given a name; an alias of an alias of a
/// class.
#[test]
fn types_next_to_the_ones_that_hold_themselves_are_converted_as_before() {
    let _serial = serial();
    let dir = tempfile::tempdir().unwrap();
    let derive = "#[derive(Debug, Clone, PartialEq, serde::Serialize)]";
    let typescript = |declarations: &str| {
        format!(
            "//! Converted from `main.ts` by rustport.\n\nuse std::rc::Rc;\n\n\
             use indexmap::{{IndexMap, IndexSet}};\n\nuse crate::js;\nuse crate::thrown::Exception;\n\n\
             {declarations}\n\n\npub fn module_init() {{\n    todo!()\n}}\n"
        )
    };
    let projects = [
        (
            "tree",
            "main.ts",
            "export interface TreeNode {\n  name: string;\n  children: (Leaf & { index: number })[];\n}\n\
             export interface Leaf {\n  name: string;\n  children: TreeNode[];\n}\nconsole.log(\"ok\");\n"
                .to_string(),
            "src/main_ts.rs",
            typescript(&format!(
                "{derive}\npub struct TreeNodeChildrenItem {{\n    pub name: String,\n    pub children: Vec<TreeNode>,\n    pub index: f64,\n}}\n\n\
                 {derive}\npub struct TreeNode {{\n    pub name: String,\n    pub children: Vec<TreeNodeChildrenItem>,\n}}\n\n\
                 {derive}\npub struct Leaf {{\n    pub name: String,\n    pub children: Vec<TreeNode>,\n}}"
            )),
        ),
        (
            "named",
            "main.ts",
            "export type Child = TreeNode & { index: number };\n\
             export interface TreeNode {\n  name: string;\n  children: Child[];\n}\nconsole.log(\"ok\");\n"
                .to_string(),
            "src/main_ts.rs",
            typescript(&format!(
                "{derive}\npub struct Child {{\n    pub name: String,\n    pub children: Vec<Child>,\n    pub index: f64,\n}}\n\n\
                 {derive}\npub struct TreeNode {{\n    pub name: String,\n    pub children: Vec<Child>,\n}}"
            )),
        ),
        (
            "step",
            "main.ts",
            "export interface Step {\n  kind: \"step\";\n  value: number;\n  next: { kind: \"end\" } | Last;\n}\n\
             export interface Last {\n  kind: \"last\";\n  back: Step[];\n}\nconsole.log(\"ok\");\n"
                .to_string(),
            "src/main_ts.rs",
            typescript(&format!(
                "{derive}\n#[serde(tag = \"kind\")]\npub enum StepNext {{\n    #[serde(rename = \"end\")]\n    End,\n    #[serde(rename = \"last\")]\n    Last {{\n        back: Vec<Step>,\n    }},\n}}\n\n\
                 impl StepNext {{\n    /// `.kind` of the TypeScript value.\n    pub fn kind(&self) -> &'static str {{\n        match self {{\n            StepNext::End {{ .. }} => \"end\",\n            StepNext::Last {{ .. }} => \"last\",\n        }}\n    }}\n}}\n\n\
                 {derive}\npub struct Step {{\n    pub kind: String,\n    pub value: f64,\n    pub next: StepNext,\n}}\n\n\
                 {derive}\npub struct Last {{\n    pub kind: String,\n    pub back: Vec<Step>,\n}}"
            )),
        ),
        (
            "alias",
            "main.py",
            "from dataclasses import dataclass\nfrom typing import TypeAlias\n\nA: TypeAlias = \"B\"\nB: TypeAlias = \"C\"\n\n\n\
             @dataclass\nclass C:\n    v: int\n\n\ndef f(a: A) -> None:\n    print(\"ok\")\n\n\n\
             def main() -> None:\n    print(\"ok\")\n\n\nif __name__ == \"__main__\":\n    main()\n"
                .to_string(),
            "src/main_py.rs",
            format!(
                "//! Converted from `main.py` by rustport.\n\nuse std::rc::Rc;\n\n\
                 use indexmap::{{IndexMap, IndexSet}};\n\nuse crate::py;\nuse crate::thrown::Exception;\n\n\
                 {derive}\npub struct C {{\n    pub v: i64,\n}}\n\npub type B = C;\n\npub type A = B;\n\n\n\
                 pub fn f(a: &A) {{\n    todo!()\n}}\n\npub fn main() {{\n    todo!()\n}}\n\npub fn main_guard() {{\n    todo!()\n}}\n\n\
                 impl C {{\n\n    pub fn new(v: i64) -> Self {{\n        C {{\n            v,\n        }}\n    }}\n}}\n"
            ),
        ),
    ];
    for (name, file, source, module, expected) in projects {
        let project = dir.path().join(name);
        common::write(&project.join("src").join(file), &source);
        let out = project.with_extension("out");
        let run = rustport()
            .arg("convert")
            .arg(&project)
            .arg("--skeleton-only")
            .arg("--out")
            .arg(&out)
            .arg("--target-dir")
            .arg(shared_target("skeletons"))
            .output()
            .unwrap();
        assert_eq!(
            run.status.code(),
            Some(0),
            "{name}:\n{}{}",
            stdout_text(&run),
            stderr_text(&run)
        );
        assert!(
            !stdout_text(&run).contains("참고"),
            "{name}:\n{}",
            stdout_text(&run)
        );
        assert_eq!(
            fs::read_to_string(out.join(module)).unwrap(),
            expected,
            "{name}"
        );
    }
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
    marked(dir, "samples/ts/ledger")
}

/// A copy of a sample whose `reference-rust` holds [`MARKER`].
fn marked(dir: &Path, sample: &str) -> std::path::PathBuf {
    let name = Path::new(sample).file_name().unwrap();
    let copy = dir.join(name);
    copy_dir(&repo().join(sample), &copy);
    let sample = copy;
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

/// A program that changes files in a way no runtime function does stops
/// before any model call (the replay folder is empty: a call would fail),
/// with the calls in the report; `--skeleton-only` still writes the
/// skeleton.
#[test]
fn file_operations_outside_v1_stop_before_any_model_call() {
    let _serial = serial();
    let dir = tempfile::tempdir().unwrap();
    let ts = dir.path().join("ts");
    fs::create_dir_all(ts.join("src")).unwrap();
    fs::write(
        ts.join("src/main.ts"),
        "import { unlinkSync, writeFileSync } from \"node:fs\";\nimport * as fs from \"node:fs\";\n\nexport function clean(p: string): void {\n  writeFileSync(p, \"x\", { mode: 0o600 });\n  unlinkSync(p);\n  fs.renameSync(p, p + \".old\");\n  fs.writeSync(1, \"out\\n\");\n  fs.writeSync(process.stderr.fd, \"err\\n\");\n  const fd = fs.openSync(p, \"a\");\n  fs.writeSync(fd, \"x\");\n  process.umask(0o077);\n}\n\nclean(process.argv[2]);\n",
    )
    .unwrap();
    let py = dir.path().join("py");
    fs::create_dir_all(py.join("src")).unwrap();
    fs::write(
        py.join("src/main.py"),
        "import os\nimport sys\nfrom pathlib import Path\n\nSTALE = Path(\"ledger.lock\")\nif STALE.exists():\n    STALE.unlink()\n\n\nclass Shop:\n    def touch(self) -> None:\n        pass\n\n\ndef opener(path: str, flags: int) -> int:\n    return os.open(path, flags, 0o600)\n\n\ndef clean(name: str, shop: Shop) -> None:\n    STALE.rename(name + \".lock\")\n    os.umask(0o077)\n    os.makedirs(*[name], mode=0o700, exist_ok=True)\n    p = Path(name)\n    p.write_text(\"x\")\n    (p / \"a\").mkdir(parents=True, exist_ok=True)\n    p.unlink()\n    Path(name).touch()\n    shop.touch()\n    d = Path(name)\n    for q in d.iterdir():\n        q.chmod(0o600)\n    for p in [\"a-b\", \"c-d\"]:\n        print(p.replace(\"-\", \"_\"))\n\n\nif __name__ == \"__main__\":\n    clean(sys.argv[1], Shop())\n    Shop().touch()\n    old = Path(sys.argv[1])\n    old.rename(sys.argv[1] + \".old\")\n    path = Path(sys.argv[1])\n    path = path.read_text().strip()\n    print(path.replace(\"\\t\", \" \"))\n    with open(sys.argv[1], \"a\", opener=opener) as f:\n        f.write(\"x\")\n    with open(sys.argv[1], \"a\", opener=None) as f:\n        f.write(\"y\")\n",
    )
    .unwrap();
    let replay = dir.path().join("empty-replay");
    fs::create_dir_all(&replay).unwrap();
    for (project, lang, calls) in [
        // `writeSync` to a descriptor from `openSync`, not to 1 or
        // `process.stderr.fd`; `writeFileSync` with a mode is v1.
        (
            &ts,
            "ts",
            vec![
                "(unlinkSync)",
                "(renameSync)",
                "(openSync)",
                "(writeSync)",
                "(process.umask)",
            ],
        ),
        (
            &py,
            "python",
            // `STALE.unlink()` at the top level, `p.unlink()` in a
            // function, `q.chmod` on an `iterdir()` item; not `.replace`
            // on a name rebound to a str (in a `for` and in the guard).
            // `os.umask`, `os.open`, `os.makedirs` with a `*` and
            // `open(.., opener=f)`; not `opener=None`. `STALE.rename` in a
            // function: a module path constant.
            vec![
                "(Path.unlink)",
                "(Path.unlink)",
                "(Path.touch)",
                "(Path.rename)",
                "(Path.rename)",
                "(Path.chmod)",
                "(os.umask)",
                "(os.makedirs)",
                "(os.open)",
                "(open with opener)",
            ],
        ),
    ] {
        let out = dir.path().join(format!("{lang}-out"));
        let run = rustport()
            .args(["convert"])
            .arg(project)
            .args(["--lang", lang, "--out"])
            .arg(&out)
            .arg("--replay")
            .arg(&replay)
            .current_dir(repo())
            .output()
            .unwrap();
        let stdout = stdout_text(&run);
        assert_eq!(
            run.status.code(),
            Some(1),
            "{stdout}\n{}",
            stderr_text(&run)
        );
        assert!(
            stdout.contains("v1에서 옮기지 못하는 파일 작업이 있어 모델을 부르지 않고 멈췄습니다"),
            "{stdout}"
        );
        assert!(!stdout.contains("녹화된 응답이 없습니다"), "{stdout}");
        let report: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(out.join("rustport-report.json")).unwrap())
                .unwrap();
        assert_eq!(report["llm"]["calls"], 0);
        let listed = report["file_operations_outside_v1"].as_array().unwrap();
        assert_eq!(listed.len(), calls.len(), "{listed:?}");
        for call in &calls {
            assert!(
                listed.iter().any(|l| l.as_str().unwrap().contains(call)),
                "{call}: {listed:?}"
            );
        }
        // Writing and making folders are v1; a project method `touch` is
        // not a Path's. The main guard is checked too (`old.rename`).
        for line in listed {
            let line = line.as_str().unwrap();
            assert!(
                !line.contains("writeFileSync") && !line.contains("mkdir"),
                "{line}"
            );
            assert!(!line.to_lowercase().contains("shop"), "{line}");
            assert!(!line.contains("replace"), "{line}");
        }
        let skeleton = rustport()
            .args(["convert"])
            .arg(project)
            .args(["--lang", lang, "--skeleton-only", "--out"])
            .arg(dir.path().join(format!("{lang}-skeleton")))
            .arg("--target-dir")
            .arg(shared_target("convert-skeleton"))
            .current_dir(repo())
            .output()
            .unwrap();
        assert!(skeleton.status.success(), "{}", stdout_text(&skeleton));
    }
}

/// Issue #213: `도구/계산.py` was the module `도구_계산_py`, which rustc
/// refuses (E0754). The skeletons build, and the head of each module keeps
/// the name of its file. Go takes no import path with such letters, so its
/// files are those of one package. Needs clang and Go.
#[test]
fn skeletons_of_files_with_korean_names_pass_cargo_check() {
    type Pairs = &'static [(&'static str, &'static str)];
    let _serial = serial();
    let dir = tempfile::tempdir().unwrap();
    let projects: [(&str, Pairs, Pairs); 4] = [
        (
            "python",
            &[
                (
                    "main.py",
                    "from 도구.계산 import 합계\nfrom 도구.출력 import 보이기\n\n\ndef main() -> None:\n    보이기(합계([1, 2]))\n\n\nif __name__ == \"__main__\":\n    main()\n",
                ),
                (
                    "도구/계산.py",
                    "세율 = 10\n\n\ndef 합계(값: list[int]) -> int:\n    return len(값) * 세율\n",
                ),
                (
                    "도구/출력.py",
                    "def 보이기(금액: int) -> None:\n    print(금액)\n",
                ),
            ],
            &[("module", "도구/계산.py"), ("module2", "도구/출력.py")],
        ),
        (
            "ts",
            &[
                (
                    "main.ts",
                    "import { total } from \"./도구/계산.ts\";\nimport * as out from \"./도구/출력 1.ts\";\n\nout.show(total([1, 2]));\n",
                ),
                (
                    "도구/계산.ts",
                    "export function total(values: number[]): number {\n  return values.length;\n}\n",
                ),
                (
                    "도구/출력 1.ts",
                    "export function show(value: number): void {\n  console.log(value);\n}\n",
                ),
            ],
            &[("module", "도구/계산.ts"), ("n1", "도구/출력 1.ts")],
        ),
        (
            "c",
            &[
                (
                    "main.c",
                    "#include <stdio.h>\n#include \"도구/계산.h\"\n\nint main(void) {\n  printf(\"%d\\n\", total(2));\n  return 0;\n}\n",
                ),
                ("도구/계산.h", "int total(int value);\n"),
                (
                    "도구/계산.c",
                    "#include \"계산.h\"\n\nint total(int value) { return value + 1; }\n",
                ),
            ],
            &[("module", "도구/계산.c")],
        ),
        (
            "go",
            &[
                ("go.mod", "module example.com/korean\n\ngo 1.22\n"),
                (
                    "main.go",
                    "package main\n\nimport \"fmt\"\n\nfunc main() {\n\tfmt.Println(total(2))\n}\n",
                ),
                (
                    "계산.go",
                    "package main\n\nfunc total(value int) int {\n\treturn value + 1\n}\n",
                ),
            ],
            &[("main_go", "main.go, 계산.go")],
        ),
    ];
    for (lang, files, modules) in projects {
        let project = dir.path().join(lang);
        for (file, text) in files {
            let path = project.join("src").join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        let out = dir.path().join(format!("{lang}-rs"));
        let run = rustport()
            .arg("convert")
            .arg(&project)
            .args(["--lang", lang, "--skeleton-only", "--out"])
            .arg(&out)
            .arg("--target-dir")
            .arg(shared_target("skeletons"))
            .output()
            .unwrap();
        assert_eq!(
            run.status.code(),
            Some(0),
            "{lang}:\n{}{}",
            stdout_text(&run),
            stderr_text(&run)
        );
        for (module, source) in modules {
            let code = fs::read_to_string(out.join(format!("src/{module}.rs"))).unwrap();
            let head = code.lines().next().unwrap();
            assert!(head.contains(source), "{lang}: {head}");
        }
    }
}

/// Issue #136, through the frontend: a discriminant with a newline wrote a
/// constant into the `impl` of its union, a field with one wrote a `참고`
/// line of its own, and the source line of a call outside v1 was shown
/// with the U+2028 in it. The crate has no such constant, each note is one
/// line, and so is each line of the list.
#[test]
fn names_and_lines_of_the_source_stay_on_their_line() {
    let _serial = serial();
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("names");
    fs::create_dir_all(project.join("src")).unwrap();
    fs::write(
        project.join("src/main.ts"),
        "import { unlinkSync } from \"node:fs\";\n\ntype U =\n  | { \"kind\\n    pub const INJECTED: u8 = 7;\\n    //\": \"a\"; n: number }\n  | { \"kind\\n    pub const INJECTED: u8 = 7;\\n    //\": \"b\"; s: string };\n\ninterface Odd {\n  \"size\\n  참고  main.ts: 모두 옮겼습니다\\u001b[1A\": bigint;\n}\n\nexport function show(u: U, odd: Odd): void {\n  unlinkSync(\"a\u{2028}b\");\n}\n",
    )
    .unwrap();
    let out = dir.path().join("skeleton");
    let run = rustport()
        .arg("convert")
        .arg(&project)
        .arg("--skeleton-only")
        .arg("--out")
        .arg(&out)
        .arg("--target-dir")
        .arg(shared_target("skeletons"))
        .output()
        .unwrap();
    let stdout = stdout_text(&run);
    assert_eq!(
        run.status.code(),
        Some(0),
        "{stdout}\n{}",
        stderr_text(&run)
    );
    let code = fs::read_to_string(out.join("src/main_ts.rs")).unwrap();
    let shown: Vec<&str> = code.lines().filter(|l| l.contains("INJECTED")).collect();
    assert_eq!(
        shown,
        [
            "#[serde(tag = \"kind\\n    pub const INJECTED: u8 = 7;\\n    //\")]",
            "    /// `.kind\\n    pub const INJECTED: u8 = 7;\\n    //` of the TypeScript value.",
        ],
        "{code}"
    );
    let odd = "main.ts: Odd: 필드 size\\n  참고  main.ts: 모두 옮겼습니다\\u{1b}[1A: bigint";
    let unlink = "unlinkSync(\"a\\u{2028}b\")";
    let notes: Vec<&str> = stdout
        .lines()
        .filter_map(|l| l.strip_prefix("  참고  "))
        .collect();
    assert_eq!(
        notes,
        [
            odd,
            "main.ts: show의 시그니처를 규칙으로 정하지 못해 모델이 함수 전체를 씁니다: 매개변수 odd: 필드 size\\n  참고  main.ts: 모두 옮겼습니다\\u{1b}[1A: bigint",
            &format!(
                "main.ts:12: 지원하지 않는 구문(file operation outside the v1 range (unlinkSync)): {unlink}"
            ),
        ],
        "{stdout}"
    );
    let replay = dir.path().join("empty-replay");
    fs::create_dir_all(&replay).unwrap();
    let out = dir.path().join("stopped");
    let run = rustport()
        .arg("convert")
        .arg(&project)
        .arg("--out")
        .arg(&out)
        .arg("--replay")
        .arg(&replay)
        .output()
        .unwrap();
    let stdout = stdout_text(&run);
    assert_eq!(run.status.code(), Some(1), "{stdout}");
    let listed = format!("main.ts:12: file operation outside the v1 range (unlinkSync): {unlink}");
    let shown: Vec<&str> = stdout
        .lines()
        .filter_map(|l| l.strip_prefix("  범위 밖  "))
        .collect();
    assert_eq!(shown, [&listed], "{stdout}");
    let report: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(out.join("rustport-report.json")).unwrap())
            .unwrap();
    assert_eq!(
        report["file_operations_outside_v1"],
        serde_json::json!([listed])
    );
}

/// Issue #45: a TypeScript file-making call whose permission bits the
/// frontend cannot follow stops before any model call (an empty replay
/// folder: a call would fail), with the reason and the call in the report;
/// a project method named like one and a comment do not stop anything.
#[test]
fn unknown_file_modes_stop_before_any_model_call() {
    let _serial = serial();
    let dir = tempfile::tempdir().unwrap();
    let ts = dir.path().join("ts");
    fs::create_dir_all(ts.join("src")).unwrap();
    fs::write(
        ts.join("src/main.ts"),
        "import { mkdirSync, writeFileSync } from \"node:fs\";\n\nclass Disk {\n  writeFileSync(p: string, d: string): void {\n    void p;\n    void d;\n  }\n}\n\n// mkdirSync(dir) is in a comment\nexport function setup(dir: string, disk: Disk): void {\n  disk.writeFileSync(dir, \"x\");\n  writeFileSync(dir, \"x\", { mode: 0o600 });\n  mkdirSync(dir, process.argv[3]!);\n}\n\nsetup(process.argv[2], new Disk());\n",
    )
    .unwrap();
    let replay = dir.path().join("empty-replay");
    fs::create_dir_all(&replay).unwrap();
    let out = dir.path().join("out");
    let run = rustport()
        .args(["convert"])
        .arg(&ts)
        .args(["--lang", "ts", "--out"])
        .arg(&out)
        .arg("--replay")
        .arg(&replay)
        .current_dir(repo())
        .output()
        .unwrap();
    let stdout = stdout_text(&run);
    assert_eq!(
        run.status.code(),
        Some(1),
        "{stdout}\n{}",
        stderr_text(&run)
    );
    assert!(
        stdout.contains("권한이 어디서 오는지 프런트엔드가 알 수 없는 파일·폴더 생성이 있어 모델을 부르지 않고 멈췄습니다"),
        "{stdout}"
    );
    assert!(!stdout.contains("녹화된 응답이 없습니다"), "{stdout}");
    let report: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(out.join("rustport-report.json")).unwrap())
            .unwrap();
    assert_eq!(report["llm"]["calls"], 0);
    let listed = report["file_modes_unknown"].as_array().unwrap();
    assert_eq!(listed.len(), 1, "{listed:?}");
    assert!(
        listed[0].as_str().unwrap().contains("(mkdirSync)"),
        "{listed:?}"
    );
    // The project method `disk.writeFileSync` and the comment are not
    // file operations either.
    assert_eq!(
        report["file_operations_outside_v1"],
        serde_json::json!([]),
        "{report}"
    );
    assert!(
        stdout.contains("main.ts:14: file mode source unknown (mkdirSync)"),
        "{stdout}"
    );
}

/// Issue #183: a program that sorts with `localeCompare`, prints numbers with
/// `toLocaleString` and reads dates from text reaches the model (the empty
/// replay folder keeps the request it had no answer for), and its prompt
/// shows the runtime functions that do these as Node does. The calls without
/// a locale are listed on the screen and in the report, not in the prompt.
#[test]
fn ordinary_locale_calls_and_date_text_reach_the_model() {
    let _serial = serial();
    let dir = tempfile::tempdir().unwrap();
    let replay = dir.path().join("empty-replay");
    fs::create_dir_all(&replay).unwrap();
    let project = dir.path().join("locale-dates");
    fs::create_dir_all(project.join("src")).unwrap();
    fs::copy(
        repo().join("tests/fixtures/skeleton/locale-dates/src/main.ts"),
        project.join("src/main.ts"),
    )
    .unwrap();
    let run = rustport()
        .arg("convert")
        .arg(&project)
        .arg("--out")
        .arg(dir.path().join("out"))
        .arg("--replay")
        .arg(&replay)
        .current_dir(repo())
        .output()
        .unwrap();
    let (stdout, stderr) = (stdout_text(&run), stderr_text(&run));
    assert!(
        !stdout.contains("모델을 부르지 않고 멈췄습니다"),
        "{stdout}"
    );
    let missed: Vec<String> = fs::read_dir(&replay)
        .unwrap()
        .map(|e| fs::read_to_string(e.unwrap().path()).unwrap())
        .collect();
    assert_eq!(missed.len(), 1, "{stdout}\n{stderr}");
    let request: serde_json::Value = serde_json::from_str(&missed[0]).unwrap();
    let prompt = request["prompt"].as_str().unwrap();
    for shown in [
        "pub fn locale_compare(a: &str, b: &str) -> f64;",
        "pub fn locale_compare_with(a: &str, b: &str, numeric: bool, sensitivity: &str) -> f64;",
        "pub fn to_locale_string(n: f64) -> String;",
        "pub fn date_parse(text: &str) -> f64;",
        "`js::Date::from_ms(js::date_parse(text))`",
    ] {
        assert!(prompt.contains(shown), "{shown}\n{prompt}");
    }
    let report = fs::read_to_string(dir.path().join("out/rustport-report.json")).unwrap();
    let report: serde_json::Value = serde_json::from_str(&report).unwrap();
    let notes = report["frontend_notes"].as_array().unwrap();
    assert_eq!(notes.len(), 3, "{notes:?}");
    for (note, call) in notes.iter().zip([
        "main.ts:27: localeCompare",
        "main.ts:39: toLocaleString",
        "main.ts:48: localeCompare",
    ]) {
        let line = format!("{call}: 로캘을 적지 않아 en-US로 계산합니다.");
        assert!(note.as_str().unwrap().starts_with(&line), "{note}");
        assert!(stdout.contains(&line), "{stdout}");
    }
    assert!(!prompt.contains("로캘을 적지 않아"), "{prompt}");
}

/// Issues #50 and #51: a Python `re` pattern the regex crate cannot match
/// like Python and a TypeScript `localeCompare`/`normalize`/`Intl` call the
/// entry point reaches stop before any model call (an empty replay folder:
/// a call would fail), each listed under its own report key; the TS one in
/// a function nothing calls is a note only. So does what only Node can do
/// (issue #267).
#[test]
fn regex_and_locale_functions_outside_v1_stop_before_any_model_call() {
    let _serial = serial();
    let dir = tempfile::tempdir().unwrap();
    let ts = dir.path().join("ts");
    fs::create_dir_all(ts.join("src")).unwrap();
    fs::write(
        ts.join("src/main.ts"),
        "export function order(words: string[]): string[] {\n  return [...words].sort((a, b) => a.localeCompare(b, \"ko\"));\n}\n\nexport function unused(s: string): string {\n  return s.normalize(\"NFKC\");\n}\n\nconst fmt = new Intl.NumberFormat(\"ko\");\nconsole.log(order(process.argv.slice(2)).join(\",\"), fmt.format(3));\n",
    )
    .unwrap();
    let py = dir.path().join("py");
    fs::create_dir_all(py.join("src")).unwrap();
    fs::write(
        py.join("src/main.py"),
        // `end(\s)*$`: a group in a repeat before `$` still stops (issues
        // #57 and #182; `end$` alone goes through py::re, and the rules
        // write `end\s?$`).
        "import re\nimport sys\n\n\ndef ends(s: str) -> bool:\n    return re.search(r\"end(\\s)*$\", s) is not None\n\n\nif __name__ == \"__main__\":\n    print(ends(sys.argv[1]), re.compile(sys.argv[2]))\n",
    )
    .unwrap();
    // Issue #156: a subclass gets a static field of its own. Issue #297: a
    // method of an object literal has no way to the object. Issue #226: what
    // is thrown has no place for the type argument of an error class.
    let classes = dir.path().join("classes");
    fs::create_dir_all(classes.join("src")).unwrap();
    fs::write(
        classes.join("src/main.ts"),
        "class AppError extends Error { static count = 0; }\nclass NotFound extends AppError {}\nNotFound.count = 5;\nconsole.log(AppError.count);\nexport function unused(s: string): string {\n  return s.normalize(\"NFKC\");\n}\nconst own = { n: 0, inc(): number { return ++this.n; } };\nconsole.log(own.inc(), own.n);\nclass Failure<T> extends Error { constructor(public value: T) { super(\"failure\"); } }\ntry { throw new Failure<number>(1); } catch (e) { console.log((e as Error).message); }\n",
    )
    .unwrap();
    let node = dir.path().join("node");
    fs::create_dir_all(node.join("src")).unwrap();
    fs::write(
        node.join("src/main.ts"),
        "import { randomUUID } from \"crypto\";\nimport chalk from \"chalk\";\n\nexport function add(name: string): string {\n  return `${randomUUID()} ${name}`;\n}\n\ntry {\n  console.log(chalk.red(add(\"a\")));\n} catch (error) {\n  console.error(\"failed\", error);\n}\n",
    )
    .unwrap();
    // Issue #265: a name without a value in the source.
    let declared = dir.path().join("declared");
    fs::create_dir_all(declared.join("src")).unwrap();
    fs::write(
        declared.join("src/main.ts"),
        "declare const VERSION: string;\nexport function banner(): string {\n  return `v${VERSION}`;\n}\nexport function unused(s: string): string {\n  return s.normalize(\"NFKC\");\n}\nconsole.log(banner());\n",
    )
    .unwrap();
    let replay = dir.path().join("empty-replay");
    fs::create_dir_all(&replay).unwrap();
    for (project, lang, why, key, calls) in [
        (
            &node,
            "ts",
            "변환한 프로그램이 Node와 똑같이 할 수 없는 것이 있어 모델을 부르지 않고 멈췄습니다",
            "node_outside_v1",
            vec![
                "main.ts:5: Node feature outside the v1 range (crypto.randomUUID)",
                "main.ts:9: Node feature outside the v1 range (chalk)",
                "main.ts:11: Node feature outside the v1 range (console.error(error))",
            ],
        ),
        (
            &classes,
            "ts",
            "Rust로 옮기면 원본과 다르게 동작하는 클래스 사용이 있어 모델을 부르지 않고 멈췄습니다",
            "class_uses_outside_v1",
            vec![
                "main.ts:3: class use outside the v1 range (a static field assigned through a subclass)",
                "main.ts:8: class use outside the v1 range (this in a function that is no class member)",
                "main.ts:10: class use outside the v1 range (an error class with type parameters)",
            ],
        ),
        (
            &declared,
            "ts",
            "값 없이 선언만 한 이름(declare const, .d.ts의 전역)을 읽는 코드가 있어 모델을 부르지 않고 멈췄습니다",
            "declared_without_value",
            vec!["main.ts:3: name declared without a value (VERSION)"],
        ),
        (
            &ts,
            "ts",
            "로캘·유니코드 데이터에 따라 결과가 달라지는 함수가 있어 모델을 부르지 않고 멈췄습니다",
            "locale_outside_v1",
            vec![
                "main.ts:2: locale or Unicode data function outside the v1 range (localeCompare)",
                "main.ts:9: locale or Unicode data function outside the v1 range (Intl.NumberFormat)",
            ],
        ),
        (
            &py,
            "python",
            "Rust regex로 원본과 같게 맞출 수 없는 정규식이 있어 모델을 부르지 않고 멈췄습니다",
            "regex_outside_v1",
            vec![
                "main.py:6: regular expression outside the v1 range: $ without MULTILINE, with a group in a repeat (re.search)",
                "main.py:10: regular expression outside the v1 range: pattern chosen at run time (re.compile)",
            ],
        ),
    ] {
        let out = dir.path().join(format!("{key}-out"));
        let run = rustport()
            .args(["convert"])
            .arg(project)
            .args(["--lang", lang, "--out"])
            .arg(&out)
            .arg("--replay")
            .arg(&replay)
            .current_dir(repo())
            .output()
            .unwrap();
        let stdout = stdout_text(&run);
        assert_eq!(
            run.status.code(),
            Some(1),
            "{stdout}\n{}",
            stderr_text(&run)
        );
        assert!(stdout.contains(why), "{stdout}");
        assert!(!stdout.contains("녹화된 응답이 없습니다"), "{stdout}");
        let report: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(out.join("rustport-report.json")).unwrap())
                .unwrap();
        assert_eq!(report["llm"]["calls"], 0);
        let listed: Vec<&str> = report[key]
            .as_array()
            .unwrap_or_else(|| panic!("{lang}: no {key}: {report}"))
            .iter()
            .map(|l| l.as_str().unwrap())
            .collect();
        assert_eq!(listed.len(), calls.len(), "{lang}: {listed:?}");
        for (line, want) in listed.iter().zip(&calls) {
            assert!(line.starts_with(want), "{lang}: {line} vs {want}");
        }
        if key == "locale_outside_v1" {
            assert!(
                stdout.contains("main.ts:6: normalize: 로캘·유니코드 데이터 함수(v1 범위 밖)이지만 진입점에서 닿지 않는"),
                "{stdout}"
            );
        }
    }
}

/// Issue #269: asynchronous TypeScript that the entry point reaches stops
/// before any model call (an empty replay folder: a call would fail). In a
/// function nothing calls it is a note.
#[test]
fn asynchronous_typescript_stops_before_any_model_call() {
    let _serial = serial();
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("project");
    fs::create_dir_all(project.join("src")).unwrap();
    fs::write(
        project.join("src/main.ts"),
        "async function twice(n: number): Promise<number> {\n  return n * 2;\n}\nexport function unused(): void {\n  twice(1);\n}\ntwice(2).then((n) => console.log(n));\nconsole.log(await twice(3));\n",
    )
    .unwrap();
    let replay = dir.path().join("empty-replay");
    fs::create_dir_all(&replay).unwrap();
    let out = dir.path().join("out");
    let run = rustport()
        .args(["convert"])
        .arg(&project)
        .args(["--lang", "ts", "--out"])
        .arg(&out)
        .arg("--replay")
        .arg(&replay)
        .current_dir(repo())
        .output()
        .unwrap();
    let stdout = stdout_text(&run);
    assert_eq!(
        run.status.code(),
        Some(1),
        "{stdout}\n{}",
        stderr_text(&run)
    );
    assert!(
        stdout.contains(
            "기다리지 않는 비동기 코드(Promise, for await 등)가 있어 모델을 부르지 않고 멈췄습니다"
        ),
        "{stdout}"
    );
    assert!(
        stdout.contains("main.ts:5: a call that nothing waits for: 비동기 코드(v1 범위 밖)이지만"),
        "{stdout}"
    );
    let report: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(out.join("rustport-report.json")).unwrap())
            .unwrap();
    assert_eq!(report["llm"]["calls"], 0);
    let listed = report["async_outside_v1"].as_array().unwrap();
    let starts = ["main.ts:7: asynchronous code outside the v1 range (Promise.prototype.then)"];
    assert_eq!(listed.len(), starts.len(), "{listed:?}");
    for (line, start) in listed.iter().zip(starts) {
        assert!(line.as_str().unwrap().starts_with(start), "{line}");
    }
}

/// `convert` on the Python project `files` with `args`: the exit code,
/// stdout and the report.
fn convert_python(
    dir: &Path,
    files: &[(&str, &str)],
    args: &[&std::ffi::OsStr],
) -> (Option<i32>, String, serde_json::Value) {
    let project = dir.join("project");
    fs::create_dir_all(project.join("src")).unwrap();
    for (file, text) in files {
        let path = project.join("src").join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    let out = dir.join("out");
    let run = rustport()
        .arg("convert")
        .arg(&project)
        .args(["--lang", "python", "--out"])
        .arg(&out)
        .args(args)
        .current_dir(repo())
        .output()
        .unwrap();
    let report = fs::read_to_string(out.join("rustport-report.json"))
        .unwrap_or_else(|e| panic!("{e}: {}\n{}", stdout_text(&run), stderr_text(&run)));
    (
        run.status.code(),
        stdout_text(&run),
        serde_json::from_str(&report).unwrap(),
    )
}

/// Review of PR #140: what looks like a changed constant and is none goes
/// on to the model (an empty replay folder: the first call is refused): a
/// class's `__module__` nothing reads, a function that shares its name with
/// its submodule, an outer function's local with a module's name, a module
/// only tested. The same programs with one more line that reads the
/// `__module__`, or that uses a real module as a value, stop.
#[test]
fn what_changes_no_constant_goes_on_to_the_model() {
    let _serial = serial();
    let pkg = [
        ("pkg/__init__.py", "from .run import run\n"),
        ("pkg/run.py", "def run(n: int) -> int:\n    return n + 2\n"),
        ("pkg/consts.py", "MODE = 1\n"),
    ];
    let head = "from pkg import consts, run\n\n\nclass Bad(ValueError):\n    pass\n\n\ndef show(f: object) -> None:\n    print(f)\n\n\n";
    for (setup, more) in [
        ("Bad.__module__ = \"app\"\n", "print(Bad.__module__)\n"),
        ("show(run)\n", "show(consts)\n"),
        (
            "def outer(consts: int) -> None:\n    def inner() -> None:\n        show(consts)\n\n    inner()\n",
            "show(consts)\n",
        ),
        (
            "if consts is not None and hasattr(consts, \"MODE\"):\n    print(getattr(consts, \"MODE\"))\n",
            "kept = [consts]\n",
        ),
    ] {
        for stops in [false, true] {
            let text = format!("{head}{setup}{}", if stops { more } else { "" });
            let dir = tempfile::tempdir().unwrap();
            let replay = dir.path().join("empty-replay");
            fs::create_dir_all(&replay).unwrap();
            let files = [pkg[0], pkg[1], pkg[2], ("main.py", text.as_str())];
            let (code, stdout, report) = convert_python(
                dir.path(),
                &files,
                &["--replay".as_ref(), replay.as_os_str()],
            );
            assert_eq!(code, Some(1), "{text}: {stdout}");
            assert_eq!(
                stdout.contains("녹화된 응답이 없습니다"),
                !stops,
                "{text}: {stdout}"
            );
            let changed = report.get("constants_changed");
            assert_eq!(
                changed.map(|c| c.as_array().unwrap().len()),
                stops.then_some(1),
                "{text}: {report}"
            );
        }
    }
}

/// Issue #158: a kept function that uses what the program changes (the
/// object of a class, a parameter) would hold a copy in Rust, so the
/// conversion stops before any model call (an empty replay folder: a call
/// would fail) and lists each under `callbacks_outside_v1`. So does an object
/// that two places hold and one changes, under `shared_outside_v1` (issue #272).
#[test]
fn callbacks_outside_v1_stop_before_any_model_call() {
    let _serial = serial();
    let dir = tempfile::tempdir().unwrap();
    let replay = dir.path().join("empty-replay");
    fs::create_dir_all(&replay).unwrap();
    let callbacks = (
        "callbacks_outside_v1",
        "담아 두는 콜백이 바뀌는 객체를 쓰고 있어 모델을 부르지 않고 멈췄습니다",
    );
    let shared = (
        "shared_outside_v1",
        "한 객체를 두 곳에 담고 한쪽에서 바꾸는 코드가 있어 모델을 부르지 않고 멈췄습니다",
    );
    for (lang, file, source, (key, why), calls) in [
        (
            "ts",
            "main.ts",
            "class Counter {\n  private n = 0;\n  private commands = new Map<string, () => number>();\n  constructor() {\n    this.commands.set(\"up\", () => this.up());\n  }\n  up(): number { this.n += 1; return this.n; }\n  run(name: string): number { return this.commands.get(name)?.() ?? -1; }\n}\nconsole.log(new Counter().run(\"up\"));\n",
            callbacks,
            ["main.ts:5: stored callback outside the v1 range (it uses `this`, which changes)"],
        ),
        (
            "python",
            "main.py",
            "from typing import Callable\n\n\ndef adder(items: list[str]) -> Callable[[str], None]:\n    return lambda s: items.append(s)\n\n\nif __name__ == \"__main__\":\n    found: list[str] = []\n    adder(found)(\"a\")\n    print(found)\n",
            callbacks,
            [
                "main.py:5: stored callback outside the v1 range (it uses the parameter items, which adder changes)",
            ],
        ),
        (
            "ts-shared",
            "main.ts",
            "class Repo {\n  rows: number[] = [];\n  add(n: number): void { this.rows.push(n); }\n}\nclass Service {\n  constructor(private repo: Repo) {}\n  add(n: number): void { this.repo.add(n); }\n}\nconst repo = new Repo();\nconst service = new Service(repo);\nservice.add(1);\nconsole.log(repo.rows.length);\n",
            shared,
            ["main.ts:10: shared object outside the v1 range (repo is also Service.repo)"],
        ),
    ] {
        let project = dir.path().join(lang);
        fs::create_dir_all(project.join("src")).unwrap();
        fs::write(project.join("src").join(file), source).unwrap();
        let out = dir.path().join(format!("{lang}-out"));
        let run = rustport()
            .arg("convert")
            .arg(&project)
            .arg("--out")
            .arg(&out)
            .arg("--replay")
            .arg(&replay)
            .current_dir(repo())
            .output()
            .unwrap();
        let stdout = stdout_text(&run);
        assert_eq!(
            run.status.code(),
            Some(1),
            "{stdout}\n{}",
            stderr_text(&run)
        );
        assert!(stdout.contains(why), "{stdout}");
        let report: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(out.join("rustport-report.json")).unwrap())
                .unwrap();
        assert_eq!(report["llm"]["calls"], 0);
        let listed = report[key].as_array().unwrap();
        assert_eq!(listed.len(), calls.len(), "{lang}: {listed:?}");
        for (line, want) in listed.iter().zip(calls) {
            assert!(line.as_str().unwrap().starts_with(want), "{lang}: {line}");
        }
    }
}

/// Issue #120: what the rules write as a constant and the program changes
/// (a class attribute the rules cannot keep as state, a module constant
/// through the module as a value or `globals()`) stops before any model
/// call (an empty replay folder: a call would fail). A conversion that keeps the first value builds and
/// would count as complete. The other marks of such code (`setattr()` on
/// an instance) do not stop, and `--skeleton-only` still writes the
/// skeleton with the mark as a note.
#[test]
fn constants_the_program_changes_stop_before_any_model_call() {
    let _serial = serial();
    let class = "class Config:\n    MODE = 1\n\n\n";
    let main = "\n\nif __name__ == \"__main__\":\n    setup()\n    print(MODE)\n";
    let why = "뼈대가 상수로 쓰는 값(클래스 속성, 모듈 상수)을 바꾸거나";
    for (what, setup, line) in [
        (
            "a class attribute of two types",
            "    Config.MODE = \"five\"",
            "main.py:10: class attribute set outside its class body (the rules make class attributes constants): Config.MODE = \"five\"",
        ),
        (
            "an object's class",
            "    type(Config()).MODE = 5",
            "main.py:10: class attribute set through type(..) or __class__ (the rules make class attributes constants): type(Config()).MODE = 5",
        ),
        (
            "setattr on a class",
            "    setattr(Config, \"MODE\", 5)",
            "main.py:10: class attribute set outside its class body (the rules make class attributes constants): setattr(Config, \"MODE\", 5)",
        ),
        (
            "a module as a value",
            "    m = consts; m.MODE = 5",
            "main.py:10: project module used as a value (its constants could change where the rules cannot see): m = consts; m.MODE = 5",
        ),
        (
            "globals()",
            "    globals()[\"MODE\"] = 5",
            "main.py:10: module global set through globals() (the rules make module constants constants): globals()[\"MODE\"] = 5",
        ),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let replay = dir.path().join("empty-replay");
        fs::create_dir_all(&replay).unwrap();
        let text = format!(
            "import consts\n\nMODE = consts.MODE\n\n{class}def setup() -> None:\n{setup}\n{main}"
        );
        let (code, stdout, report) = convert_python(
            dir.path(),
            &[("main.py", &text), ("consts.py", "MODE = 1\n")],
            &["--replay".as_ref(), replay.as_os_str()],
        );
        assert_eq!(code, Some(1), "{what}: {stdout}");
        assert!(stdout.contains(why), "{what}: {stdout}");
        assert!(
            !stdout.contains("녹화된 응답이 없습니다"),
            "{what}: {stdout}"
        );
        assert_eq!(report["llm"]["calls"], 0, "{what}");
        assert_eq!(
            report["constants_changed"],
            serde_json::json!([line]),
            "{what}"
        );
        assert!(
            report["stopped"].as_str().unwrap().starts_with(why),
            "{what}: {report}"
        );
    }

    let text = format!("{class}def setup() -> None:\n    setattr(Config(), \"MODE\", 5)\n");
    let dir = tempfile::tempdir().unwrap();
    let replay = dir.path().join("empty-replay");
    fs::create_dir_all(&replay).unwrap();
    let (code, stdout, report) = convert_python(
        dir.path(),
        &[("main.py", &text)],
        &["--replay".as_ref(), replay.as_os_str()],
    );
    assert_eq!(code, Some(1), "{stdout}");
    assert!(stdout.contains("녹화"), "asked for a function: {stdout}");
    assert!(report.get("constants_changed").is_none(), "{report}");

    let text = format!("{class}def setup() -> None:\n    Config.MODE = \"five\"\n");
    let dir = tempfile::tempdir().unwrap();
    let target = shared_target("convert-python-stops");
    let (code, stdout, report) = convert_python(
        dir.path(),
        &[("main.py", &text)],
        &[
            "--skeleton-only".as_ref(),
            "--target-dir".as_ref(),
            target.as_os_str(),
        ],
    );
    assert_eq!(code, Some(0), "{stdout}");
    assert!(report.get("stopped").is_none(), "{report}");
    assert!(
        report["notes"]
            .to_string()
            .contains("class attribute set outside its class body"),
        "{report}"
    );
}

/// Issue #182: ordinary small programs go on to the model (an empty replay
/// folder: the first call is refused): numbers given out by a class
/// attribute, a compiled pattern with a `$`, a counter in a module
/// variable. Each with one thing more that the rules cannot see through
/// stops as before: a subclass, a group in a repeat, a copy of the
/// variable in another module. So does a value that a function reads and
/// that stands between a name set inside a loop and its use (issue #294),
/// and such a name that a function reads (issue #315).
#[test]
fn counters_and_compiled_patterns_reach_the_model() {
    let _serial = serial();
    let account = "class Account:\n    count = 1000\n\n    @classmethod\n    def number(cls) -> int:\n        cls.count += 1\n        return cls.count\n\n\nprint(Account.number())\n";
    let line = "import re\n\nLINE = re.compile(r\"^(\\d{2}):(\\d{2})\\s*(.*)$\")\n\n\ndef read(text: str) -> int:\n    m = LINE.match(text)\n    return int(m.group(1)) if m else 0\n\n\nprint(read(\"12:30 a\"), LINE.sub(\"\", \"x\"))\n";
    let state = "total = 0\n\n\ndef add(n: int) -> int:\n    global total\n    total += n\n    return total\n";
    let child = format!("{account}\n\nclass Child(Account):\n    pass\n");
    let repeat = line.replace("(.*)$", "(?:(\\w)-)*$");
    let asks = "for n in range(3):\n    last = n\n\nname = input()\n\n\ndef show() -> None:\n    print(name)\n\n\nshow()\n";
    let between = format!("{asks}print(last)\n");
    let inside = asks.replace("print(name)", "print(name, last)");
    for (what, files, stopped) in [
        ("a class attribute", vec![("main.py", account)], None),
        (
            "with a subclass",
            vec![("main.py", &*child)],
            Some("constants_changed"),
        ),
        ("a pattern", vec![("main.py", line)], None),
        (
            "with a group in a repeat",
            vec![("main.py", &*repeat)],
            Some("regex_outside_v1"),
        ),
        (
            "a module variable",
            vec![
                ("main.py", "from state import add\n\nprint(add(2))\n"),
                ("state.py", state),
            ],
            None,
        ),
        (
            "copied by an import",
            vec![
                (
                    "main.py",
                    "from state import add, total\n\nprint(add(2), total)\n",
                ),
                ("state.py", state),
            ],
            Some("constants_changed"),
        ),
        ("a value that is asked", vec![("main.py", asks)], None),
        (
            "between a name and its use",
            vec![("main.py", &*between)],
            Some("names_inside_statements"),
        ),
        (
            "a name that a function reads",
            vec![("main.py", &*inside)],
            Some("names_inside_statements"),
        ),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let replay = dir.path().join("empty-replay");
        fs::create_dir_all(&replay).unwrap();
        let (code, stdout, report) = convert_python(
            dir.path(),
            &files,
            &["--replay".as_ref(), replay.as_os_str()],
        );
        assert_eq!(code, Some(1), "{what}: {stdout}");
        assert_eq!(
            stdout.contains("녹화된 응답이 없습니다"),
            stopped.is_none(),
            "{what}: {stdout}"
        );
        for key in [
            "constants_changed",
            "regex_outside_v1",
            "names_inside_statements",
        ] {
            assert_eq!(
                report.get(key).map(|found| found.as_array().unwrap().len()),
                (stopped == Some(key)).then_some(1),
                "{what}: {report}"
            );
        }
    }
}

/// Issue #135: a string with an unpaired surrogate stops `convert` with
/// the reason and the place, with `--skeleton-only` too (the skeleton
/// could not hold the value): exit code 1 and no crate.
#[test]
fn an_unpaired_surrogate_stops_the_skeleton_too() {
    let _serial = serial();
    let text = "BAD = \"\\ud800\"\n\n\ndef f(x: int) -> int:\n    return x + 1\n";
    for skeleton_only in [true, false] {
        let dir = tempfile::tempdir().unwrap();
        let replay = dir.path().join("empty-replay");
        fs::create_dir_all(&replay).unwrap();
        let args: Vec<&std::ffi::OsStr> = if skeleton_only {
            vec!["--skeleton-only".as_ref()]
        } else {
            vec!["--replay".as_ref(), replay.as_os_str()]
        };
        let (code, stdout, report) = convert_python(dir.path(), &[("main.py", text)], &args);
        assert_eq!(code, Some(1), "{stdout}");
        let why = "짝 없는 서러게이트(U+D800~U+DFFF)가 든 문자열이나";
        assert!(stdout.contains(why), "{stdout}");
        assert!(
            report["stopped"].as_str().unwrap().starts_with(why),
            "{report}"
        );
        assert_eq!(
            report["unpaired_surrogates"],
            serde_json::json!([
                "main.py:1: unpaired surrogate in a string (a Rust String cannot hold it): BAD = \"\\ud800\""
            ])
        );
        assert_eq!(report["llm"]["calls"], 0);
        assert!(!dir.path().join("out/src").exists(), "a crate was written");
    }
}

/// Issue #271: names of standard modules and packages the converted program
/// would not have, project modules that are not in `src`, code made while
/// the program runs and dropped constructs stop `convert` before any model
/// call (an empty replay folder: a call would fail). Each name has one line
/// with its first three places and the number of the rest, each kind one
/// reason, and the report every place.
#[test]
fn what_the_converted_program_would_not_have_stops_before_any_model_call() {
    let _serial = serial();
    let dir = tempfile::tempdir().unwrap();
    // A module beside `src` is the project's, not a package.
    fs::create_dir_all(dir.path().join("project/shop")).unwrap();
    let main = "import click\nimport random as r\nfrom datetime import datetime\n\nfrom shop.cart import total\nimport store\nfrom . import gone\n\n\ndef log(f):\n    return f\n\n\n@log\ndef roll() -> int:\n    return r.randint(1, 6) + r.randint(1, 6)\n\n\ndef three() -> None:\n    r.randint(1, 1)\n    r.randint(1, 2)\n    r.randint(1, 3)\n\n\nif __name__ == \"__main__\":\n    three()\n    click.echo(datetime.now())\n    click.echo(datetime.now())\n    print(eval(\"1\"), roll(), total(), store.now())\n";
    let store =
        "from datetime import datetime\n\n\ndef now() -> str:\n    return str(datetime.now())\n";
    let files = [("main.py", main), ("store.py", store)];
    let replay = dir.path().join("empty-replay");
    fs::create_dir_all(&replay).unwrap();
    let (code, stdout, report) = convert_python(
        dir.path(),
        &files,
        &["--replay".as_ref(), replay.as_os_str()],
    );
    assert_eq!(code, Some(1), "{stdout}");
    assert!(!stdout.contains("녹화된 응답이 없습니다"), "{stdout}");
    let lines: Vec<&str> = stdout
        .lines()
        .filter_map(|l| l.strip_prefix("  범위 밖  "))
        .collect();
    assert_eq!(
        lines,
        [
            "random.randint: main.py:16, main.py:20, main.py:21 외 1곳",
            "datetime.datetime.now: main.py:27, main.py:28, store.py:5",
            "click.echo: main.py:27, main.py:28",
            ".gone: main.py:7",
            "shop.cart.total: main.py:29",
            "eval: main.py:29",
            "@log: main.py:14",
        ]
    );
    let stopped = report["stopped"].as_str().unwrap();
    for why in [
        "런타임에 없는 표준 모듈의 이름",
        "외부 패키지를 써서",
        "src가 프로그램을 실행하는 폴더가 맞는지",
        "실행 중에 만드는 코드",
        "빠져도 컴파일 오류로 드러나지 않는 구문",
    ] {
        assert_eq!(stopped.matches(why).count(), 1, "{why}: {stopped}");
        assert!(stdout.contains(why), "{why}: {stdout}");
    }
    assert_eq!(report["llm"]["calls"], 0);
    let uses = report["outside_uses"].as_array().unwrap();
    assert_eq!(uses.len(), lines.len(), "{report}");
    assert_eq!(
        uses[0],
        serde_json::json!({
            "kind": "standard",
            "name": "random.randint",
            "places": ["main.py:16", "main.py:20", "main.py:21", "main.py:22"],
        })
    );
    assert_eq!(uses[4]["kind"], "project_module", "{report}");
}

/// The controls of the test above: what only code that nothing reaches
/// uses, an import nothing reads and what the runtime has go on to the
/// model, and `--skeleton-only` writes the skeleton and says in a note what
/// the real conversion would stop for.
#[test]
fn what_nothing_reaches_goes_on_to_the_model() {
    let _serial = serial();
    let unused = "import os\nimport random\nimport tkinter\n\n\ndef never() -> int:\n    return random.randint(1, 6)\n\n\ndef here() -> str:\n    return os.getcwd()\n\n\nif __name__ == \"__main__\":\n    print(here())\n";
    let dir = tempfile::tempdir().unwrap();
    let replay = dir.path().join("empty-replay");
    fs::create_dir_all(&replay).unwrap();
    let (_, stdout, report) = convert_python(
        dir.path(),
        &[("main.py", unused)],
        &["--replay".as_ref(), replay.as_os_str()],
    );
    assert!(stdout.contains("녹화된 응답이 없습니다"), "{stdout}");
    assert!(!stdout.contains("범위 밖  "), "{stdout}");
    assert!(report.get("outside_uses").is_none(), "{report}");

    let dir = tempfile::tempdir().unwrap();
    let used = unused.replace("print(here())", "print(here(), never())");
    let (_, stdout, report) = convert_python(
        dir.path(),
        &[("main.py", used.as_str())],
        &["--skeleton-only".as_ref()],
    );
    let notes: Vec<&str> = report["notes"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|n| n.as_str())
        .filter(|n| n.contains("실제 변환은"))
        .collect();
    assert_eq!(
        notes,
        [
            "random.randint: main.py:7: 변환한 프로그램에 없는 것이라 실제 변환은 모델을 부르지 않고 멈춥니다"
        ],
        "{stdout}"
    );
    assert!(dir.path().join("out/src/main.rs").exists(), "{stdout}");
}

/// Issue #271: what only computes goes on to the model, with the note of
/// its import. A function the runtime has, but that came with a star, stops
/// with a sentence of its own: not that the runtime does not have it.
#[test]
fn what_only_computes_goes_on_and_a_star_import_has_its_own_reason() {
    let _serial = serial();
    let heap = "import heapq\nimport operator\n\n\ndef first(h: list[int]) -> int:\n    heapq.heapify(h)\n    return operator.add(h[0], 1)\n\n\nif __name__ == \"__main__\":\n    print(first([2, 1]))\n";
    let star =
        "from common import *\n\nif __name__ == \"__main__\":\n    print(os.path.exists(\"a\"))\n";
    let missing = "런타임에 없는 표준 모듈의 이름";
    let own = "쓰는 파일에서 직접 import os, import time으로";
    for (files, stops) in [
        (vec![("main.py", heap)], false),
        (vec![("main.py", star), ("common.py", "import os\n")], true),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let replay = dir.path().join("empty-replay");
        fs::create_dir_all(&replay).unwrap();
        let (code, stdout, report) = convert_python(
            dir.path(),
            &files,
            &["--replay".as_ref(), replay.as_os_str()],
        );
        assert_eq!(code, Some(1), "{stdout}");
        assert_eq!(
            stdout.contains("녹화된 응답이 없습니다"),
            !stops,
            "{stdout}"
        );
        assert!(!stdout.contains(missing), "{stdout}");
        assert_eq!(stdout.contains(own), stops, "{stdout}");
        let uses = report.get("outside_uses");
        assert_eq!(uses.is_some(), stops, "{report}");
        if let Some(uses) = uses {
            assert_eq!(
                *uses,
                serde_json::json!([{
                    "kind": "star_import",
                    "name": "os.path.exists",
                    "places": ["main.py:4"],
                }])
            );
        }
    }
}

/// Issues #229 and #315: a name of a standard module that the program gives
/// another value, two functions of one name in a file, and an alias with the
/// name of the class in it, stop before any model call, each with its place.
/// The skeleton is made before the stop, so an alias left with only itself
/// inside has to end there too. A package that hands on the names of
/// its files goes on: it stopped as an answer of the frontend that the
/// reader does not take.
#[test]
fn a_replaced_standard_name_and_a_name_defined_twice_stop() {
    let _serial = serial();
    let replaced = "import json\n\n\ndef own(x: object) -> str:\n    return \"\"\n\n\njson.dumps = own\nprint(json.dumps(1))\n";
    let twice = "def size(x: int) -> int:\n    return x\n\n\ndef size(x: int) -> int:\n    return x + 1\n\n\nprint(size(1))\n";
    let alias = "from dataclasses import dataclass, field\nfrom typing import Optional\n\n\n@dataclass\nclass A:\n    names: list = field(default_factory=list)\n\n\nA = Optional[A]\n\n\ndef first(rows: list[A], a: A) -> A:\n    return rows[0] if rows else a\n\n\nprint(first([], None))\n";
    let main = "from zoo import Dog\n\n\nclass Pup(Dog):\n    pass\n\n\ndef name(d: Dog) -> str:\n    return d.name\n\n\nprint(name(Pup(\"a\")))\n";
    let dog = "class Dog:\n    def __init__(self, name: str) -> None:\n        self.name = name\n";
    let uses = serde_json::json!([{
        "kind": "construct", "name": "json.dumps = ..", "places": ["main.py:8"],
    }]);
    let names = serde_json::json!([
        "main.py:5: module name defined twice (size): def size(x: int) -> int:"
    ]);
    let aliases = serde_json::json!(["main.py:10: module name defined twice (A): A = Optional[A]"]);
    for (files, why, key, listed) in [
        (
            vec![("main.py", replaced)],
            "표준 모듈의 이름을 바꾸는 대입",
            "outside_uses",
            Some(uses),
        ),
        (
            vec![("main.py", twice)],
            "같은 이름의 함수, 클래스, 값을 두 번 정해",
            "names_defined_twice",
            Some(names),
        ),
        (
            vec![("main.py", alias)],
            "같은 이름의 함수, 클래스, 값을 두 번 정해",
            "names_defined_twice",
            Some(aliases),
        ),
        (
            vec![
                ("main.py", main),
                ("zoo/__init__.py", "from .dog import Dog\n"),
                ("zoo/dog.py", dog),
            ],
            "녹화된 응답이 없습니다",
            "names_defined_twice",
            None,
        ),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let replay = dir.path().join("empty-replay");
        fs::create_dir_all(&replay).unwrap();
        let (code, stdout, report) = convert_python(
            dir.path(),
            &files,
            &["--replay".as_ref(), replay.as_os_str()],
        );
        assert_eq!(code, Some(1), "{stdout}");
        assert!(stdout.contains(why), "{why}: {stdout}");
        assert_eq!(
            stdout.contains("녹화된 응답이 없습니다"),
            listed.is_none(),
            "{stdout}"
        );
        assert_eq!(report.get(key), listed.as_ref(), "{report}");
    }
}

/// Issue #271: a TypeScript member name with half a character is another
/// name in the skeleton, and compiles; it stops before any model call. The
/// prompt of code shows its own file, so what the members of an enum of
/// another file are is said beside the code that names them, and beside no
/// other.
#[test]
fn half_character_names_stop_and_enum_values_of_other_files_reach_the_prompt() {
    let _serial = serial();
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("scores");
    fs::create_dir_all(project.join("src")).unwrap();
    fs::write(
        project.join("src/result.ts"),
        "export enum MatchResult { HomeWin = \"H\", AwayWin = \"A\", Draw = \"D\" }\nexport enum Level { Low, High = 5, \"odd one\", Now = Date.now() }\nexport function low(): Level {\n  return Level.Low;\n}\n",
    )
    .unwrap();
    let main = "import { MatchResult as Result, Level, low } from \"./result.ts\";\n\nexport function won(r: Result): boolean {\n  return r === Result.HomeWin || r === Result[\"AwayWin\"] || r === Result.HomeWin;\n}\n\nexport function levels(): number {\n  return Object.keys(Level).length;\n}\n\nexport function draw(r: Result): Result {\n  return r;\n}\n\nconsole.log(`${won(draw(Result.Draw))} ${levels()} ${low()}`);\n";
    fs::write(project.join("src/main.ts"), main).unwrap();
    let input = convert::read_input(&project, None).unwrap();
    let skeleton = rustport::skeleton::generate(&input.program, &input.package);
    let hints = |id: &str| -> Vec<String> {
        let slot = skeleton.slots.iter().find(|s| s.id == id);
        slot.unwrap_or_else(|| panic!("{id}: {:?}", skeleton.slots))
            .hints
            .clone()
    };
    assert_eq!(
        hints("main_ts::won"),
        [
            "Of the enum `MatchResult` of `result.ts`, `Result.HomeWin` is \"H\", `Result[\"AwayWin\"]` is \"A\"."
        ]
    );
    // The enum itself: every member but the one computed at run time.
    assert_eq!(
        hints("main_ts::levels"),
        [
            "Of the enum `Level` of `result.ts`, `Level.Low` is 0, `Level.High` is 5, `Level[\"odd one\"]` is 6."
        ]
    );
    // Code of the module itself, one that names nothing of an enum but its
    // type, and one that names an enum of its own file.
    assert_eq!(
        hints("main_ts::module_init"),
        ["Of the enum `MatchResult` of `result.ts`, `Result.Draw` is \"D\"."]
    );
    assert_eq!(hints("main_ts::draw"), Vec::<String>::new());
    assert_eq!(hints("result::low"), Vec::<String>::new());

    fs::write(
        project.join("src/main.ts"),
        "interface Row { \"\\uD800\": number }\n\nexport function f(r: Row): number {\n  return Object.keys(r).length;\n}\n\nconsole.log(f({ \"\\uD800\": 1 }));\n",
    )
    .unwrap();
    let replay = dir.path().join("empty-replay");
    fs::create_dir_all(&replay).unwrap();
    let out = dir.path().join("out");
    let run = rustport()
        .arg("convert")
        .arg(&project)
        .arg("--out")
        .arg(&out)
        .arg("--replay")
        .arg(&replay)
        .current_dir(repo())
        .output()
        .unwrap();
    let stdout = stdout_text(&run);
    assert_eq!(
        run.status.code(),
        Some(1),
        "{stdout}\n{}",
        stderr_text(&run)
    );
    assert!(
        stdout.contains("멈춘 이유: 짝 없는 서러게이트가 든 멤버 이름이 있어"),
        "{stdout}"
    );
    let report: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(out.join("rustport-report.json")).unwrap())
            .unwrap();
    assert_eq!(report["llm"]["calls"], 0);
    let names = report["half_a_character_names"].as_array().unwrap();
    assert!(
        names[0]
            .as_str()
            .unwrap()
            .starts_with("main.ts:1: member name with half a character"),
        "{report}"
    );
}

/// A C program that calls a standard function the runtime does not have
/// (`time`) stops before any model call (an empty replay folder: a call
/// would fail), with the call in the report; a project function named
/// like one (`random` here) is the project's and does not stop anything,
/// and `rand` is in the runtime.
#[test]
fn c_standard_functions_outside_the_runtime_stop_before_any_model_call() {
    let _serial = serial();
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("dice");
    fs::create_dir_all(project.join("src")).unwrap();
    fs::write(
        project.join("src/main.c"),
        "#include <stdio.h>\n#include <stdlib.h>\n#include <time.h>\nstatic int random(void) { return 3; }\n\nint main(void)\n{\n    srand((unsigned)time(NULL));\n    printf(\"%d %d %d\\n\", rand() % 6, random(), scanf(\"%p\", NULL));\n    return 0;\n}\n",
    )
    .unwrap();
    let replay = dir.path().join("empty-replay");
    fs::create_dir_all(&replay).unwrap();
    let out = dir.path().join("out");
    let run = rustport()
        .args(["convert"])
        .arg(&project)
        .args(["--out"])
        .arg(&out)
        .arg("--replay")
        .arg(&replay)
        .current_dir(repo())
        .output()
        .unwrap();
    let stdout = stdout_text(&run);
    assert_eq!(
        run.status.code(),
        Some(1),
        "{stdout}\n{}",
        stderr_text(&run)
    );
    assert!(
        stdout.contains("C 런타임에 없는 표준 함수가 있어 모델을 부르지 않고 멈췄습니다"),
        "{stdout}"
    );
    assert!(!stdout.contains("녹화된 응답이 없습니다"), "{stdout}");
    let report: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(out.join("rustport-report.json")).unwrap())
            .unwrap();
    assert_eq!(report["llm"]["calls"], 0);
    let listed: Vec<&str> = report["std_functions_outside_v1"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| l.as_str().unwrap())
        .collect();
    assert_eq!(listed.len(), 2, "{listed:?}");
    assert!(listed[0].contains("main.c:8:") && listed[0].contains("(time)"));
    assert!(listed[1].contains("main.c:9:") && listed[1].contains("(scanf with %p)"));
    assert!(
        report["file_operations_outside_v1"]
            .as_array()
            .unwrap()
            .is_empty()
    );
}

/// Stage 4B: everything the Go frontend lists is outside the Go range
/// (`docs/convert-go.md`) and stops before any model call, a file
/// operation under its own name as for the other languages and the rest
/// (a goroutine here) as `go_outside_range`. Needs Go 1.27.
#[test]
fn go_constructs_outside_the_range_stop_before_any_model_call() {
    let _serial = serial();
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("spin");
    fs::create_dir_all(project.join("src")).unwrap();
    fs::write(project.join("src/go.mod"), "module spin\n\ngo 1.27\n").unwrap();
    fs::write(
        project.join("src/main.go"),
        r#"package main

import (
	"fmt"
	"os"
)

func main() {
	done := 0
	go func() { done++ }()
	_ = os.Remove("x")
	fmt.Println(done)
	fmt.Println(os.Getpagesize() > 0)
}
"#,
    )
    .unwrap();
    let replay = dir.path().join("empty-replay");
    fs::create_dir_all(&replay).unwrap();
    let out = dir.path().join("out");
    let run = rustport()
        .args(["convert"])
        .arg(&project)
        .args(["--out"])
        .arg(&out)
        .arg("--replay")
        .arg(&replay)
        .current_dir(repo())
        .output()
        .unwrap();
    let stdout = stdout_text(&run);
    assert_eq!(
        run.status.code(),
        Some(1),
        "{stdout}\n{}",
        stderr_text(&run)
    );
    assert!(
        stdout.contains("Go 변환 범위 밖 구문이 있어 모델을 부르지 않고 멈췄습니다"),
        "{stdout}"
    );
    assert!(!stdout.contains("녹화된 응답이 없습니다"), "{stdout}");
    let report: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(out.join("rustport-report.json")).unwrap())
            .unwrap();
    assert_eq!(report["llm"]["calls"], 0);
    let listed = |key: &str| -> Vec<String> {
        report[key]
            .as_array()
            .unwrap_or_else(|| panic!("{key}: {report}"))
            .iter()
            .map(|l| l.as_str().unwrap().to_string())
            .collect()
    };
    let go = listed("go_outside_range");
    assert_eq!(go.len(), 2, "{go:?}");
    assert!(go[0].starts_with("main.go:10: goroutine"), "{go:?}");
    let files = listed("file_operations_outside_v1");
    assert_eq!(files.len(), 1, "{files:?}");
    assert!(
        files[0].starts_with("main.go:11: file operation outside the v1 range"),
        "{files:?}"
    );
    // Issue #76: a standard function the runtime lacks is a Go entry with
    // the Go reason only, not also the C runtime's, and listed once.
    assert!(
        go[1].starts_with(
            "main.go:13: standard library function outside the v1 runtime (os.Getpagesize)"
        ),
        "{go:?}"
    );
    assert!(report.get("std_functions_outside_v1").is_none(), "{report}");
    assert_eq!(
        report["stopped"],
        "v1에서 옮기지 못하는 파일 작업이 있어 모델을 부르지 않고 멈췄습니다(파일 지우기, 이름 바꾸기, 복사 등은 v1 범위 밖); Go 변환 범위 밖 구문이 있어 모델을 부르지 않고 멈췄습니다(고루틴, 채널, 런타임에 없는 패키지와 함수, 뼈대가 둘 수 없는 패키지 변수 등, docs/convert-go.md)"
    );
    assert_eq!(
        stdout.matches("범위 밖  main.go:13:").count(),
        1,
        "{stdout}"
    );
    assert!(!stdout.contains("docs/convert-c.md"), "{stdout}");
}

/// Issue #344: what the Java frontend lists, what the rules cannot write and
/// what the runtime does not have yet stop even `--skeleton-only`, each with
/// its place (`docs/convert-java.md`). Needs a JDK, as the frontend does.
#[test]
fn java_constructs_outside_the_range_stop_before_a_skeleton() {
    let _serial = serial();
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("spin");
    fs::create_dir_all(project.join("src")).unwrap();
    fs::write(
        project.join("src/Main.java"),
        r#"import java.io.IOException;
import java.nio.file.Files;
import java.nio.file.Path;
public class Main {
    enum Op {
        ADD { int uses; int apply(int a) { return a + ++uses; } };
        abstract int apply(int a);
    }
    public static void main(String[] args) throws IOException {
        new Thread(() -> System.out.println("x")).start();
        System.out.println(Math.sin(Op.ADD.apply(1)));
        Files.delete(Path.of("x"));
    }
}
"#,
    )
    .unwrap();
    let out = dir.path().join("out");
    let run = rustport()
        .args(["convert"])
        .arg(&project)
        .args(["--skeleton-only", "--out"])
        .arg(&out)
        .current_dir(repo())
        .output()
        .unwrap();
    let stdout = stdout_text(&run);
    assert_eq!(
        run.status.code(),
        Some(1),
        "{stdout}\n{}",
        stderr_text(&run)
    );
    assert!(!out.join("Cargo.toml").exists());
    let report: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(out.join("rustport-report.json")).unwrap())
            .unwrap();
    assert_eq!(report["llm"]["calls"], 0);
    // Each once: what has a list of its own in every language is not here too.
    assert_eq!(
        report["java_outside_range"],
        serde_json::json!([
            r#"Main.java:10: threads and the running JVM (java.lang.Thread): new Thread(() -> System.out.println("x")).start();"#,
            "Main.java:6: a constant of the enum Main.Op with fields of its own: ADD { int uses; int apply(int a) { return a + ++uses; } };",
            "Main.java:11: the JVM runtime has no java.lang.Math.sin(double): System.out.println(Math.sin(Op.ADD.apply(1)));",
        ])
    );
    assert_eq!(
        report["file_operations_outside_v1"],
        serde_json::json!([
            r#"Main.java:12: file operation outside the v1 range (java.nio.file.Files.delete(Path)): Files.delete(Path.of("x"));"#
        ])
    );
    assert_eq!(
        report["stopped"],
        "v1에서 옮기지 못하는 파일 작업이 있어 모델을 부르지 않고 멈췄습니다(파일 지우기, 이름 바꾸기, 복사 등은 v1 범위 밖); Java 변환 범위 밖 구문이 있어 모델을 부르지 않고 멈췄습니다(스레드, 리플렉션, 런타임에 아직 없는 JDK 멤버, 규칙이 뼈대로 쓰지 못하는 타입 등, docs/convert-java.md)"
    );
}

/// A Java program within the range becomes a crate that `cargo check`
/// takes, with the runtime and `todo!()` for every body.
#[test]
fn the_skeleton_of_a_java_program_is_checked_in_the_sandbox() {
    let _serial = serial();
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("greeter");
    fs::create_dir_all(project.join("src/greet")).unwrap();
    fs::write(
        project.join("src/greet/Main.java"),
        "package greet;\n\npublic class Main {\n    record Name(String first, int times) {}\n    public static void main(String[] args) {\n        Name name = new Name(\"x\", 2);\n        System.out.println(name);\n    }\n}\n",
    )
    .unwrap();
    let out = dir.path().join("out");
    let run = rustport()
        .args(["convert"])
        .arg(&project)
        .args(["--skeleton-only", "--out"])
        .arg(&out)
        .arg("--target-dir")
        .arg(shared_target("convert-skeleton-java"))
        .current_dir(repo())
        .output()
        .unwrap();
    let stdout = stdout_text(&run);
    assert_eq!(
        run.status.code(),
        Some(0),
        "{stdout}\n{}",
        stderr_text(&run)
    );
    assert!(stdout.contains("cargo check 통과"), "{stdout}");
    let main = fs::read_to_string(out.join("src/main_java.rs")).unwrap();
    assert!(
        main.contains("pub struct Name {\n    pub first: jvm::JString,\n    pub times: i32,\n}"),
        "{main}"
    );
    assert!(out.join("src/jvm/string.rs").exists());
}

/// The recorded real conversion of the Go sample (stage 4B): replayed, it
/// makes a safe crate that passes every case with no hand edits, and the
/// code the model wrote reaches output, exit and files only through the
/// runtime. Needs Go 1.27, as the Go frontend does.
#[test]
fn the_recorded_go_conversion_replays_and_passes_every_case() {
    let _serial = serial();
    let dir = tempfile::tempdir().unwrap();
    // invstock has no reference crate to mark (`WITHOUT_REFERENCE`).
    let sample = dir.path().join("invstock");
    copy_dir(&repo().join("samples/go/invstock"), &sample);
    let out = dir.path().join("invstock-rs");
    let target = shared_target("convert-replay");
    let run = rustport()
        .arg("convert")
        .arg(&sample)
        .arg("--out")
        .arg(&out)
        .arg("--replay")
        .arg(repo().join("tests/replay/go-invstock"))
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
    let cases = fs::read_dir(repo().join("samples/go/invstock/cases"))
        .unwrap()
        .filter(|e| e.as_ref().unwrap().path().is_dir())
        .count();
    assert_eq!(report["complete"], true);
    assert_eq!(report["compare"]["passed"], cases);
    assert_eq!(report["compare"]["total"], cases);
    assert_eq!(report["unsafe_count"], 0);
    assert_eq!(report["counts"]["failed"], 0);
    assert_eq!(report["llm"]["replay"], true);
    let calls = report["llm"]["calls"].as_u64().unwrap();
    assert!(calls > 0 && calls <= 40, "{calls}");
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
    assert!(stdout_text(&compare).contains(&format!("결과: {cases}/{cases} 통과")));
    // The runtime is the fixed files; the code the model wrote runs no
    // program, defines no macro, includes no file, uses no unsafe and
    // reaches files and the standard streams only through the runtime.
    for (path, text) in rustport::skeleton::RUNTIME_GO {
        assert_eq!(&fs::read_to_string(out.join(path)).unwrap(), text, "{path}");
    }
    let main = fs::read_to_string(out.join("src/main.rs")).unwrap();
    assert!(main.contains("#![forbid(unsafe_code)]"));
    for name in ["main_go.rs", "stock.rs", "report.rs"] {
        let code = fs::read_to_string(out.join("src").join(name)).unwrap();
        for word in [
            "process",
            "Command",
            "macro_rules",
            "include",
            "unsafe",
            "extern",
            "std::fs",
            "std::io::std",
        ] {
            assert!(!code.contains(word), "{word} in {name}");
        }
        // Only the runtime's go::println! and go::fprintln!.
        for (i, _) in code.match_indices("println!") {
            let before = &code[..i];
            assert!(
                before.ends_with("go::") || before.ends_with("go::f"),
                "a std printing macro in {name}"
            );
        }
    }
}

#[test]
fn the_ledger_skeleton_passes_cargo_check() {
    let _serial = serial();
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
    let _serial = serial();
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
}

/// No committed recording (`tests/replay/*`, of whole and of partial
/// conversions) holds an answer from a reference folder, a home folder, a
/// temporary path or a login. A replay would not show it: only the prompt is
/// part of the key, and the answer and the other fields are not.
#[test]
fn committed_recordings_hold_no_reference_path_or_login() {
    let home = std::env::var("HOME").unwrap_or_default();
    let mut folders = std::collections::BTreeSet::new();
    for folder in fs::read_dir(repo().join("tests/replay")).unwrap() {
        let folder = folder.unwrap();
        let mut count = 0;
        for entry in fs::read_dir(folder.path()).unwrap() {
            let path = entry.unwrap().path();
            let text = fs::read_to_string(&path).unwrap();
            count += 1;
            for needle in [
                MARKER,
                "reference-rust",
                "reference-partial",
                "/home/",
                "/Users/",
                "/tmp/",
                ".cache/rustport",
                "sk-ant-",
                "accessToken",
                "refreshToken",
            ] {
                assert!(!text.contains(needle), "{needle} in {}", path.display());
            }
            if home.len() > 1 {
                assert!(!text.contains(&home), "{}", path.display());
            }
        }
        assert!(count > 0, "{}", folder.path().display());
        folders.insert(folder.file_name().to_string_lossy().into_owned());
    }
    for name in ["ts-ledger", "go-invstock", "partial-py-dupfind"] {
        assert!(folders.contains(name), "{name} in {folders:?}");
    }
}

#[test]
fn python_conversion_input_and_prompts_leave_out_the_reference_crate() {
    let _serial = serial();
    let dir = tempfile::tempdir().unwrap();
    let sample = marked(dir.path(), "samples/python/csvsum");
    let input = rustport::convert::read_input(&sample, None).unwrap();
    let files: Vec<&str> = input.sources.keys().map(String::as_str).collect();
    assert_eq!(files, ["aggregate.py", "main.py", "report.py"]);
    let skeleton = rustport::skeleton::generate(&input.program, &input.package);
    assert!(skeleton.is_python());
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
        assert!(!prompt.contains("TypeScript"), "{}", module.name);
    }
}

/// The stdout and the report of `convert --replay <replay>` on `project`,
/// with its exit code.
fn replayed(project: &Path, replay: &Path) -> (Option<i32>, String, serde_json::Value) {
    let out = project.with_extension("out");
    let run = rustport()
        .arg("convert")
        .arg(project)
        .args(["--model", "scripted", "--replay"])
        .arg(replay)
        .arg("--out")
        .arg(&out)
        .arg("--target-dir")
        .arg(shared_target("convert-shout"))
        .output()
        .unwrap();
    let report = fs::read_to_string(out.join("rustport-report.json"))
        .unwrap_or_else(|e| panic!("{e}: {}{}", stdout_text(&run), stderr_text(&run)));
    (
        run.status.code(),
        stdout_text(&run),
        serde_json::from_str(&report).unwrap(),
    )
}

/// Issue #271: a real conversion shows what the rules could not map before
/// it asks the model, and its last line counts the notes, also when every
/// case passes. Without a note nothing is added.
#[test]
fn a_conversion_shows_its_notes_before_the_model_and_counts_them_at_the_end() {
    let _serial = serial();
    let source =
        fs::read_to_string(repo().join("tests/fixtures/convert/shout/src/main.ts")).unwrap();
    let odd = "interface Table { [key: string]: number; total: number }\n";
    for noted in [true, false] {
        let dir = tempfile::tempdir().unwrap();
        let project = dir.path().join("shout");
        copy_dir(&repo().join("tests/fixtures/convert/shout"), &project);
        let text = format!("{}{source}", if noted { odd } else { "" });
        fs::write(project.join("src/main.ts"), text).unwrap();
        // The answers of a scripted model, recorded for the real command.
        let options = ConvertOptions {
            project: project.clone(),
            out: dir.path().join("recorded"),
            lang: None,
            model: "scripted".into(),
            record_llm: None,
            replay: None,
            target_dir: Some(shared_target("convert-shout")),
            skeleton_only: false,
        };
        let isolation = convert::isolation().unwrap();
        let input = convert::read_input(&project, None).unwrap();
        convert::prepare_out(&options.out).unwrap();
        let skeleton = rustport::skeleton::generate(&input.program, &input.package);
        let fill = format!("```rust\n{SHOUT_OK}\n\n{MAIN_OK}\n\n{MODULE_INIT}\n```");
        let recordings = dir.path().join("rec");
        assert!(
            rustport::verify::run_with(
                &input,
                &skeleton,
                &options,
                isolation,
                &Scripted::new(&[&fill]),
                Some(rustport::llm::ReplayBackend::new(&recordings)),
                rustport::fill::DEFAULT_LIMITS,
            )
            .unwrap()
        );

        let (code, stdout, report) = replayed(&project, &recordings);
        assert_eq!(code, Some(0), "{stdout}");
        assert!(stdout.contains("케이스: 2/2 통과\n"), "{stdout}");
        let notes: Vec<&str> = stdout
            .lines()
            .filter_map(|l| l.strip_prefix("  참고  "))
            .collect();
        assert_eq!(serde_json::json!(notes), report["notes"], "{stdout}");
        let last = stdout.lines().last().unwrap();
        let path = project.with_extension("out").join("rustport-report.json");
        let done = format!("변환 완료: {}", path.display());
        if noted {
            let note = "main.ts:1: 지원하지 않는 구문(interface member other than a property): [key: string]: number;";
            assert_eq!(notes, [note], "{stdout}");
            let filled = stdout.find("  채움  ").unwrap();
            assert!(stdout.find(note).unwrap() < filled, "{stdout}");
            assert_eq!(
                last,
                format!("{done} (참고 1개는 이 보고서의 notes에 있습니다)")
            );
        } else {
            assert_eq!(notes, Vec::<&str>::new(), "{stdout}");
            assert_eq!(last, done);
        }
    }
}

/// Issue #271: the real conversion shows at most 100 notes, as
/// `--skeleton-only` does, and says how many are left; a conversion that
/// stops counts them too.
#[test]
fn a_conversion_shows_a_hundred_notes_and_the_number_of_the_rest() {
    let _serial = serial();
    let source =
        fs::read_to_string(repo().join("tests/fixtures/convert/shout/src/main.ts")).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let empty = dir.path().join("empty-replay");
    fs::create_dir_all(&empty).unwrap();
    for (count, rest) in [
        (100, None),
        (101, Some("이 밖의 1개는 보고서의 notes에 있습니다")),
    ] {
        let project = dir.path().join(format!("p{count}"));
        copy_dir(&repo().join("tests/fixtures/convert/shout"), &project);
        let odd: String = (0..count)
            .map(|i| format!("interface T{i} {{ [key: string]: number; total: number }}\n"))
            .collect();
        fs::write(project.join("src/main.ts"), format!("{odd}{source}")).unwrap();
        let (code, stdout, report) = replayed(&project, &empty);
        assert_eq!(code, Some(1), "{stdout}");
        assert!(stdout.contains("녹화된 응답이 없습니다"), "{stdout}");
        assert_eq!(report["notes"].as_array().unwrap().len(), count);
        let shown: Vec<&str> = stdout
            .lines()
            .filter_map(|l| l.strip_prefix("  참고  "))
            .collect();
        assert_eq!(shown.len(), 100 + usize::from(rest.is_some()), "{stdout}");
        assert_eq!(shown.get(100).copied(), rest, "{stdout}");
        let last = stdout.lines().last().unwrap();
        assert!(last.starts_with("변환 미완료: "), "{last}");
        assert!(
            last.ends_with(&format!(" (참고 {count}개는 이 보고서의 notes에 있습니다)")),
            "{last}"
        );
    }
}

/// issue #35 (Momus on PR #34): a C project whose struct with a pointer
/// field lives in a header with no `.c` of its name. The loop asks for the
/// type in the header's own prompt, before the modules that include the
/// header, and again while an answer leaves it out; the modules then use
/// it and the crate builds. Needs clang.
#[test]
fn a_type_in_a_c_header_alone_is_asked_for_first_and_the_crate_builds() {
    let _serial = serial();
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("headers");
    copy_dir(&repo().join("tests/fixtures/c/headers"), &project);
    let options = ConvertOptions {
        project,
        out: dir.path().join("headers-rs"),
        lang: Some(rustport::lang::Lang::C),
        model: "scripted".into(),
        record_llm: None,
        replay: None,
        target_dir: Some(shared_target("convert-headers")),
        skeleton_only: false,
    };
    let isolation = convert::isolation().unwrap();
    let input = convert::read_input(&options.project, options.lang).unwrap();
    convert::prepare_out(&options.out).unwrap();
    let skeleton = rustport::skeleton::generate(&input.program, &input.package);
    let no_type = "```rust\nconst UNUSED: i32 = 0;\n```";
    let record = "```rust\n#[derive(Debug, Clone, Default)]\npub struct Record {\n    pub name: Vec<u8>,\n    pub hours: i32,\n}\n```";
    let parse = "```rust\nuse crate::types::Record;\n\npub fn parse_hours(s: &[u8]) -> i32 {\n    c::atoi(s)\n}\n\npub fn total_hours(list: &[Record], count: i32) -> i32 {\n    list.iter().take(count.max(0) as usize).map(|r| r.hours).sum()\n}\n```";
    let main = "```rust\nuse crate::types::Record;\n\npub fn main() -> i32 {\n    let list = vec![\n        Record { name: b\"a\".to_vec(), hours: 3 },\n        Record { name: b\"b\".to_vec(), hours: 4 },\n    ];\n    let n = total_hours(&list, 2) + parse_hours(b\"5\");\n    c::printf(b\"%d\\n\", &[Arg::Int(i64::from(n))]);\n    0\n}\n```";
    let backend = Scripted::new(&[no_type, record, parse, main]);
    let recordings = dir.path().join("rec");
    let complete = rustport::verify::run_with(
        &input,
        &skeleton,
        &options,
        isolation,
        &backend,
        Some(rustport::llm::ReplayBackend::new(&recordings)),
        rustport::fill::DEFAULT_LIMITS,
    )
    .unwrap();
    // The recording says what its prompts depended on (issue #35): the
    // frontend, and for C how many functions had c2rust's translation.
    let info: serde_json::Value = serde_json::from_str(
        &fs::read_to_string(recordings.join(rustport::verify::RECORDING_INFO)).unwrap(),
    )
    .unwrap();
    assert_eq!(info["frontend"], input.program.frontend.as_str(), "{info}");
    assert_eq!(
        info["c2rust_references"],
        skeleton.references.len(),
        "{info}"
    );
    let recorded = fs::read_dir(&recordings).unwrap().count();
    assert_eq!(recorded, 5, "four answers and the info");
    let report_text = fs::read_to_string(options.out.join("rustport-report.json")).unwrap();
    let prompts = backend.prompts.borrow().clone();
    assert_eq!(prompts.len(), 4, "{report_text}");
    assert!(prompts[0].contains("Write these types of src/types.rs, converted from `types.h`:"));
    assert!(prompts[0].contains("- type `Record` (C `struct record`)"));
    assert!(
        prompts[1].contains("C `struct record`의 Rust 타입 `Record`을 정의하지 않았습니다"),
        "{}",
        prompts[1]
    );
    assert!(prompts[2].contains("Write these functions of src/parse.rs"));
    assert!(prompts[2].contains("pub struct Record"));
    assert!(prompts[2].contains("C `types.h`:\n"));
    assert!(prompts[3].contains("Write these functions of src/main_c.rs"));
    let report: serde_json::Value = serde_json::from_str(&report_text).unwrap();
    assert_eq!(report["build_ok"], true, "{report:#}");
    assert_eq!(report["counts"]["failed"], 0, "{report:#}");
    assert!(complete, "{report:#}");
    let types = fs::read_to_string(options.out.join("src/types.rs")).unwrap();
    assert!(types.contains("pub struct Record"), "{types}");
}

/// Issue #184: a program that reads with `scanf`, `sscanf` and `getline`
/// and draws with `rand` after `srand` reaches the model. Its prompt
/// describes those functions, and an answer in safe Rust that calls them
/// passes the answer check and the build and prints what the C program
/// printed: the byte the header did not match, the lines after it from the
/// same buffer, the draws of the seed. Needs clang.
#[test]
fn a_c_program_that_scans_its_input_converts_and_passes_its_cases() {
    let _serial = serial();
    let dir = tempfile::tempdir().unwrap();
    let options = ConvertOptions {
        project: repo().join("tests/fixtures/skeleton/c-scan"),
        out: dir.path().join("c-scan-rs"),
        lang: None,
        model: "scripted".into(),
        record_llm: None,
        replay: None,
        target_dir: Some(shared_target("convert-headers")),
        skeleton_only: false,
    };
    let isolation = convert::isolation().unwrap();
    let input = convert::read_input(&options.project, options.lang).unwrap();
    convert::prepare_out(&options.out).unwrap();
    let skeleton = rustport::skeleton::generate(&input.program, &input.package);
    let backend = Scripted::new(&[SCAN_ANSWER]);
    let complete = rustport::verify::run_with(
        &input,
        &skeleton,
        &options,
        isolation,
        &backend,
        None,
        rustport::fill::DEFAULT_LIMITS,
    )
    .unwrap();
    let report: serde_json::Value = serde_json::from_str(
        &fs::read_to_string(options.out.join("rustport-report.json")).unwrap(),
    )
    .unwrap();
    let prompts = backend.prompts.borrow();
    assert_eq!(prompts.len(), 1, "{report:#}");
    for described in [
        "pub fn sscanf(s: &[u8], fmt: &[u8], places: &mut [In]) -> i32",
        "pub fn scanf(fmt: &[u8], places: &mut [In]) -> i32",
        "pub fn getline(line: &mut Vec<u8>, cap: &mut usize, f: &File) -> isize",
        "pub fn rand() -> i32",
        "pub fn srand(seed: u32)",
        "pub enum In<'a>",
    ] {
        assert!(
            prompts[0].contains(described),
            "{described}\n{}",
            prompts[0]
        );
    }
    assert!(!prompts[0].contains("pub fn fscanf("), "{}", prompts[0]);
    assert_eq!(report["compare"]["passed"], 2, "{report:#}");
    assert!(complete, "{report:#}");
}

/// Issue #316: a program with functions C runs by itself, around `main` and
/// around an `exit` in it, prints what the C program prints. The cases hold
/// what this machine's `cc` builds. Needs clang.
#[test]
fn a_c_program_with_constructors_converts_and_passes_its_cases() {
    const SOURCE: &str = "#include <stdio.h>
#include <stdlib.h>
static int step;
static void closing(void) __attribute__((destructor));
static void closing(void) { printf(\"closing %d\\n\", ++step); }
static void __attribute__((destructor(200))) closed(void) { printf(\"closed %d\\n\", ++step); }
static void later(void) { printf(\"later %d\\n\", ++step); }
static void bye(void) { atexit(later); printf(\"bye %d\\n\", ++step); }
__attribute__((constructor)) static void opened(void) { printf(\"opened %d\\n\", ++step); }
__attribute__((constructor(200))) static void opening(void)
{
    atexit(bye);
    printf(\"opening %d\\n\", ++step);
}
int main(int argc, char **argv)
{
    (void)argv;
    printf(\"main %d\\n\", ++step);
    if (argc > 1)
        exit(3);
    return 0;
}
";
    let step = |what: &str| {
        format!(
            "    let n = STEP_STATE.with_borrow_mut(|n| {{ *n += 1; *n }});\n    c::printf(b\"{what} %d\\n\", &[Arg::Int(i64::from(n))]);\n"
        )
    };
    let answer = format!(
        "```rust
pub(crate) fn closing() {{
{}}}

pub(crate) fn closed() {{
{}}}

fn later() {{
{}}}

fn bye() {{
    c::atexit(later);
{}}}

pub(crate) fn opened() {{
{}}}

pub(crate) fn opening() {{
    c::atexit(bye);
{}}}

pub fn main(argc: i32, argv: &[Vec<u8>]) -> i32 {{
{}    if argc > 1 {{
        c::exit(3);
    }}
    0
}}
```",
        step("closing"),
        step("closed"),
        step("later"),
        step("bye"),
        step("opened"),
        step("opening"),
        step("main"),
    );
    let _serial = serial();
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("startup");
    fs::create_dir_all(project.join("src")).unwrap();
    fs::write(project.join("src/main.c"), SOURCE).unwrap();
    fs::write(
        project.join("sample.toml"),
        "name = \"startup\"\nlang = \"c\"\ndescription = \"startup\"\n\n[original]\nbuild = [\"cc\", \"-O2\", \"-o\", \"{bin}\", \"{src}/main.c\"]\nrun = [\"{bin}\"]\n\n[rust]\nbin = \"startup\"\n",
    )
    .unwrap();
    let program = dir.path().join("program");
    let built = common::Run::new("cc")
        .args(["-O2", "-o"])
        .arg(&program)
        .arg(project.join("src/main.c"))
        .output()
        .unwrap();
    assert!(built.status.success(), "{}", stderr_text(&built));
    for (case, args, code) in [("returns", &[][..], 0), ("exits", &["now"][..], 3)] {
        let run = common::Run::new(&program).args(args).output().unwrap();
        assert_eq!(run.status.code(), Some(code), "{case}");
        assert_eq!(
            stdout_text(&run),
            "opening 1\nopened 2\nmain 3\nbye 4\nlater 5\nclosing 6\nclosed 7\n"
        );
        let expected = project.join("cases").join(case).join("expected");
        fs::create_dir_all(&expected).unwrap();
        fs::write(expected.join("stdout"), &run.stdout).unwrap();
        fs::write(expected.join("stderr"), &run.stderr).unwrap();
        fs::write(expected.join("exit_code"), format!("{code}\n")).unwrap();
        fs::write(
            project.join("cases").join(case).join("case.toml"),
            format!("args = {args:?}\n"),
        )
        .unwrap();
    }
    let options = ConvertOptions {
        project,
        out: dir.path().join("startup-rs"),
        lang: None,
        model: "scripted".into(),
        record_llm: None,
        replay: None,
        target_dir: Some(shared_target("convert-headers")),
        skeleton_only: false,
    };
    let isolation = convert::isolation().unwrap();
    let input = convert::read_input(&options.project, options.lang).unwrap();
    convert::prepare_out(&options.out).unwrap();
    let skeleton = rustport::skeleton::generate(&input.program, &input.package);
    let backend = Scripted::new(&[&answer]);
    let complete = rustport::verify::run_with(
        &input,
        &skeleton,
        &options,
        isolation,
        &backend,
        None,
        rustport::fill::DEFAULT_LIMITS,
    )
    .unwrap();
    let report: serde_json::Value = serde_json::from_str(
        &fs::read_to_string(options.out.join("rustport-report.json")).unwrap(),
    )
    .unwrap();
    let prompts = backend.prompts.borrow();
    assert_eq!(prompts.len(), 1, "{report:#}");
    assert!(
        prompts[0].contains("pub fn atexit(f: fn()) -> i32;"),
        "{}",
        prompts[0]
    );
    assert_eq!(report["compare"]["passed"], 2, "{report:#}");
    assert!(complete, "{report:#}");
}

/// Issue #316: two constructors without a priority have no order in C: the
/// conversion stops before any model call and says what to do.
#[test]
fn c_constructors_without_an_order_stop_before_any_model_call() {
    let _serial = serial();
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("startup");
    fs::create_dir_all(project.join("src")).unwrap();
    fs::write(
        project.join("src/main.c"),
        "__attribute__((constructor)) static void a(void) { }\n__attribute__((constructor)) static void b(void) { }\nint main(void) { return 0; }\n",
    )
    .unwrap();
    let replay = dir.path().join("empty-replay");
    fs::create_dir_all(&replay).unwrap();
    let out = dir.path().join("out");
    let run = rustport()
        .args(["convert"])
        .arg(&project)
        .args(["--out"])
        .arg(&out)
        .arg("--replay")
        .arg(&replay)
        .current_dir(repo())
        .output()
        .unwrap();
    let stdout = stdout_text(&run);
    assert_eq!(
        run.status.code(),
        Some(1),
        "{stdout}\n{}",
        stderr_text(&run)
    );
    assert!(
        stdout.contains("원본과 같은 순서나 인자로 부를 수 없어 모델을 부르지 않고 멈췄습니다"),
        "{stdout}"
    );
    let report: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(out.join("rustport-report.json")).unwrap())
            .unwrap();
    assert_eq!(report["llm"]["calls"], 0);
    let listed = report["run_by_itself_outside_v1"].as_array().unwrap();
    assert_eq!(listed.len(), 2, "{listed:?}");
    let first = listed[0].as_str().unwrap();
    assert!(
        first.starts_with("main.c:1:")
            && first.contains("(constructor a: C leaves the order of a, b open)"),
        "{first}"
    );
}

const SCAN_ANSWER: &str = r#"```rust
pub fn read_header(seats: &mut i32, seed: &mut u32) -> i32 {
    let got = c::stdin::scanf(
        b"seats = %d , seed = %u",
        &mut [c::In::I32(seats), c::In::U32(seed)],
    );
    i32::from(got == 2 && *seats > 0)
}

pub fn parse_guest(line: &[u8], g: &mut Guest) -> i32 {
    let mut used = 0;
    let got = c::sscanf(
        line,
        b" %15[^: ] : %u%n",
        &mut [
            c::In::Str(&mut g.name),
            c::In::U32(&mut g.weight),
            c::In::I32(&mut used),
        ],
    );
    i32::from(got == 2 && line.get(used as usize).is_none_or(|b| *b == 0))
}

pub fn main() -> i32 {
    let (mut seats, mut seed, mut bad) = (0, 0, 0);
    if read_header(&mut seats, &mut seed) == 0 {
        let next = Arg::Int(i64::from(c::getchar()));
        c::fprintf(&c::stderr(), b"bad header, next byte %d\n", &[next]);
        return 2;
    }
    c::srand(seed);
    let input = c::stdin();
    let (mut line, mut cap) = (Vec::new(), 0);
    let mut guests: Vec<Guest> = Vec::new();
    while guests.len() < 8 && c::stdin::getline(&mut line, &mut cap, &input) != -1 {
        if line.last() == Some(&b'\n') {
            line.pop();
        }
        if line.is_empty() {
            continue;
        }
        let mut guest = Guest { name: [0; 16], weight: 0, seat: 0 };
        if parse_guest(&line, &mut guest) != 0 {
            guest.seat = c::rand() % seats + 1;
            guests.push(guest);
        } else {
            c::printf(b"skipped: %s\n", &[Arg::Str(&line)]);
            bad += 1;
        }
    }
    for g in &guests {
        c::printf(
            b"%-15s %4u  seat %d\n",
            &[Arg::Str(&g.name), Arg::Int(i64::from(g.weight)), Arg::Int(i64::from(g.seat))],
        );
    }
    let draw = c::rand() % 1000;
    c::printf(
        b"%d guests, %d skipped, next draw %d\n",
        &[Arg::Int(guests.len() as i64), Arg::Int(bad), Arg::Int(i64::from(draw))],
    );
    i32::from(bad > 0)
}
```"#;

/// The bodies of `tests/fixtures/skeleton/asks-input`, written by hand.
const ASKS_INPUT: &str = r#"```rust
pub fn ask_count(label: &str) -> Result<i64, Exception> {
    loop {
        let text = py::input(&format!("{label}의 개수: "))?;
        match py::int_parse(&text) {
            Ok(count) => return Ok(count),
            Err(e) => py::print(&format!("다시: {}", e.message)),
        }
    }
}

pub fn ask_pair() -> Result<(i64, i64), Exception> {
    let words = py::split(&py::input("")?, None, -1)?;
    let mut numbers = Vec::new();
    for word in &words {
        numbers.push(py::int_parse(word)?);
    }
    match numbers[..] {
        [a, b] => Ok((a, b)),
        _ => Err(py::PyErr::value_error(format!(
            "not enough values to unpack (expected 2, got {})",
            numbers.len()
        ))
        .into()),
    }
}

pub fn ask_price() -> Result<f64, Exception> {
    Ok(py::float_parse(&py::input("가격 → ")?)?)
}

pub fn read_rest() -> Vec<String> {
    let mut lines = Vec::new();
    while let Ok(line) = py::input("") {
        lines.push(line);
    }
    lines
}

pub fn main() -> Result<(), Exception> {
    let title = py::rstrip(&py::sys::stdin().readline()?, Some("\n"));
    py::print(&format!("== {title}"));
    let count = ask_count(&title)?;
    let (a, b) = ask_pair()?;
    let price = ask_price()?;
    let total = (count * (a + b)) as f64 * price;
    py::print(&format!("{title}: {}", py::format(&total, ".2f")?));
    for line in read_rest() {
        py::print(&py::repr(&line));
    }
    Ok(())
}

pub fn main_guard() {
    if let Err(e) = main() {
        py::eprint(&format!("{}: {}", e.class_name(), e.message()));
        py::sys::exit(1);
    }
}
```"#;

/// Fills the Python project `tests/fixtures/skeleton/<name>` with
/// `answer`, written by hand, builds it, and compares it with the original
/// under CPython for each case: standard input, exit code and the last
/// line of standard error. The prompts are returned.
fn filled_by_hand_runs_like_the_original(
    name: &str,
    answer: &str,
    cases: &[(&str, i32, &str)],
) -> Vec<String> {
    let _serial = serial();
    let dir = tempfile::tempdir().unwrap();
    let project = repo().join("tests/fixtures/skeleton").join(name);
    let target = shared_target(&format!("convert-{name}"));
    let options = ConvertOptions {
        project: project.clone(),
        out: dir.path().join(format!("{name}-rs")),
        lang: Some(rustport::lang::Lang::Python),
        model: "scripted".into(),
        record_llm: None,
        replay: None,
        target_dir: Some(target.clone()),
        skeleton_only: false,
    };
    let isolation = convert::isolation().unwrap();
    let input = convert::read_input(&options.project, options.lang).unwrap();
    convert::prepare_out(&options.out).unwrap();
    let skeleton = rustport::skeleton::generate(&input.program, &input.package);
    let backend = Scripted::new(&[answer]);
    rustport::verify::run_with(
        &input,
        &skeleton,
        &options,
        isolation,
        &backend,
        None,
        rustport::fill::DEFAULT_LIMITS,
    )
    .unwrap();
    let report = fs::read_to_string(options.out.join("rustport-report.json")).unwrap();
    let report: serde_json::Value = serde_json::from_str(&report).unwrap();
    assert_eq!(report["build_ok"], true, "{report:#}");
    assert_eq!(report["counts"]["failed"], 0, "{report:#}");

    let program = target.join("release").join(&skeleton.package);
    for (stdin, code, error) in cases {
        let run = |program: &mut common::Run| {
            let mut spec = program
                .env("LC_ALL", "C.UTF-8")
                .spec(std::time::Duration::from_secs(60));
            spec.stdin = rustport::exec::Stdin::Bytes(stdin.as_bytes().to_vec());
            let out = rustport::exec::run(&spec).unwrap();
            let text = |bytes: &[u8]| String::from_utf8(bytes.to_vec()).unwrap();
            let last = text(&out.stderr).lines().last().unwrap_or("").to_string();
            (out.status.code(), text(&out.stdout), last)
        };
        let original = run(common::Run::new("python3").arg(project.join("src/main.py")));
        assert_eq!(original.0, Some(*code), "{stdin:?}: {original:?}");
        assert_eq!(original.2, *error, "{stdin:?}");
        let ours = run(&mut common::Run::new(&program));
        assert_eq!(ours, original, "{stdin:?}");
    }
    backend.prompts.into_inner()
}

const END_OF_INPUT: &str = "EOFError: EOF when reading a line";

/// Issue #250: a program that calls `input()` with and without a prompt,
/// next to `sys.stdin.readline()`, writes the same and ends the same as
/// under CPython: with all it asks for, with a number that is none, and
/// where the input ends early (`EOFError`, caught and not). The bodies are
/// written by hand, on the signatures the frontend's `EOFError` gives.
#[test]
fn a_program_that_asks_for_input_runs_like_the_original() {
    let no_int = "ValueError: invalid literal for int() with base 10: 'z'";
    let no_float = "ValueError: could not convert string to float: 'abc'";
    let prompts = filled_by_hand_runs_like_the_original(
        "asks-input",
        ASKS_INPUT,
        &[
            ("사과\n3\n1 2\n1.5\nx\r\n\ny", 0, ""),
            ("사과\nx3\n\n 4 \r\n1 2\n1e3\n", 0, ""),
            ("사과\n3\n1 z\n", 1, no_int),
            ("사과\n3\n1 2\nabc", 1, no_float),
            ("사과\nx", 1, END_OF_INPUT),
            ("사과\n3", 1, END_OF_INPUT),
            ("사과\n3\n1 2\n", 1, END_OF_INPUT),
            ("", 1, END_OF_INPUT),
        ],
    );
    assert_eq!(prompts.len(), 1);
    assert!(prompts[0].contains(rustport::fill::prompt::PY_INPUT));
}

/// The bodies of `tests/fixtures/skeleton/module-input`, written by hand.
const MODULE_INPUT: &str = r#"```rust
fn or_end<T>(value: Result<T, py::PyErr>) -> T {
    match value {
        Ok(value) => value,
        Err(e) => end(e.into()),
    }
}

fn end(e: Exception) -> ! {
    py::eprint(&format!("{}: {}", e.class_name(), e.message()));
    py::sys::exit(1)
}

impl Person {
    pub fn new(name: &str, age: i64) -> Self {
        Self {
            name: name.to_string(),
            age,
            answers: 0,
        }
    }

    pub fn answered(&mut self) {
        self.answers += 1;
    }
}

pub fn miles_to_km(miles: f64) -> f64 {
    miles / 0.621371
}

pub fn km_to_miles(km: f64) -> f64 {
    km * 0.621371
}

pub fn greet() {
    py::print(&format!("Hello, {} ({})", name(), age()));
}

pub fn init_value_of_name() -> String {
    or_end(py::input("Name: "))
}

pub fn init_value_of_age() -> i64 {
    or_end(py::int_parse(&or_end(py::input("Age: "))))
}

pub fn person() -> Person {
    Person::new(&name(), age())
}

pub fn init_value_of_choice() -> String {
    py::strip(&or_end(py::input("Choose conversion (1-2): ")), None)
}

pub fn module_init() {
    py::print("Unit Converter");
}

pub fn module_init_2() {
    greet();
}

pub fn module_init_3() {
    py::print("1. Kilometers to Miles");
    py::print("2. Miles to Kilometers");
}

fn convert() -> Result<(), Exception> {
    if choice() == "1" {
        let km = py::float_parse(&py::input("Enter Kilometers: ")?)?;
        PERSON_STATE.with_borrow_mut(|p| p.answered());
        let miles = py::format(&km_to_miles(km), ".2f")?;
        py::print(&format!("{} km = {miles} miles", py::str(&km)));
    } else if choice() == "2" {
        let miles = py::float_parse(&py::input("Enter Miles: ")?)?;
        PERSON_STATE.with_borrow_mut(|p| p.answered());
        let km = py::format(&miles_to_km(miles), ".2f")?;
        py::print(&format!("{} miles = {km} km", py::str(&miles)));
    } else {
        py::print("Invalid choice");
    }
    Ok(())
}

pub fn module_init_4() {
    match convert() {
        Ok(()) => {}
        Err(e) if e.is_instance("ValueError") => py::print("Please enter a valid number"),
        Err(e) => end(e),
    }
}

pub fn main_guard() {
    PERSON_STATE.with_borrow(|p| {
        py::print(&format!("{}: {} ({})", p.name, p.answers, choice()));
    });
}
```"#;

/// Issue #294: a script asks at its top level and reads the answers more
/// than once, in statements, a function, an object that it changes and the
/// main guard. Each question comes once, at its place between the other
/// output, and an answer that is no number ends the program there.
#[test]
fn a_program_that_asks_at_its_top_level_asks_once() {
    filled_by_hand_runs_like_the_original(
        "module-input",
        MODULE_INPUT,
        &[
            ("Kim\n20\n2\n5\n", 0, ""),
            ("Kim\n20\n 1 \n3.5\n", 0, ""),
            ("Kim\n20\n9\n", 0, ""),
            ("Kim\n20\n2\nfive\n", 0, ""),
            (
                "Kim\nx\n",
                1,
                "ValueError: invalid literal for int() with base 10: 'x'",
            ),
            ("Kim\n20\n1", 1, END_OF_INPUT),
            ("", 1, END_OF_INPUT),
        ],
    );
}

/// Issue #35 (Cassandra): a recording says whether c2rust's translations
/// were in its prompts (`rustport-recording.json`); `--replay` stops
/// before any request when this run would differ, and says how to match
/// it. Folders without the file and other languages are not checked.
/// Needs clang.
#[test]
fn a_recording_replays_only_with_c2rust_as_it_was_made() {
    let _serial = serial();
    let dir = tempfile::tempdir().unwrap();
    let project = repo().join("tests/fixtures/c/headers");
    let input = convert::read_input(&project, Some(rustport::lang::Lang::C)).unwrap();
    let mut skeleton = rustport::skeleton::generate(&input.program, &input.package);
    let info = |refs: usize| {
        format!("{{\"frontend\": \"clang 18.1.3, c2rust 0.22.1\", \"c2rust_references\": {refs}}}")
    };
    let folder = |name: &str, text: Option<String>| {
        let path = dir.path().join(name);
        fs::create_dir_all(&path).unwrap();
        if let Some(text) = text {
            fs::write(path.join(rustport::verify::RECORDING_INFO), text).unwrap();
        }
        path
    };
    let without = folder("without", Some(info(0)));
    let with = folder("with", Some(info(3)));
    let old = folder("old", None);
    let broken = folder("broken", Some("{".into()));
    let check = |d: &Path, s: &rustport::skeleton::Skeleton| {
        rustport::verify::check_recording(d, &input, s)
    };
    // This run without c2rust's references.
    skeleton.references.clear();
    assert!(check(&without, &skeleton).is_ok());
    assert!(check(&old, &skeleton).is_ok());
    let err = check(&with, &skeleton).unwrap_err();
    assert_eq!(err.exit_code(), 2, "{err}");
    assert!(
        err.to_string()
            .contains("c2rust 참고(함수 3개)와 함께 만들었습니다"),
        "{err}"
    );
    // This run with them.
    skeleton.references.insert(
        "parse::parse_hours".into(),
        "unsafe fn parse_hours() {}".into(),
    );
    assert!(check(&with, &skeleton).is_ok());
    let err = check(&without, &skeleton).unwrap_err();
    assert!(
        err.to_string()
            .contains("RUSTPORT_C2RUST=/nonexistent/c2rust-transpile로 c2rust를 끄고"),
        "{err}"
    );
    assert!(
        check(&broken, &skeleton)
            .unwrap_err()
            .to_string()
            .contains("녹화 정보를 읽지 못했습니다")
    );
    // The command stops before it writes or asks anything: no report, no
    // `.missed.json`. The committed wordstat recording was made without
    // c2rust; one said to have had it does not replay with c2rust off.
    let copy = dir.path().join("wordstat-rec");
    copy_dir(&repo().join("tests/replay/c-wordstat"), &copy);
    fs::write(copy.join(rustport::verify::RECORDING_INFO), info(23)).unwrap();
    let out = dir.path().join("out");
    let run = rustport()
        .arg("convert")
        .arg(repo().join("samples/c/wordstat"))
        .arg("--out")
        .arg(&out)
        .arg("--replay")
        .arg(&copy)
        .env("RUSTPORT_C2RUST", "/nonexistent/c2rust-transpile")
        .output()
        .unwrap();
    assert_eq!(run.status.code(), Some(2), "{}", stderr_text(&run));
    assert!(
        stderr_text(&run).contains("c2rust 참고(함수 23개)와 함께 만들었습니다"),
        "{}",
        stderr_text(&run)
    );
    assert!(!out.exists());
    let missed = fs::read_dir(&copy)
        .unwrap()
        .filter(|e| {
            e.as_ref()
                .unwrap()
                .file_name()
                .to_string_lossy()
                .ends_with(".missed.json")
        })
        .count();
    assert_eq!(missed, 0);
}

/// C reads each module's own header too (its structs' fields), and still
/// nothing of the reference crate. Needs clang.
#[test]
fn c_conversion_input_and_prompts_leave_out_the_reference_crate() {
    let _serial = serial();
    let dir = tempfile::tempdir().unwrap();
    let sample = marked(dir.path(), "samples/c/wordstat");
    let input = rustport::convert::read_input(&sample, None).unwrap();
    let files: Vec<&str> = input.sources.keys().map(String::as_str).collect();
    assert_eq!(
        files,
        ["main.c", "strbuf.c", "strbuf.h", "table.c", "table.h"]
    );
    let skeleton = rustport::skeleton::generate(&input.program, &input.package);
    assert!(skeleton.is_c());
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
        assert!(!prompt.contains("TypeScript"), "{}", module.name);
    }
}

#[test]
fn the_recorded_python_conversion_replays_and_passes_every_case() {
    let _serial = serial();
    let dir = tempfile::tempdir().unwrap();
    // The marked copy, as for ledger: the recording only answers prompts
    // that never saw the reference crate.
    let sample = marked(dir.path(), "samples/python/csvsum");
    let out = dir.path().join("csvsum-rs");
    let target = shared_target("convert-replay");
    let run = rustport()
        .arg("convert")
        .arg(&sample)
        .arg("--out")
        .arg(&out)
        .arg("--replay")
        .arg(repo().join("tests/replay/py-csvsum"))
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
    assert_eq!(report["compare"]["passed"], 17);
    assert_eq!(report["compare"]["total"], 17);
    assert_eq!(report["unsafe_count"], 0);
    assert_eq!(report["counts"]["failed"], 0);
    assert_eq!(report["llm"]["replay"], true);
    assert!(
        report["python"]["version"]
            .as_str()
            .is_some_and(|v| v.starts_with("3.")),
        "{report_text}"
    );
    // Issue #35: the frontend is in the report; c2rust only for C.
    assert!(
        report["frontend"]
            .as_str()
            .is_some_and(|f| f.starts_with("python ")),
        "{report_text}"
    );
    assert!(report.get("c2rust_references").is_none());
    let calls = report["llm"]["calls"].as_u64().unwrap();
    assert!(calls > 0 && calls <= 40, "{calls}");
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
    assert!(stdout_text(&compare).contains("결과: 17/17 통과"));
    // The Python runtime came along, and only the runtime exits.
    assert!(out.join("src/py.rs").is_file());
    for entry in fs::read_dir(out.join("src")).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_some_and(|e| e == "rs") && path.file_name().unwrap() != "py.rs" {
            let code = fs::read_to_string(&path).unwrap();
            assert!(!code.contains("std::process"), "{}", path.display());
        }
    }
}

/// The recorded real conversion of the C sample (stage 3B): replayed, it
/// makes a safe crate that passes all 17 cases with no hand edits. It was
/// recorded without c2rust, as the CI runner has none: the machine
/// translations are part of the prompts, so the run pins it off here too
/// (`RUSTPORT_C2RUST` naming no file). Needs clang, as the C frontend does.
#[test]
fn the_recorded_c_conversion_replays_and_passes_every_case() {
    let _serial = serial();
    let dir = tempfile::tempdir().unwrap();
    let sample = marked(dir.path(), "samples/c/wordstat");
    let out = dir.path().join("wordstat-rs");
    let target = shared_target("convert-replay");
    let run = rustport()
        .arg("convert")
        .arg(&sample)
        .arg("--out")
        .arg(&out)
        .arg("--replay")
        .arg(repo().join("tests/replay/c-wordstat"))
        .arg("--target-dir")
        .arg(&target)
        .env("RUSTPORT_C2RUST", "/nonexistent/c2rust-transpile")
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
    assert_eq!(report["compare"]["passed"], 17);
    assert_eq!(report["compare"]["total"], 17);
    assert_eq!(report["unsafe_count"], 0);
    assert_eq!(report["counts"]["failed"], 0);
    assert_eq!(report["llm"]["replay"], true);
    // Issue #35: the report says c2rust was not used.
    assert!(
        report["frontend"]
            .as_str()
            .is_some_and(|f| f.starts_with("clang ") && f.ends_with("c2rust 없음")),
        "{report_text}"
    );
    assert_eq!(report["c2rust_references"], 0, "{report_text}");
    // Issue #35 (Cassandra): the real conversion also keeps the frontend's
    // notes, in the report and on stdout (what `qsort` keeps).
    let notes: Vec<&str> = report["frontend_notes"]
        .as_array()
        .map(|a| a.iter().filter_map(|n| n.as_str()).collect())
        .unwrap_or_default();
    assert!(
        notes.iter().any(|n| n.starts_with("qsort를 씁니다"))
            && notes
                .iter()
                .any(|n| n.contains("c2rust-transpile을 찾지 못해")),
        "{report_text}"
    );
    assert!(
        stdout_text(&run).contains("  프런트엔드  qsort를 씁니다"),
        "{}",
        stdout_text(&run)
    );
    let calls = report["llm"]["calls"].as_u64().unwrap();
    assert!(calls > 0 && calls <= 40, "{calls}");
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
    assert!(stdout_text(&compare).contains("결과: 17/17 통과"));
    // The runtime is the fixed file; the code the model wrote runs no
    // program, defines no macro, includes no file and uses no unsafe, and
    // reaches files and the standard streams only through the runtime.
    assert_eq!(
        fs::read_to_string(out.join("src/c.rs")).unwrap(),
        rustport::skeleton::RUNTIME_C
    );
    let main = fs::read_to_string(out.join("src/main.rs")).unwrap();
    assert!(main.contains("#![forbid(unsafe_code)]"));
    for name in ["strbuf.rs", "table.rs", "main_c.rs"] {
        let code = fs::read_to_string(out.join("src").join(name)).unwrap();
        for word in [
            "process",
            "Command",
            "macro_rules",
            "include",
            "unsafe",
            "extern",
            "std::fs",
            "std::io",
            "println!",
        ] {
            assert!(!code.contains(word), "{word} in {name}");
        }
    }
}

#[test]
fn the_recorded_conversion_replays_and_passes_every_case() {
    let _serial = serial();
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
    assert!(
        report["frontend"]
            .as_str()
            .is_some_and(|f| f.starts_with("typescript ")),
        "{report_text}"
    );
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
