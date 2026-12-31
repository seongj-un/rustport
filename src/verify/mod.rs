//! The verify loop of `convert` (`docs/convert.md`).
//!
//! 1. Fill: one request per module for its functions; refused or missing
//!    functions are asked again (at most [`Limits::compile_retries`] times).
//! 2. Build: `cargo build --release` confined, with JSON messages. Each
//!    error is placed in the function (or helper) its primary span lies in,
//!    and the model is asked to fix that module's failing functions, at most
//!    [`Limits::compile_retries`] times per function; a function that still
//!    fails goes back to `todo!()` and counts as failed. An error outside
//!    the functions is a bug in the rules and stops the conversion.
//! 3. Cases (when the project is a sample): every case runs as `compare`
//!    runs it; the differences of failing cases go back to the model
//!    ([`Limits::fix_rounds`] rounds), then the build step again.
//! 4. Report: `rustport-report.json` in the crate and a summary on stdout.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::Path;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::commands::{self, BuildOptions, RustBinary};
use crate::convert::{ConvertOptions, Input, REPORT_FILE, write_crate};
use crate::crate_check;
use crate::error::Error;
use crate::exec;
use crate::fill::accept::{self, Ask, Problem};
use crate::fill::prompt::{self, CaseFeedback};
use crate::fill::{CallRecord, DEFAULT_LIMITS, Limits, Llm, Stop};
use crate::fsutil::{self, TREE_LIMITS};
use crate::llm::{ClaudeCliBackend, LlmBackend, LlmUsage, ReplayBackend};
use crate::outcome::{self, Field, Mismatch, Observed};
use crate::sample::{Case, Sample};
use crate::sandbox::Isolation;
use crate::skeleton::{Filled, Rendered, Skeleton, Slot, SlotKind, USE_ID};
use crate::text::{escape_controls, millis, show_path};

/// Cases shown to the model in one fixing request.
const FEEDBACK_CASES: usize = 6;
/// Characters of stdin shown per case.
const FEEDBACK_STDIN_CHARS: usize = 2000;
/// Characters of one side of an output difference shown.
const FEEDBACK_OUTPUT_CHARS: usize = 3000;
/// Compiler messages kept per function.
const ERRORS_PER_FUNCTION: usize = 6;

/// The file `--record-llm` writes next to the recordings: what the
/// prompts depended on besides the source (issue #35). `convert --replay`
/// reads it to stop at once when this run would make other prompts.
pub const RECORDING_INFO: &str = "rustport-recording.json";
/// Largest recording info file read.
const RECORDING_INFO_MAX_BYTES: u64 = 64 * 1024;

/// What [`RECORDING_INFO`] holds.
#[derive(Debug, Serialize, Deserialize)]
struct RecordingInfo {
    /// The frontend and its tools' versions (`clang 18.1.3, c2rust 없음`).
    frontend: String,
    /// C: how many functions had c2rust's translation in their prompt.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    c2rust_references: Option<usize>,
}

/// Writes [`RECORDING_INFO`] into the recording folder.
fn write_recording_info(dir: &Path, input: &Input, skeleton: &Skeleton) -> Result<(), Error> {
    let info = RecordingInfo {
        frontend: input.program.frontend.clone(),
        c2rust_references: skeleton.is_c().then_some(skeleton.references.len()),
    };
    let text = serde_json::to_string_pretty(&info).unwrap_or_default();
    write_recording_file(dir, &text)
}

/// Writes `text` as [`RECORDING_INFO`] into the recording folder. The
/// folder may come from someone else: a link under the name is replaced by
/// the file, and what it names stays as it was (issue #330).
pub(crate) fn write_recording_file(dir: &Path, text: &str) -> Result<(), Error> {
    let path = dir.join(RECORDING_INFO);
    std::fs::create_dir_all(dir)
        .and_then(|()| fsutil::replace_file(&path, format!("{text}\n").as_bytes()))
        .map_err(|e| {
            Error::failed(format!(
                "녹화 정보를 쓰지 못했습니다: {}: {e}",
                show_path(&path)
            ))
        })
}

/// `--replay`: stops before any request when the recording was made with
/// c2rust's translations in the prompts and this run has none, or the
/// other way round (issue #35). Such a run asks other prompts, and every
/// one of them misses. A folder without [`RECORDING_INFO`] (recordings
/// made before it) is not checked.
pub fn check_recording(dir: &Path, input: &Input, skeleton: &Skeleton) -> Result<(), Error> {
    let path = dir.join(RECORDING_INFO);
    if !path.is_file() {
        return Ok(());
    }
    let info: RecordingInfo = fsutil::read_capped(&path, RECORDING_INFO_MAX_BYTES)
        .map_err(|e| e.to_string())
        .and_then(|bytes| serde_json::from_slice(&bytes).map_err(|e| e.to_string()))
        .map_err(|e| {
            Error::usage(format!(
                "녹화 정보를 읽지 못했습니다: {}: {e}",
                show_path(&path)
            ))
        })?;
    let (Some(recorded), true) = (info.c2rust_references, skeleton.is_c()) else {
        return Ok(());
    };
    let now = skeleton.references.len();
    let off = "RUSTPORT_C2RUST=/nonexistent/c2rust-transpile";
    match (recorded > 0, now > 0) {
        (false, true) => Err(Error::usage(format!(
            "이 녹화는 c2rust 참고 없이 만들었습니다(녹화의 프런트엔드: {}). 지금은 c2rust가 함수 {now}개의 참고를 내서 프롬프트가 달라 재생되지 않습니다. {off}로 c2rust를 끄고 다시 실행하세요",
            info.frontend
        ))),
        (true, false) => Err(Error::usage(format!(
            "이 녹화는 c2rust 참고(함수 {recorded}개)와 함께 만들었습니다(녹화의 프런트엔드: {}). 지금은 c2rust 참고가 없어서(프런트엔드: {}) 재생되지 않습니다. c2rust-transpile을 PATH에 두거나 RUSTPORT_C2RUST로 지정하고 다시 실행하세요",
            info.frontend, input.program.frontend
        ))),
        _ => Ok(()),
    }
}

/// Runs the loop with `claude` (or the `--replay` recordings).
pub fn run(
    input: &Input,
    skeleton: &Skeleton,
    options: &ConvertOptions,
    isolation: Isolation,
) -> Result<bool, Error> {
    let backend: Box<dyn LlmBackend> = match &options.replay {
        Some(dir) => Box::new(ReplayBackend::new(dir)),
        None => Box::new(ClaudeCliBackend::new()),
    };
    let recorder = options.record_llm.as_ref().map(ReplayBackend::new);
    run_with(
        input,
        skeleton,
        options,
        isolation,
        backend.as_ref(),
        recorder,
        DEFAULT_LIMITS,
    )
}

/// Where each function stands.
#[derive(Default)]
struct State {
    filled: Filled,
    /// Requests that asked for a function (fill, retries, compile fixes).
    asked: BTreeMap<String, usize>,
    compile_fixes: BTreeMap<String, usize>,
    case_fixes: BTreeMap<String, usize>,
    /// Functions given up on, with the last reason.
    failed: BTreeMap<String, String>,
    notes: Vec<String>,
    stopped: Option<String>,
    builds: usize,
    /// Per module, what the answer check refused in the compile-fix answer
    /// of the last build round: the next round's compile fix of that
    /// module quotes it (issue #82).
    compile_problems: BTreeMap<String, Vec<Problem>>,
    /// Per module, the last compile-fix prompt asked.
    compile_prompts: BTreeMap<String, String>,
    /// What the answer check refused in the last case-fix answer, for the
    /// next case fix (issue #82).
    case_problems: Vec<Problem>,
}

/// The loop with a given backend and limits (tests use fakes).
pub fn run_with(
    input: &Input,
    skeleton: &Skeleton,
    options: &ConvertOptions,
    isolation: Isolation,
    backend: &dyn LlmBackend,
    recorder: Option<ReplayBackend>,
    limits: Limits,
) -> Result<bool, Error> {
    if let Some(recorder) = &recorder {
        write_recording_info(recorder.dir(), input, skeleton)?;
    }
    let mut llm = Llm::new(backend, &options.model, recorder, limits.max_calls)
        .with_system(prompt::system(skeleton));
    let mut state = State::default();
    let (_target_tmp, target) = match &options.target_dir {
        Some(dir) => (None, commands::prepare_target_dir(dir)?),
        None => {
            let tmp = fsutil::temp_dir("rustport-convert-target-")
                .map_err(|e| Error::failed(format!("임시 폴더를 만들지 못했습니다: {e}")))?;
            let path = commands::prepare_target_dir(tmp.path())?;
            (Some(tmp), path)
        }
    };
    let ctx = Ctx {
        input,
        skeleton,
        out: &options.out,
        target: &target,
        isolation,
        limits,
    };
    say!(
        "뼈대: 모듈 {}개, 함수 자리 {}개. 모델 {}로 채웁니다{}",
        skeleton.modules.len(),
        skeleton.slots.len(),
        options.model,
        if options.replay.is_some() {
            "(녹화 재생)"
        } else {
            ""
        }
    );
    // What the rules left open may be on no case's path: shown before the
    // model costs anything (issue #271).
    crate::convert::show_notes(&skeleton.notes);
    fill_all(&ctx, &mut llm, &mut state);
    let mut binary = if state.stopped.is_none() {
        build_until_ok(&ctx, &mut llm, &mut state)?
    } else {
        None
    };
    let mut cases: Option<Vec<CaseRun>> = None;
    // The state that passed the most cases (the latest of equals), kept so
    // that a last fix that breaks the build or passes fewer cases does not
    // leave a worse crate than one the loop already had.
    let mut best: Option<Best> = None;
    if let (Some(sample), Some(_)) = (&input.sample, &binary) {
        let mut round = 0;
        loop {
            let runs = run_cases(sample, binary.as_ref().expect("built"));
            let failing: Vec<&CaseRun> = runs.iter().filter(|r| !r.passed).collect();
            say!("케이스: {}/{} 통과", runs.len() - failing.len(), runs.len());
            let passed = runs.len() - failing.len();
            if best.as_ref().is_none_or(|b| passed >= b.passed) {
                best = Some(Best {
                    passed,
                    filled: state.filled.clone(),
                    failed: state.failed.clone(),
                    runs: runs.clone(),
                });
            }
            let done = failing.is_empty() || round >= limits.fix_rounds || state.stopped.is_some();
            if done {
                cases = Some(runs);
                break;
            }
            round += 1;
            let feedback: Vec<CaseFeedback> = failing
                .iter()
                .take(FEEDBACK_CASES)
                .filter_map(|r| r.feedback.clone())
                .collect();
            let fixed = fix_cases(&ctx, &mut llm, &mut state, &feedback, round);
            if !fixed {
                cases = Some(runs);
                break;
            }
            // The old binary holds the target folder's lock.
            drop(binary.take());
            binary = build_until_ok(&ctx, &mut llm, &mut state)?;
            if binary.is_none() {
                cases = Some(runs);
                break;
            }
        }
    }
    let mut build_ok = binary.is_some();
    if let Some(best) = best {
        let last_passed = cases
            .as_ref()
            .filter(|_| build_ok)
            .map(|runs| runs.iter().filter(|r| r.passed).count());
        if last_passed.is_none_or(|p| p < best.passed) {
            state.notes.push(format!(
                "마지막 수정 뒤 {}, 케이스를 가장 많이 통과한 상태({}/{})로 되돌렸습니다",
                if build_ok {
                    "통과한 케이스가 줄어"
                } else {
                    "빌드가 되지 않아"
                },
                best.passed,
                best.runs.len()
            ));
            state.filled = best.filled;
            state.failed = best.failed;
            cases = Some(best.runs);
            build_ok = true;
        }
    }
    // The crate as it ends up: the last build, or the best state above (a
    // failed build without one leaves the last attempt).
    let rendered = skeleton.render(&state.filled);
    write_crate(&options.out, &rendered.files)?;
    let unsafe_count = crate_check::check(
        &options.out,
        crate_check::Origin::Converted(skeleton.runtime()),
    )
    .ok()
    .map(|c| c.unsafe_count);
    let times = match (&input.sample, &cases) {
        (Some(sample), Some(runs)) => Some(time_original(sample, isolation, runs)),
        _ => None,
    };
    if let Some(stop) = &llm.stopped
        && state.stopped.is_none()
    {
        state.stopped = Some(stop.to_string());
    }
    let report = Report::new(
        &ctx,
        options,
        &state,
        &llm.calls,
        llm.usage(),
        build_ok,
        cases.as_deref(),
        unsafe_count,
        times,
    );
    report.write(&options.out)?;
    report.print(&options.out);
    Ok(report.complete)
}

/// A state of the case loop worth going back to.
struct Best {
    passed: usize,
    filled: Filled,
    failed: BTreeMap<String, String>,
    runs: Vec<CaseRun>,
}

struct Ctx<'a> {
    input: &'a Input,
    skeleton: &'a Skeleton,
    out: &'a Path,
    target: &'a Path,
    isolation: Isolation,
    limits: Limits,
}

fn stop(state: &mut State, stop: Stop) {
    if state.stopped.is_none() {
        state.stopped = Some(stop.to_string());
    }
}

/// Step 1: every module's functions, and (C) the types the rules left to
/// the model: also in a header with no functions (`types.h`), whose
/// module comes before the modules that include it.
fn fill_all(ctx: &Ctx<'_>, llm: &mut Llm<'_>, state: &mut State) {
    let to_fill = |module: &str| -> Vec<&Slot> {
        let slots = ctx.skeleton.module_slots(module).into_iter();
        slots.filter(|s| s.rule_body.is_none()).collect()
    };
    // The modules the loop below asks about at least once.
    let asked = ctx.skeleton.modules.iter().filter(|m| {
        !to_fill(&m.name).is_empty()
            || !prompt::missing_model_types(ctx.skeleton, &state.filled, &m.name).is_empty()
    });
    // `convert --partial` takes no Go or Java (`partial::check_lang`).
    let instead = if ctx.skeleton.is_go() || ctx.skeleton.is_java() {
        "뼈대만 쓰려면 --skeleton-only를 붙이세요(이 언어는 부분 변환을 하지 않습니다)"
    } else {
        "케이스가 있는 샘플이면 함수를 골라 convert --partial로 옮길 수 있고(고를 함수는 suggest가 보여 줍니다), 뼈대만 쓰려면 --skeleton-only를 붙이세요"
    };
    if let Err(e) = llm.expect_modules(asked.count(), instead) {
        stop(state, e);
        return;
    }
    for module in &ctx.skeleton.modules {
        let mut pending = to_fill(&module.name);
        let missing_types =
            |filled: &Filled| prompt::missing_model_types(ctx.skeleton, filled, &module.name);
        let mut problems: Vec<Problem> = Vec::new();
        let mut attempt = 0;
        while (!pending.is_empty() || !missing_types(&state.filled).is_empty())
            && attempt <= ctx.limits.compile_retries
        {
            let purpose = if attempt == 0 { "fill" } else { "retry" };
            let text = prompt::fill(
                ctx.skeleton,
                &state.filled,
                &module.name,
                &ctx.input.sources,
                &pending,
                &problems,
            );
            for slot in &pending {
                *state.asked.entry(slot.id.clone()).or_default() += 1;
            }
            let answer_text = match llm.ask(purpose, Some(&module.name), text) {
                Ok(t) => t,
                Err(e) => {
                    stop(state, e);
                    return;
                }
            };
            let wanted: BTreeSet<String> = pending.iter().map(|s| s.id.clone()).collect();
            let answer = accept::read(
                &Ask {
                    skeleton: ctx.skeleton,
                    default_module: Some(&module.name),
                    wanted: &wanted,
                    require_all: true,
                },
                &answer_text,
            );
            answer.apply(&mut state.filled);
            state.notes.extend(answer.dropped.iter().cloned());
            let got = answer.accepted_ids();
            pending.retain(|s| !got.contains(&s.id));
            problems = answer.problems;
            for (c_name, rust) in missing_types(&state.filled) {
                problems.push(Problem {
                    id: None,
                    message: format!(
                        "C `{c_name}`의 Rust 타입 `{rust}`을 정의하지 않았습니다. 이 모듈에 `pub struct {rust}`(필드도 `pub`)로 정의해 주세요"
                    ),
                });
            }
            attempt += 1;
        }
        let undefined: Vec<String> = missing_types(&state.filled)
            .into_iter()
            .map(|(_, rust)| rust)
            .collect();
        if !undefined.is_empty() {
            state.notes.push(format!(
                "src/{}.rs: 모델이 정의하지 않은 타입: {}",
                module.name,
                undefined.join(", ")
            ));
        }
        for slot in pending {
            let reason = problems
                .iter()
                .find(|p| p.id.as_deref() == Some(&slot.id))
                .or_else(|| problems.iter().find(|p| p.id.is_none()))
                .map_or_else(
                    || "응답에서 받지 못했습니다".to_string(),
                    |p| p.message.clone(),
                );
            state.failed.insert(slot.id.clone(), reason);
        }
        say!("  채움  src/{}.rs", module.name);
    }
}

/// Step 2: builds until it works, the compile retries run out, or the
/// model stops. Returns the binary when the build worked.
fn build_until_ok(
    ctx: &Ctx<'_>,
    llm: &mut Llm<'_>,
    state: &mut State,
) -> Result<Option<RustBinary>, Error> {
    // Each round either asks about a function or gives one up, and every
    // function is asked about a bounded number of times.
    let max_rounds = 2 + ctx.skeleton.slots.len() * (ctx.limits.compile_retries + 1);
    for _ in 0..max_rounds {
        let rendered = ctx.skeleton.render(&state.filled);
        write_crate(ctx.out, &rendered.files)?;
        state.builds += 1;
        let prepared = match commands::prepare_converted_build(
            ctx.out,
            Some(ctx.target),
            ctx.isolation,
            ctx.skeleton.runtime(),
        ) {
            Ok(prepared) => prepared,
            Err(failure) => {
                state.stopped = Some(format!(
                    "빌드 준비(크레이트 검사)에서 멈췄습니다: {}",
                    failure.error.message()
                ));
                return Ok(None);
            }
        };
        let failure = match prepared.build(
            ctx.out,
            &ctx.skeleton.package,
            BuildOptions {
                check: false,
                json_messages: true,
            },
        ) {
            Ok(binary) => {
                say!("  빌드  성공({}번째)", state.builds);
                // A compile fix answer whose refused parts were left out
                // and that then built: its refusal belongs to no later
                // compile fix, which would quote it as if about its own
                // request (issue #86).
                state.compile_problems.clear();
                return Ok(Some(binary));
            }
            Err(failure) => failure,
        };
        let errors = compile_errors(&failure.messages);
        say!("  빌드  오류 {}개({}번째)", errors.len(), state.builds);
        if errors.is_empty() {
            state.stopped = Some(format!(
                "빌드가 컴파일 오류 없이 실패했습니다: {}",
                failure.error.message()
            ));
            return Ok(None);
        }
        // An error in one of the model's `use` lines (a name imported twice,
        // a path that does not exist) removes that line; the build runs
        // again before anything is asked.
        let mut removed = Vec::new();
        for error in &errors {
            let Some(p) = rendered.at(&error.file, error.line) else {
                continue;
            };
            let Some(module) = p.id.strip_suffix(&format!("::{USE_ID}")) else {
                continue;
            };
            let text = rendered
                .files
                .get(&error.file)
                .and_then(|t| t.lines().nth(error.line - 1))
                .unwrap_or("")
                .to_string();
            if let Some(lines) = state.filled.uses.get_mut(module)
                && lines.remove(&text)
            {
                removed.push(format!("{module}: {text}"));
            }
        }
        if !removed.is_empty() {
            for line in &removed {
                state
                    .notes
                    .push(format!("컴파일 오류가 난 모델의 use 줄을 뺐습니다: {line}"));
            }
            continue;
        }
        let (placed, unplaced) = place_errors(&rendered, &errors);
        if !unplaced.is_empty() {
            rules_bug(ctx, state, "만든 코드", "뼈대", &unplaced, 10);
            return Ok(None);
        }
        let mut by_module: BTreeMap<String, Vec<(String, Vec<String>)>> = BTreeMap::new();
        let mut gave_up = false;
        for (id, messages) in placed {
            // An error in a function the model did not write (a body or a
            // signature the rules wrote): asking cannot fix it, and giving
            // it up changes nothing, so the same build would only repeat.
            if !state.filled.contains(&id) {
                rules_bug(ctx, state, &format!("쓴 {id}"), &id, &messages, 5);
                return Ok(None);
            }
            let fixes = state.compile_fixes.get(&id).copied().unwrap_or(0);
            if fixes >= ctx.limits.compile_retries {
                if !give_up(ctx.skeleton, state, &id, &messages) {
                    rules_bug(ctx, state, &format!("쓴 {id}"), &id, &messages, 5);
                    return Ok(None);
                }
                gave_up = true;
                continue;
            }
            let module = id.split("::").next().unwrap_or_default().to_string();
            by_module.entry(module).or_default().push((id, messages));
        }
        if by_module.is_empty() {
            if gave_up {
                continue;
            }
            return Ok(None);
        }
        // Only the round right after a refusal quotes it.
        let mut refused = std::mem::take(&mut state.compile_problems);
        for (module, errors) in by_module {
            let code = rendered
                .files
                .get(&format!("src/{module}.rs"))
                .cloned()
                .unwrap_or_default();
            let problems = refused.remove(&module).unwrap_or_default();
            let text = prompt::compile_fix(
                ctx.skeleton,
                &state.filled,
                &module,
                &code,
                &ctx.input.sources,
                &errors,
                &problems,
            );
            // Refused again the same way, on the same code and errors: the
            // prompt is the one just asked, and asking it again would only
            // repeat the answer (issue #82). These functions are given up
            // as when their compile fixes run out.
            if !problems.is_empty() && state.compile_prompts.get(&module) == Some(&text) {
                state.notes.push(format!(
                    "컴파일 수정 요청({module})이 바로 앞 요청과 같아 다시 묻지 않았습니다(받지 않은 이유, 코드, 오류가 그대로입니다)"
                ));
                for (id, messages) in &errors {
                    if !give_up(ctx.skeleton, state, id, messages) {
                        rules_bug(ctx, state, &format!("쓴 {id}"), id, messages, 5);
                        return Ok(None);
                    }
                }
                continue;
            }
            state.compile_prompts.insert(module.clone(), text.clone());
            let wanted: BTreeSet<String> = errors
                .iter()
                .map(|(id, _)| id.clone())
                .filter(|id| ctx.skeleton.slot(id).is_some())
                .collect();
            for (id, _) in &errors {
                *state.compile_fixes.entry(id.clone()).or_default() += 1;
                *state.asked.entry(id.clone()).or_default() += 1;
            }
            let answer_text = match llm.ask("compile_fix", Some(&module), text) {
                Ok(t) => t,
                Err(e) => {
                    stop(state, e);
                    return Ok(None);
                }
            };
            let answer = accept::read(
                &Ask {
                    skeleton: ctx.skeleton,
                    default_module: Some(&module),
                    wanted: &wanted,
                    require_all: false,
                },
                &answer_text,
            );
            for problem in &answer.problems {
                state.notes.push(format!(
                    "컴파일 수정 응답에서 받지 않은 부분({}): {}",
                    problem.id.as_deref().unwrap_or(&module),
                    problem.message
                ));
            }
            if !answer.problems.is_empty() {
                state
                    .compile_problems
                    .insert(module.clone(), answer.problems.clone());
            }
            answer.apply(&mut state.filled);
            state.notes.extend(answer.dropped.iter().cloned());
        }
    }
    state.stopped = Some("빌드 반복 횟수 상한에 닿았습니다".into());
    Ok(None)
}

/// Stops on a compile error in code the model did not write (`what`: where,
/// `label`: what the kept errors are tagged with), keeping up to `keep` of
/// the errors. Asking cannot fix such code, so the run stops either way;
/// the skeleton alone tells whose fault it is: it fails too when the rules
/// are at fault, and builds when the model's own code broke the rules'
/// code (a helper such as `type String = u8;` or `type Result<T> = ...`).
fn rules_bug(
    ctx: &Ctx<'_>,
    state: &mut State,
    what: &str,
    label: &str,
    messages: &[String],
    keep: usize,
) {
    let (stopped, tag) = match skeleton_alone_builds(ctx) {
        Alone::Builds => (
            format!(
                "모델이 더한 코드 때문에 뼈대 규칙이 {what}에서 컴파일 오류가 나서 멈췄습니다(뼈대만으로는 컴파일됩니다. 모델의 보조 코드가 규칙의 이름이나 타입을 가렸을 수 있습니다)"
            ),
            "모델 코드 때문",
        ),
        Alone::Fails => (
            format!("뼈대 규칙이 {what}에서 컴파일 오류가 나서 멈췄습니다(규칙의 버그)"),
            "규칙의 버그",
        ),
        Alone::Unknown(why) => (
            format!(
                "뼈대 규칙이 {what}에서 컴파일 오류가 나서 멈췄습니다(원인을 확인하지 못했습니다. 뼈대만 따로 확인하지 못했습니다: {why})"
            ),
            "원인 확인 못함",
        ),
    };
    state.stopped = Some(stopped);
    state.notes.extend(
        messages
            .iter()
            .take(keep)
            .map(|m| format!("{tag}({label}): {m}")),
    );
}

/// What a `cargo check` of the skeleton alone found.
#[derive(Debug, PartialEq, Eq)]
enum Alone {
    Builds,
    /// cargo ran and reported compile errors in the crate's `src/`.
    Fails,
    /// No answer (why): the check could not be prepared, did not finish
    /// (time limit), or failed without a compile error of the crate's.
    Unknown(String),
}

/// Whether the skeleton alone (every slot `todo!()`, none of the model's
/// code, [`Skeleton::render_alone`]) passes a confined `cargo check` in the
/// run's target folder.
fn skeleton_alone_builds(ctx: &Ctx<'_>) -> Alone {
    let built = (|| {
        let dir = fsutil::temp_dir("rustport-skeleton-")
            .map_err(|e| Alone::Unknown(format!("임시 폴더: {e}")))?;
        let rendered = ctx.skeleton.render_alone();
        write_crate(dir.path(), &rendered.files)
            .map_err(|e| Alone::Unknown(format!("크레이트 쓰기: {e}")))?;
        let prepared = commands::prepare_converted_build(
            dir.path(),
            Some(ctx.target),
            ctx.isolation,
            ctx.skeleton.runtime(),
        )
        .map_err(|f| Alone::Unknown(format!("빌드 준비: {}", f.error)))?;
        let built = prepared.build(
            dir.path(),
            &ctx.skeleton.package,
            BuildOptions {
                check: true,
                json_messages: true,
            },
        );
        Ok(judge_alone(built.map(|_| ()).as_ref().err()))
    })();
    let alone = built.unwrap_or_else(|unknown| unknown);
    say!(
        "  확인  뼈대만 cargo check: {}",
        match &alone {
            Alone::Builds => "통과",
            Alone::Fails => "실패",
            Alone::Unknown(_) => "확인하지 못함",
        }
    );
    alone
}

/// Only compile errors cargo reported count as "the skeleton fails"; a
/// time limit, a setup failure or a cargo failure without them is no
/// verdict on the rules.
fn judge_alone(failure: Option<&commands::BuildFailure>) -> Alone {
    let Some(failure) = failure else {
        return Alone::Builds;
    };
    if failure.reason == commands::ErrorReason::BuildFailed
        && !compile_errors(&failure.messages).is_empty()
    {
        return Alone::Fails;
    }
    Alone::Unknown(format!("{} ({})", failure.error, failure.reason.as_str()))
}

/// A function whose compile errors outlived its retries: a slot with a
/// rules' signature goes back to `todo!()`, anything else is dropped.
/// Returns false when there was no code of the model's to take out.
fn give_up(skeleton: &Skeleton, state: &mut State, id: &str, messages: &[String]) -> bool {
    let first = messages
        .first()
        .and_then(|m| m.lines().next())
        .unwrap_or("")
        .to_string();
    if !state.filled.remove(id) {
        return false;
    }
    if skeleton.slot(id).is_some() {
        state.failed.insert(
            id.to_string(),
            format!("컴파일 오류가 재시도 뒤에도 남았습니다: {first}"),
        );
    } else {
        state
            .notes
            .push(format!("보조 코드 {id}를 컴파일 오류로 뺐습니다: {first}"));
    }
    true
}

/// A compiler error, ready to show.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompileError {
    /// `src/<module>.rs`, the primary span's file.
    pub file: String,
    pub line: usize,
    pub text: String,
}

#[derive(Deserialize)]
struct CargoLine {
    reason: String,
    #[serde(default)]
    message: Option<RustcMessage>,
}

#[derive(Deserialize)]
struct RustcMessage {
    message: String,
    level: String,
    #[serde(default)]
    code: Option<RustcCode>,
    #[serde(default)]
    spans: Vec<RustcSpan>,
    #[serde(default)]
    children: Vec<RustcMessage>,
}

#[derive(Deserialize)]
struct RustcCode {
    code: String,
}

#[derive(Deserialize)]
struct RustcSpan {
    file_name: String,
    line_start: usize,
    column_start: usize,
    is_primary: bool,
    #[serde(default)]
    label: Option<String>,
    #[serde(default)]
    text: Vec<RustcText>,
}

#[derive(Deserialize)]
struct RustcText {
    text: String,
}

/// The errors in cargo's JSON messages, each with its primary span in the
/// crate's `src/`, written without absolute paths (spans outside `src/`,
/// such as the standard library's, are left out).
pub fn compile_errors(messages: &[u8]) -> Vec<CompileError> {
    let mut out = Vec::new();
    for line in messages.split(|&b| b == b'\n') {
        let Ok(parsed) = serde_json::from_slice::<CargoLine>(line) else {
            continue;
        };
        if parsed.reason != "compiler-message" {
            continue;
        }
        let Some(message) = parsed.message else {
            continue;
        };
        if message.level != "error" {
            continue;
        }
        let Some(primary) = message
            .spans
            .iter()
            .find(|s| s.is_primary && s.file_name.starts_with("src/"))
        else {
            continue;
        };
        let mut text = match &message.code {
            Some(code) => format!("error[{}]: {}\n", code.code, message.message),
            None => format!("error: {}\n", message.message),
        };
        for span in message
            .spans
            .iter()
            .filter(|s| s.file_name.starts_with("src/"))
        {
            let _ = write!(
                text,
                "  --> {}:{}:{}",
                span.file_name, span.line_start, span.column_start
            );
            match &span.label {
                Some(label) => {
                    let _ = writeln!(text, ": {label}");
                }
                None => text.push('\n'),
            }
            if span.is_primary {
                for t in span.text.iter().take(3) {
                    let _ = writeln!(text, "     | {}", t.text.trim_end());
                }
            }
        }
        for child in &message.children {
            let _ = writeln!(text, "  = {}: {}", child.level, child.message);
        }
        out.push(CompileError {
            file: primary.file_name.clone(),
            line: primary.line_start,
            text,
        });
    }
    out
}

/// Errors by the function (or helper) they are in; errors outside any.
fn place_errors(
    rendered: &Rendered,
    errors: &[CompileError],
) -> (BTreeMap<String, Vec<String>>, Vec<String>) {
    let mut placed: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut unplaced = Vec::new();
    for error in errors {
        match rendered.at(&error.file, error.line) {
            Some(p) => {
                let list = placed.entry(p.id.clone()).or_default();
                if list.len() < ERRORS_PER_FUNCTION {
                    list.push(error.text.clone());
                }
            }
            None => unplaced.push(error.text.clone()),
        }
    }
    (placed, unplaced)
}

/// One case run of the converted binary.
#[derive(Debug, Clone)]
pub struct CaseRun {
    pub name: String,
    pub passed: bool,
    pub error: Option<String>,
    pub time: Option<Duration>,
    pub feedback: Option<CaseFeedback>,
}

/// Step 3: runs every case as `compare` does and keeps what the model
/// needs to see of the failing ones.
fn run_cases(sample: &Sample, binary: &RustBinary) -> Vec<CaseRun> {
    let argv = [binary.path.clone().into_os_string()];
    let jail = binary.jail.clone().named(&sample.name);
    sample
        .cases
        .iter()
        .map(|case| {
            let mut run = CaseRun {
                name: case.name.clone(),
                passed: false,
                error: None,
                time: None,
                feedback: None,
            };
            let expected = match outcome::read_expected(case) {
                Ok(expected) => expected,
                Err(e) => {
                    run.error = Some(e.to_string());
                    return run;
                }
            };
            match exec::run_case(&argv, case, &jail) {
                Ok((observed, time)) => {
                    run.time = Some(time);
                    let mismatches = outcome::compare(&expected, &observed, case.stderr);
                    run.passed = mismatches.is_empty();
                    if !run.passed {
                        run.feedback = Some(feedback(case, &expected, &observed, &mismatches));
                    }
                }
                Err(e) => {
                    run.error = Some(e.to_string());
                    let mut fb = feedback(case, &expected, &Observed::default(), &[]);
                    fb.differences.push(format!(
                        "- the Rust program could not be run: {}",
                        scrub(&e.to_string())
                    ));
                    run.feedback = Some(fb);
                }
            }
            run
        })
        .collect()
}

/// Replaces the home folder in text shown to the model.
fn scrub(text: &str) -> String {
    match std::env::var("HOME") {
        Ok(home) if home.len() > 1 => text.replace(&home, "~"),
        _ => text.to_string(),
    }
}

fn clip(text: &str, chars: usize) -> String {
    let mut out: String = text.chars().take(chars).collect();
    if text.chars().count() > chars {
        out.push_str("\n[... cut ...]");
    }
    out
}

/// The lines around `line` (1-based), or all of a short text. A panic
/// line's thread id is taken out before the text is cut (issue #75): its
/// length changes from run to run, and so would where the cut falls.
fn window(bytes: &[u8], line: Option<usize>) -> String {
    let text = prompt::without_thread_ids(&String::from_utf8_lossy(bytes));
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    if lines.len() <= 60 {
        return clip(&text, FEEDBACK_OUTPUT_CHARS);
    }
    let at = line.unwrap_or(1).max(1);
    let from = at.saturating_sub(4);
    let to = (at + 10).min(lines.len());
    let mut out = format!("[lines {}-{} of {}]\n", from + 1, to, lines.len());
    out.push_str(&lines[from..to].concat());
    clip(&out, FEEDBACK_OUTPUT_CHARS)
}

fn feedback(
    case: &Case,
    expected: &Observed,
    actual: &Observed,
    mismatches: &[Mismatch],
) -> CaseFeedback {
    // Read without following a link, like the copy the case ran with: a
    // file outside the sample never reaches the prompt.
    let stdin = case.stdin_rel().ok().flatten().map(|rel| {
        let bytes = fsutil::read_capped_below(&case.dir, &rel, 1024 * 1024).unwrap_or_default();
        clip(&String::from_utf8_lossy(&bytes), FEEDBACK_STDIN_CHARS)
    });
    // The same input folder a run copies: never a link's target.
    let input_files = case
        .real_input_dir()
        .ok()
        .flatten()
        .and_then(|dir| fsutil::read_tree(&dir, TREE_LIMITS).ok())
        .map(|tree| tree.into_keys().collect())
        .unwrap_or_default();
    let mut differences = Vec::new();
    for m in mismatches {
        let text = match m.field {
            Field::Stdout | Field::Stderr => {
                let (e, a) = if m.field == Field::Stdout {
                    (&expected.stdout, &actual.stdout)
                } else {
                    (&expected.stderr, &actual.stderr)
                };
                format!(
                    "- {} differs from line {}.\n  expected:\n```\n{}\n```\n  actual:\n```\n{}\n```",
                    m.field.as_str(),
                    m.first_diff_line.unwrap_or(1),
                    window(e, m.first_diff_line),
                    window(a, m.first_diff_line)
                )
            }
            Field::ExitCode => format!(
                "- exit code: expected {}, actual {}",
                expected.exit, actual.exit
            ),
            Field::File => {
                let path = m.path.clone().unwrap_or_default();
                let kind = m.problem.map(|p| p.as_str()).unwrap_or("");
                let mut text = format!("- file `{}` ({kind})", escape_controls(&path));
                let e = expected.files.get(&path);
                let a = actual.files.get(&path);
                if let Some(e) = e {
                    let _ = write!(
                        text,
                        "\n  expected content:\n```\n{}\n```",
                        window(e, m.first_diff_line)
                    );
                }
                if let Some(a) = a {
                    let _ = write!(
                        text,
                        "\n  actual content:\n```\n{}\n```",
                        window(a, m.first_diff_line)
                    );
                }
                // Issue #71: permission bits, and folders or files left in
                // HOME or TMPDIR, which have no content shown.
                let by_mode = m.problem == Some(outcome::FileProblem::Mode)
                    || path.ends_with('/')
                    || path.starts_with('/');
                if by_mode {
                    let _ = write!(
                        text,
                        "\n  expected permission bits: {}, actual: {}",
                        m.expected.as_deref().unwrap_or("none"),
                        m.actual.as_deref().unwrap_or("none")
                    );
                }
                text
            }
        };
        differences.push(scrub(&text));
    }
    CaseFeedback {
        name: case.name.clone(),
        args: case.args.clone(),
        stdin,
        env: case.env.clone(),
        input_files,
        differences,
    }
}

/// One fixing request for failing cases. Returns whether anything changed.
fn fix_cases(
    ctx: &Ctx<'_>,
    llm: &mut Llm<'_>,
    state: &mut State,
    feedback: &[CaseFeedback],
    round: usize,
) -> bool {
    let rendered = ctx.skeleton.render(&state.filled);
    let modules: BTreeMap<String, String> = ctx
        .skeleton
        .modules
        .iter()
        .filter_map(|m| {
            rendered
                .files
                .get(&format!("src/{}.rs", m.name))
                .map(|code| (m.name.clone(), code.clone()))
        })
        .collect();
    let problems = std::mem::take(&mut state.case_problems);
    let text = prompt::case_fix(
        ctx.skeleton,
        &state.filled,
        &ctx.input.sources,
        &modules,
        feedback,
        &problems,
    );
    let answer_text = match llm.ask("case_fix", None, text) {
        Ok(t) => t,
        Err(e) => {
            stop(state, e);
            return false;
        }
    };
    let wanted: BTreeSet<String> = ctx
        .skeleton
        .slots
        .iter()
        .filter(|s| s.rule_body.is_none())
        .map(|s| s.id.clone())
        .collect();
    let answer = accept::read(
        &Ask {
            skeleton: ctx.skeleton,
            default_module: None,
            wanted: &wanted,
            require_all: false,
        },
        &answer_text,
    );
    for problem in &answer.problems {
        state.notes.push(format!(
            "케이스 수정 {round}회차 응답에서 받지 않은 부분({}): {}",
            problem.id.as_deref().unwrap_or("-"),
            problem.message
        ));
    }
    state.case_problems = answer.problems.clone();
    let ids = answer.accepted_ids();
    for id in &ids {
        *state.case_fixes.entry(id.clone()).or_default() += 1;
        *state.asked.entry(id.clone()).or_default() += 1;
        // A function rewritten after failing gets another chance.
        state.failed.remove(id);
        state.compile_fixes.remove(id);
    }
    say!(
        "  수정  {round}회차: 함수와 보조 코드 {}개를 바꿨습니다",
        ids.len()
    );
    answer.apply(&mut state.filled);
    state.notes.extend(answer.dropped.iter().cloned());
    !ids.is_empty()
}

/// Times of the original on every case (for the report).
fn time_original(
    sample: &Sample,
    isolation: Isolation,
    runs: &[CaseRun],
) -> (Option<f64>, Option<f64>) {
    let rust: Option<f64> = runs.iter().map(|r| r.time.map(millis)).sum::<Option<f64>>();
    let original = commands::prepare_original(sample, isolation)
        .ok()
        .and_then(|original| {
            sample
                .cases
                .iter()
                .map(|case| {
                    exec::run_case(&original.argv, case, &original.jail)
                        .ok()
                        .map(|(_, time)| millis(time))
                })
                .sum::<Option<f64>>()
        });
    let round = |v: Option<f64>| v.map(|ms| (ms * 10.0).round() / 10.0);
    let (original, rust) = (round(original), round(rust));
    (original, rust)
}

#[derive(Serialize)]
struct FunctionReport {
    id: String,
    ts_name: String,
    ts_file: String,
    kind: SlotKind,
    /// `rules`, `llm` or `failed`.
    origin: &'static str,
    /// `rules` or `model`.
    signature_by: &'static str,
    asked: usize,
    compile_fixes: usize,
    case_fixes: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    unmapped: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    failure: Option<String>,
}

#[derive(Serialize)]
struct Counts {
    functions: usize,
    rules: usize,
    llm: usize,
    failed: usize,
}

#[derive(Serialize)]
struct CompareReport {
    passed: usize,
    total: usize,
    failing: Vec<String>,
}

#[derive(Serialize)]
struct LlmReport<'a> {
    model: String,
    replay: bool,
    calls: usize,
    limit: usize,
    usage: LlmUsage,
    requests: &'a [CallRecord],
}

#[derive(Serialize)]
struct Report<'a> {
    schema_version: u32,
    package: String,
    /// What the other reports say about the frontend (issue #35,
    /// [`crate::convert::frontend_report`]): `frontend` with its tools'
    /// versions (`typescript 6.0.3`, `python 3.12.3`, `clang 18.1.3, c2rust
    /// 0.22.1` or `clang 18.1.3, c2rust 없음`), `frontend_notes`, and for
    /// Python `python` (the original's interpreter) and the observed cases.
    #[serde(flatten)]
    frontend: serde_json::Map<String, serde_json::Value>,
    /// C: how many functions had c2rust's translation in their prompt (0
    /// when c2rust was missing or failed).
    #[serde(skip_serializing_if = "Option::is_none")]
    c2rust_references: Option<usize>,
    complete: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    stopped: Option<String>,
    limits: Limits,
    counts: Counts,
    build_ok: bool,
    builds: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    compare: Option<CompareReport>,
    unsafe_count: Option<usize>,
    original_ms: Option<f64>,
    rust_ms: Option<f64>,
    llm: LlmReport<'a>,
    functions: Vec<FunctionReport>,
    notes: Vec<String>,
    /// Issue #72: the permission caps lifted because a recorded case made
    /// something with more bits ([`crate::skeleton::Skeleton::widen_mode_caps`]).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    mode_caps_widened: Vec<String>,
}

impl<'a> Report<'a> {
    #[allow(clippy::too_many_arguments)]
    fn new(
        ctx: &Ctx<'_>,
        options: &ConvertOptions,
        state: &State,
        calls: &'a [CallRecord],
        usage: LlmUsage,
        build_ok: bool,
        cases: Option<&[CaseRun]>,
        unsafe_count: Option<usize>,
        times: Option<(Option<f64>, Option<f64>)>,
    ) -> Report<'a> {
        let functions: Vec<FunctionReport> = ctx
            .skeleton
            .slots
            .iter()
            .map(|slot| {
                let origin = if slot.rule_body.is_some() {
                    "rules"
                } else if state.failed.contains_key(&slot.id)
                    || !state.filled.functions.contains_key(&slot.id)
                {
                    "failed"
                } else {
                    "llm"
                };
                FunctionReport {
                    id: slot.id.clone(),
                    ts_name: escape_controls(&slot.ts_name),
                    ts_file: escape_controls(&slot.ts_file),
                    kind: slot.kind,
                    origin,
                    signature_by: if slot.signature.is_some() {
                        "rules"
                    } else {
                        "model"
                    },
                    asked: state.asked.get(&slot.id).copied().unwrap_or(0),
                    compile_fixes: state.compile_fixes.get(&slot.id).copied().unwrap_or(0),
                    case_fixes: state.case_fixes.get(&slot.id).copied().unwrap_or(0),
                    unmapped: slot.unmapped.clone(),
                    failure: match origin {
                        "failed" => Some(
                            state
                                .failed
                                .get(&slot.id)
                                .cloned()
                                .unwrap_or_else(|| "채우지 못했습니다".to_string()),
                        ),
                        _ => None,
                    },
                }
            })
            .collect();
        let count = |o: &str| functions.iter().filter(|f| f.origin == o).count();
        let counts = Counts {
            functions: functions.len(),
            rules: count("rules"),
            llm: count("llm"),
            failed: count("failed"),
        };
        let compare = cases.map(|runs| CompareReport {
            passed: runs.iter().filter(|r| r.passed).count(),
            total: runs.len(),
            failing: runs
                .iter()
                .filter(|r| !r.passed)
                .map(|r| r.name.clone())
                .collect(),
        });
        let cases_ok = match (&ctx.input.sample, &compare) {
            (None, _) => true,
            (Some(_), Some(c)) => c.passed == c.total,
            (Some(_), None) => false,
        };
        let mut notes = ctx.skeleton.notes.clone();
        notes.extend(state.notes.iter().cloned());
        let (original_ms, rust_ms) = times.unwrap_or((None, None));
        Report {
            schema_version: 1,
            package: ctx.skeleton.package.clone(),
            frontend: match crate::convert::frontend_report(ctx.input) {
                serde_json::Value::Object(map) => map,
                _ => serde_json::Map::new(),
            },
            c2rust_references: ctx.skeleton.is_c().then_some(ctx.skeleton.references.len()),
            // A function left as `todo!()` is not converted, whether or not
            // a case calls it.
            complete: build_ok && cases_ok && counts.failed == 0,
            stopped: state.stopped.clone(),
            limits: ctx.limits,
            counts,
            build_ok,
            builds: state.builds,
            compare,
            unsafe_count,
            original_ms,
            rust_ms,
            llm: LlmReport {
                model: options.model.clone(),
                replay: options.replay.is_some(),
                calls: calls.len(),
                limit: ctx.limits.max_calls,
                usage,
                requests: calls,
            },
            functions,
            notes,
            mode_caps_widened: ctx.skeleton.mode_caps_widened.clone(),
        }
    }

    fn write(&self, out: &Path) -> Result<(), Error> {
        let text = serde_json::to_string_pretty(self)
            .map_err(|e| Error::failed(format!("보고서를 만들지 못했습니다: {e}")))?;
        write_crate(
            out,
            &BTreeMap::from([(REPORT_FILE.to_string(), format!("{text}\n"))]),
        )
    }

    fn print(&self, out: &Path) {
        say!(
            "함수 {}개: 규칙 {}, LLM {}, 실패 {}",
            self.counts.functions,
            self.counts.rules,
            self.counts.llm,
            self.counts.failed
        );
        for f in self.functions.iter().filter(|f| f.origin == "failed") {
            say!("  실패  {}  {}", f.id, f.failure.as_deref().unwrap_or(""));
        }
        say!(
            "빌드: {}(빌드 {}회)",
            if self.build_ok { "성공" } else { "실패" },
            self.builds
        );
        if let Some(c) = &self.compare {
            say!("케이스: {}/{} 통과", c.passed, c.total);
        }
        if let Some(n) = self.unsafe_count {
            say!("unsafe: {n}개");
        }
        if let (Some(o), Some(r)) = (self.original_ms, self.rust_ms) {
            say!("실행 시간 합계: 원본 {o}ms, Rust {r}ms");
        }
        say!(
            "LLM: 호출 {}회(상한 {}), 입력 토큰 {}, 출력 토큰 {}, 캐시 읽기 {}, 캐시 쓰기 {}{}",
            self.llm.calls,
            self.llm.limit,
            self.llm.usage.input_tokens,
            self.llm.usage.output_tokens,
            self.llm.usage.cache_read_input_tokens,
            self.llm.usage.cache_creation_input_tokens,
            if self.llm.replay {
                " (녹화 재생)"
            } else {
                ""
            }
        );
        if let Some(stopped) = &self.stopped {
            say!("멈춘 이유: {stopped}");
        }
        // Also when every case passes: a note may be about code that no case
        // runs (issue #271).
        let notes = match self.notes.len() {
            0 => String::new(),
            n => format!(" (참고 {n}개는 이 보고서의 notes에 있습니다)"),
        };
        say!(
            "{}: {}{notes}",
            if self.complete {
                "변환 완료"
            } else {
                "변환 미완료"
            },
            show_path(&out.join(REPORT_FILE))
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::{BuildFailure, ErrorReason};

    /// Issue #330: the recording folder may come from someone else. A link
    /// under the name of the info file is replaced, and what it names stays.
    #[test]
    fn the_recording_info_is_written_through_no_link() {
        let tmp = tempfile::tempdir().unwrap();
        let victim = tmp.path().join("victim");
        std::fs::write(&victim, "KEEP").unwrap();
        let dir = tmp.path().join("recording");
        let info = dir.join(RECORDING_INFO);
        // A folder that is not there yet is made.
        write_recording_file(&dir, "one").unwrap();
        assert_eq!(std::fs::read_to_string(&info).unwrap(), "one\n");
        std::fs::remove_file(&info).unwrap();
        std::os::unix::fs::symlink(&victim, &info).unwrap();
        write_recording_file(&dir, "two").unwrap();
        assert_eq!(std::fs::read_to_string(&victim).unwrap(), "KEEP");
        assert!(std::fs::symlink_metadata(&info).unwrap().is_file());
        assert_eq!(std::fs::read_to_string(&info).unwrap(), "two\n");
    }

    fn failure(reason: ErrorReason, messages: &str) -> BuildFailure {
        BuildFailure {
            reason,
            error: Error::failed("cargo check이(가) 끝나지 않았습니다"),
            messages: messages.as_bytes().to_vec(),
        }
    }

    /// Issue #146: the name of a file a program made is one line of the
    /// prompt that asks to fix a case, whatever it holds.
    #[test]
    fn a_file_of_a_failing_case_is_named_on_one_line() {
        let tmp = tempfile::tempdir().unwrap();
        let case = Case {
            name: "t".into(),
            dir: tmp.path().into(),
            args: Vec::new(),
            stdin: None,
            env: BTreeMap::new(),
            stderr: crate::sample::StderrMode::Exact,
            timeout: Duration::from_secs(1),
        };
        let missing = Mismatch {
            field: Field::File,
            path: Some("a\u{202e}b\u{2028}c.txt".into()),
            first_diff_line: None,
            problem: Some(outcome::FileProblem::Missing),
            expected: None,
            actual: None,
        };
        let seen = Observed::default();
        assert_eq!(
            feedback(&case, &seen, &seen, &[missing]).differences,
            ["- file `a\\u{202e}b\\u{2028}c.txt` (missing)"]
        );
    }

    /// The input file names of the prompt come from the case's own input
    /// folder, not from where a link put in its place points.
    #[test]
    fn the_input_listing_follows_no_link() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("case");
        std::fs::create_dir_all(dir.join("input")).unwrap();
        std::fs::create_dir_all(tmp.path().join("out")).unwrap();
        std::fs::write(dir.join("input/in.txt"), "hello\n").unwrap();
        std::fs::write(tmp.path().join("out/SECRET.txt"), "x\n").unwrap();
        let case = Case {
            name: "t".into(),
            dir: dir.clone(),
            args: Vec::new(),
            stdin: None,
            env: std::collections::BTreeMap::new(),
            stderr: crate::sample::StderrMode::Exact,
            timeout: std::time::Duration::from_secs(1),
        };
        let seen = Observed::default();
        assert_eq!(feedback(&case, &seen, &seen, &[]).input_files, ["in.txt"]);
        std::fs::rename(dir.join("input"), dir.join("input-real")).unwrap();
        std::os::unix::fs::symlink(tmp.path().join("out"), dir.join("input")).unwrap();
        assert!(feedback(&case, &seen, &seen, &[]).input_files.is_empty());
    }

    /// The stdin excerpt of the prompt is read without following a link.
    #[test]
    fn the_stdin_excerpt_follows_no_link() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("case");
        std::fs::create_dir_all(dir.join("d")).unwrap();
        std::fs::create_dir_all(tmp.path().join("out")).unwrap();
        std::fs::write(dir.join("d/in.txt"), "hello\n").unwrap();
        std::fs::write(tmp.path().join("out/in.txt"), "SECRET\n").unwrap();
        let case = Case {
            name: "t".into(),
            dir: dir.clone(),
            args: Vec::new(),
            stdin: Some(dir.join("d/in.txt")),
            env: std::collections::BTreeMap::new(),
            stderr: crate::sample::StderrMode::Exact,
            timeout: std::time::Duration::from_secs(1),
        };
        let seen = Observed::default();
        assert_eq!(
            feedback(&case, &seen, &seen, &[]).stdin.as_deref(),
            Some("hello\n")
        );
        std::fs::rename(dir.join("d"), dir.join("d-real")).unwrap();
        std::os::unix::fs::symlink(tmp.path().join("out"), dir.join("d")).unwrap();
        assert_eq!(
            feedback(&case, &seen, &seen, &[]).stdin.as_deref(),
            Some("")
        );
    }

    #[test]
    fn only_compile_errors_make_the_skeleton_alone_fail() {
        let error = r#"{"reason":"compiler-message","message":{"message":"cannot find type `X`","level":"error","code":{"code":"E0412"},"spans":[{"file_name":"src/main_ts.rs","line_start":3,"column_start":9,"is_primary":true}]}}"#;
        let warning = error.replace(r#""level":"error""#, r#""level":"warning""#);
        assert_eq!(judge_alone(None), Alone::Builds);
        assert_eq!(
            judge_alone(Some(&failure(ErrorReason::BuildFailed, error))),
            Alone::Fails
        );
        // A time limit or a cargo failure without a compile error of the
        // crate's (lock file, download), and a failure to prepare.
        for (reason, messages) in [
            (ErrorReason::BuildFailed, ""),
            (ErrorReason::BuildFailed, warning.as_str()),
            (ErrorReason::SetupFailed, error),
            (ErrorReason::CrateRefused, ""),
        ] {
            let Alone::Unknown(why) = judge_alone(Some(&failure(reason, messages))) else {
                panic!("{reason:?} {messages}");
            };
            assert!(why.contains(reason.as_str()), "{why}");
        }
    }

    /// Issue #75: the case output a fix prompt quotes is the same whatever
    /// thread id the panic line had, for a short text cut at
    /// FEEDBACK_OUTPUT_CHARS and for the lines around a long text's first
    /// difference.
    #[test]
    fn case_output_windows_do_not_depend_on_thread_ids() {
        let short = |id: &str| {
            format!(
                "thread 'main' ({id}) panicked at src/main_go.rs:20:5:\n{}",
                "x".repeat(FEEDBACK_OUTPUT_CHARS - 50)
            )
        };
        let a = window(short("7").as_bytes(), None);
        assert_eq!(a, window(short("123456789012").as_bytes(), None));
        assert!(a.starts_with("thread 'main' panicked at"), "{a}");
        let long = |id: &str| {
            let mut text = "ok\n".repeat(100);
            text.push_str(&format!(
                "thread 'main' ({id}) panicked at a.rs:1:1:\nboom\n"
            ));
            text
        };
        let a = window(long("7").as_bytes(), Some(100));
        assert_eq!(a, window(long("505005").as_bytes(), Some(100)));
        assert!(a.contains("thread 'main' panicked at a.rs"), "{a}");
    }
}
