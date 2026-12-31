//! Stage 5B of a partial conversion (`docs/partial.md`): the model writes
//! the bodies of the core crate through the fill pipeline of a whole
//! conversion (`crate::fill`, `crate::llm`), and the result is accepted
//! only on what `compare --partial` itself reports.
//!
//! 1. Every answer goes through the answer check (`fill::accept`) and
//!    then, put into a copy of the core, through the checks every build
//!    of a core starts with ([`compare::check_core_source`]). What a build
//!    would refuse never reaches the folder; the reasons go into the next
//!    request.
//! 2. `cargo check` of the core with the bind crate. Compiler errors go
//!    back to the model by function, a few times each.
//! 3. `compare --partial`, as the command runs it. What it reports goes
//!    back to the model, a few rounds. When nothing differs or fails and
//!    only something that was not compared is left, the loop ends
//!    without a request: the cases decide what is compared.
//!
//! The model sees the functions' original, the core's outline and how the
//! boundary calls it. It never sees or writes the bind crate or the
//! linking code, and nothing here reads `reference-partial/` or
//! `reference-rust/`.

pub mod c;
pub mod prompt;
pub mod python;
pub mod ts;

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::convert::{self, ConvertOptions};
use crate::error::Error;
use crate::fill::accept::{self, Ask, Problem};
use crate::fill::prompt::without_thread_ids;
use crate::fill::{CallRecord, DEFAULT_LIMITS, Limits, Llm};
use crate::fsutil;
use crate::llm::{ClaudeCliBackend, LlmBackend, LlmUsage, ReplayBackend};
use crate::partial::bind_py::BoundRecord;
use crate::partial::compare::{self, CheckFailure, PartialCompareOptions};
use crate::partial::{FILL_REPORT_FILE, REPORT_FILE, core_crate};
use crate::sample;
use crate::sandbox::Isolation;
use crate::skeleton::{Filled, Rendered, RustModule, Skeleton, Slot, SlotKind, USE_ID};
use crate::text::{escape_controls, show_path};
use crate::verify::{self, CompileError, RECORDING_INFO};

use self::prompt::Shown;

/// Version of [`FILL_REPORT_FILE`].
pub const FILL_REPORT_SCHEMA_VERSION: u32 = 1;
/// Compiler messages kept per function, as in a whole conversion.
const ERRORS_PER_FUNCTION: usize = 6;
/// Largest recording info file read.
const RECORDING_INFO_MAX_BYTES: u64 = 64 * 1024;
/// Failing cases shown to the model in one request.
const SHOWN_CASES: usize = 6;
/// Differences shown per failing case.
const SHOWN_MISMATCHES: usize = 6;
/// Characters of one difference shown.
const MISMATCH_CHARS: usize = 1200;
/// Calls shown per function and kind.
const SHOWN_CALLS: usize = 3;
/// Characters of one call shown.
const CALL_CHARS: usize = 1500;
/// Entries shown of one map of counts (by reason, by kind, by function).
const SHOWN_ENTRIES: usize = 12;
/// Names shown of one list (functions not compared, cases not recorded).
const SHOWN_NAMES: usize = 12;
/// Characters of one such name shown.
const NAME_CHARS: usize = 200;

/// The model of a fill: `convert --partial` builds it from its options;
/// a test gives its own backend.
pub struct Model<'a> {
    pub backend: &'a dyn LlmBackend,
    /// Where every answer is recorded (`--record-llm`).
    pub recorder: Option<ReplayBackend>,
    pub limits: Limits,
}

/// What the speed section of the report holds the result against (issue
/// #110). It is reported, and is no condition of acceptance.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpeedRule {
    /// Python and TypeScript: the cases take less time than the original's.
    Faster,
    /// C: the cases take at most 10% more time than the original's.
    WithinTenPercent,
}

impl SpeedRule {
    fn name(self) -> &'static str {
        match self {
            SpeedRule::Faster => "faster",
            SpeedRule::WithinTenPercent => "within-10-percent",
        }
    }

    /// Whether `partial_ms` meets the rule against `original_ms`. Times
    /// that are not numbers, and an original that took no time, meet
    /// nothing.
    fn met(self, original_ms: f64, partial_ms: f64) -> bool {
        if !original_ms.is_finite() || !partial_ms.is_finite() || original_ms <= 0.0 {
            return false;
        }
        match self {
            SpeedRule::Faster => partial_ms < original_ms,
            SpeedRule::WithinTenPercent => partial_ms <= original_ms * 1.1,
        }
    }
}

/// One fill: the partial folder `convert --partial` just wrote (skeleton
/// core, bind crate, linked copy, plan) and what each language adds.
pub struct Job<'a> {
    pub options: &'a ConvertOptions,
    pub isolation: Isolation,
    /// The original's language as the prompts name it (`Python`).
    pub lang: &'static str,
    /// The plan's `lang` (`python`).
    pub lang_id: &'static str,
    /// The fence of the original's code blocks (`python`).
    pub fence: &'static str,
    /// The core's skeleton, as written into the folder.
    pub core: &'a Skeleton,
    /// The plan's record structs, which the core keeps as written.
    pub records: &'a [BoundRecord],
    pub selected: &'a [String],
    pub bundle: &'a [String],
    /// The system prompt: fixed for the language.
    pub system: &'static str,
    /// The sentence before the runtime's outline.
    pub runtime_intro: &'static str,
    /// The runtime's outline, the same in every prompt of the run.
    pub runtime_outline: String,
    /// How the rest of the program calls the functions, ready to show.
    pub boundary: String,
    /// Other parts of the original the functions need, title and text.
    pub extra: Vec<(String, String)>,
    /// The classes the core holds whole ([`prompt::exception_classes`]):
    /// a prompt shows such a class in place of its members alone.
    pub classes: Vec<prompt::ClassSource>,
    pub speed: SpeedRule,
    pub check_core: CheckCore,
}

/// `cargo check` of a partial folder's core and bind crates (the folder,
/// the target folder, the isolation), with the compiler's messages when
/// it ran and failed. Each language has its bind template.
pub type CheckCore = fn(&Path, Option<&Path>, Isolation) -> Result<Option<CheckFailure>, Error>;

/// What a fill needs of the project and the options, checked before
/// anything is written: an empty recording folder, and cases to judge
/// the result with. Without cases nothing could be accepted, so a
/// project that is no sample is refused here and not after the calls.
pub fn precheck(options: &ConvertOptions) -> Result<(), Error> {
    convert::check_record_dir(options)?;
    if !options.project.join("sample.toml").is_file() {
        return Err(Error::usage(format!(
            "--partial로 본문을 채우려면 케이스가 있는 샘플 폴더가 필요합니다(sample.toml이 없습니다: {}). 채운 본문은 케이스로 원본과 대조해야 수락할 수 있습니다. 뼈대만 쓰려면 --skeleton-only를 붙이세요",
            show_path(&options.project)
        )));
    }
    // A sample that loads has a case: its loader refuses one without.
    sample::load(&options.project)?;
    Ok(())
}

/// What [`RECORDING_INFO`] holds for a partial recording: what its
/// prompts depended on besides the source.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct RecordingInfo {
    /// Always `partial`; a whole conversion's recording has no such key.
    kind: String,
    lang: String,
    selected: Vec<String>,
}

const RECORDING_KIND: &str = "partial";

/// Writes [`RECORDING_INFO`] into the recording folder.
fn write_recording_info(dir: &Path, lang: &str, selected: &[String]) -> Result<(), Error> {
    let info = RecordingInfo {
        kind: RECORDING_KIND.to_string(),
        lang: lang.to_string(),
        selected: selected.to_vec(),
    };
    let text = serde_json::to_string_pretty(&info).unwrap_or_default();
    verify::write_recording_file(dir, &text)
}

/// `--replay`: stops before anything is written when the recording is a
/// whole conversion's or was made for another language or selection, or
/// for the same functions chosen in another order (the prompts show how
/// the boundary calls the functions in the order they were chosen). Such
/// a run asks other prompts, and the first one misses. A folder without
/// [`RECORDING_INFO`] is not checked. What the file says is shown with
/// its control characters escaped: the folder may come from elsewhere.
pub fn check_replay(dir: &Path, lang: &str, selected: &[String]) -> Result<(), Error> {
    let path = dir.join(RECORDING_INFO);
    if !path.is_file() {
        return Ok(());
    }
    let unreadable = |e: String| {
        Error::usage(format!(
            "녹화 정보를 읽지 못했습니다: {}: {e}",
            show_path(&path)
        ))
    };
    let bytes = fsutil::read_capped(&path, RECORDING_INFO_MAX_BYTES)
        .map_err(|e| unreadable(e.to_string()))?;
    let value: Value = serde_json::from_slice(&bytes).map_err(|e| unreadable(e.to_string()))?;
    if value["kind"].as_str() != Some(RECORDING_KIND) {
        return Err(Error::usage(format!(
            "이 녹화는 부분 변환(convert --partial)의 녹화가 아닙니다: {}",
            show_path(&path)
        )));
    }
    let info: RecordingInfo =
        serde_json::from_value(value).map_err(|e| unreadable(e.to_string()))?;
    if info.lang == lang && info.selected == selected {
        return Ok(());
    }
    let shown = |lang: &str, ids: &[String]| escape_controls(&format!("{lang} {}", ids.join(", ")));
    let both = format!(
        "녹화: {} / 지금: {}",
        shown(&info.lang, &info.selected),
        shown(lang, selected)
    );
    let set = |ids: &'_ [String]| -> BTreeSet<String> { ids.iter().cloned().collect() };
    Err(Error::usage(
        if info.lang == lang && set(&info.selected) == set(selected) {
            format!(
                "이 녹화는 같은 함수를 다른 순서로 골라 만들었습니다({both}). 프롬프트가 고른 순서를 따르므로 재생되지 않습니다. 녹화와 같은 순서로 고르세요"
            )
        } else {
            format!(
                "이 녹화는 다른 선택으로 만들었습니다({both}). 프롬프트가 달라 재생되지 않습니다. 녹화와 같은 함수를 고르세요"
            )
        },
    ))
}

/// Runs the fill with `claude`, or with the `--replay` recordings.
pub fn run(job: &Job<'_>, model: Option<Model<'_>>) -> Result<bool, Error> {
    if let Some(model) = model {
        return run_with(job, model);
    }
    let backend: Box<dyn LlmBackend> = match &job.options.replay {
        Some(dir) => Box::new(ReplayBackend::new(dir)),
        None => Box::new(ClaudeCliBackend::new()),
    };
    let recorder = job.options.record_llm.as_ref().map(ReplayBackend::new);
    run_with(
        job,
        Model {
            backend: backend.as_ref(),
            recorder,
            limits: DEFAULT_LIMITS,
        },
    )
}

/// Where the fill stands.
#[derive(Default)]
struct State {
    filled: Filled,
    /// Requests that asked for a function (fill, retries, compile fixes).
    asked: BTreeMap<String, usize>,
    compile_fixes: BTreeMap<String, usize>,
    /// Functions given up on, with the last reason.
    failed: BTreeMap<String, String>,
    /// Feedback requests sent.
    feedback_rounds: usize,
    notes: Vec<String>,
}

/// Whether `slot` is a module value (a constant the rules could not write
/// as a literal), not a function.
fn is_value(slot: &Slot) -> bool {
    matches!(slot.kind, SlotKind::Constant | SlotKind::SharedConstant)
}

/// Whether `slot` is the constructor of a class.
fn is_constructor(slot: &Slot) -> bool {
    matches!(slot.kind, SlotKind::Constructor)
}

/// Whether `text` has `name` as a whole name: no letter, digit, `_` or
/// `$` right before or after it. A name that is not known counts as there.
pub(super) fn has_name(text: &str, name: &str) -> bool {
    if name.is_empty() {
        return true;
    }
    let part = |c: char| c.is_alphanumeric() || c == '_' || c == '$';
    text.match_indices(name).any(|(at, found)| {
        !text[..at].chars().next_back().is_some_and(part)
            && !text[at + found.len()..].chars().next().is_some_and(part)
    })
}

/// The name a module value has in the original: the part after the last
/// dot of what the frontend calls it. Empty when it is not known.
fn original_name(slot: &Slot) -> &str {
    slot.ts_name.rsplit('.').next().unwrap_or_default()
}

/// What of a function's original can read a module value: all of it, or
/// for a function of a Python file the text without the type hints of
/// its signature ([`python::without_hints`]). A hint names types, and in
/// the Python frontend `UserId = NewType("UserId", int)` and `Names =
/// Sequence[str]` stay module values: asked for, such a value has no
/// Rust form to write, and left unwritten it stood in the way of
/// acceptance (re-review of PR #179).
fn reading(slot: &Slot) -> Cow<'_, str> {
    if slot.ts_file.ends_with(".py") {
        python::without_hints(&slot.ts_source)
    } else {
        Cow::Borrowed(slot.ts_source.as_str())
    }
}

/// The name the class of the constructor `slot` has in the original: the
/// part after the last dot of the name its struct is listed under in
/// `structs` (the skeleton's `classes`: file and class name to Rust
/// module and struct). Empty when it is not known.
fn class_name<'s>(
    slot: &Slot,
    structs: &'s BTreeMap<(String, String), (String, String)>,
) -> &'s str {
    let Some(owner) = slot.owner.as_deref() else {
        return "";
    };
    structs
        .iter()
        .find(|((file, _), (module, name))| {
            *file == slot.ts_file && *module == slot.module && name == owner
        })
        .map_or("", |((_, class), _)| {
            class.rsplit('.').next().unwrap_or_default()
        })
}

/// Whether the `use` line `line` brings `name` in under another name
/// (`name as other`).
fn renames(line: &str, name: &str) -> bool {
    let part = |c: char| c.is_alphanumeric() || c == '_';
    line.match_indices(name).any(|(at, found)| {
        !line[..at].chars().next_back().is_some_and(part)
            && line[at + found.len()..].starts_with(" as ")
    })
}

/// The ids of the slots among `slots` that nothing of the core reaches:
/// the module values nothing reads, and the constructors of the record
/// classes nothing builds.
///
/// A value is read when a function of the core (one the rules wrote too)
/// names it in its original ([`reading`]), when a value that is read or
/// a constructor that is reached does, when another part of the original
/// the model is shown does (`extra`, and the `classes` shown whole: a
/// field of a class may start from a value, and no slot holds that
/// line), or when another module imports it. A partial core keeps every
/// value of its modules (`core_crate::prune`), also the ones only code
/// left in the original uses. Such a value is not asked for: its answer
/// would be compiled and reported for nothing, a missing one would stand
/// in the way of acceptance, and `K = TypeVar("K")` has no Rust form at
/// all (review of PR #179).
///
/// A Python core keeps every record class of the program too, each with
/// its constructor, whatever was chosen. The rules write most of those
/// constructors; one they leave to the model (a default that is no
/// literal) was asked for although no function of the core builds the
/// class, and left unwritten it stood in the way of acceptance like such
/// a value (second re-review of PR #179). The boundary builds a record
/// field by field and never through its constructor, so only the core's
/// own code reaches one: a text as above that names the class as the
/// original does (`structs`: the skeleton's `classes`), a member of the
/// class in the core (it can build its own class without the name:
/// `cls(..)`), or a module that brings the class in under another name,
/// which is not looked for. The constructor of a class shown whole
/// (`classes`: the exception classes) is not weighed: it is asked for
/// as before, with the class as its original.
///
/// The names are looked for as text. A name only in a comment, in a
/// string or of a local variable still counts, so what is reached is not
/// left out. One left out wrongly (a name put together at run time)
/// keeps the skeleton's `todo!()`, panics where it is used and fails the
/// comparison.
fn unreached<'a>(
    slots: &'a [Slot],
    modules: &[RustModule],
    structs: &BTreeMap<(String, String), (String, String)>,
    extra: &[(String, String)],
    classes: &[prompt::ClassSource],
) -> BTreeSet<&'a str> {
    let whole = |slot: &Slot| {
        classes
            .iter()
            .any(|c| c.module == slot.module && Some(c.owner.as_str()) == slot.owner.as_deref())
    };
    let weighed = |slot: &Slot| is_value(slot) || (is_constructor(slot) && !whole(slot));
    let candidates: Vec<&Slot> = slots.iter().filter(|s| weighed(s)).collect();
    let mut texts: Vec<Cow<'_, str>> = slots
        .iter()
        .filter(|s| !weighed(s))
        .map(reading)
        .chain(extra.iter().map(|(_, text)| Cow::Borrowed(text.as_str())))
        .chain(classes.iter().map(|c| Cow::Borrowed(c.source.as_str())))
        .collect();
    let imported = |slot: &Slot| {
        let from = format!("use crate::{}::", slot.module);
        modules
            .iter()
            .filter(|m| m.name != slot.module)
            .flat_map(|m| m.header.lines())
            .any(|line| line.trim_start().starts_with(&from) && has_name(line, &slot.name))
    };
    // A member of the constructor's class other than the constructor.
    let has_member = |slot: &Slot| {
        slots.iter().any(|s| {
            !is_value(s) && !is_constructor(s) && s.module == slot.module && s.owner == slot.owner
        })
    };
    let renamed = |slot: &Slot| {
        slot.owner.as_deref().is_some_and(|owner| {
            modules
                .iter()
                .flat_map(|m| m.header.lines())
                .any(|line| line.contains("use crate::") && renames(line, owner))
        })
    };
    let mut reached: BTreeSet<&str> = BTreeSet::new();
    loop {
        let before = reached.len();
        for slot in &candidates {
            if reached.contains(slot.id.as_str()) {
                continue;
            }
            // Without a name to look for, nothing shows it is not reached.
            let found = if is_value(slot) {
                let name = original_name(slot);
                name.is_empty() || imported(slot) || texts.iter().any(|text| has_name(text, name))
            } else {
                let name = class_name(slot, structs);
                name.is_empty()
                    || has_member(slot)
                    || renamed(slot)
                    || texts.iter().any(|text| has_name(text, name))
            };
            if found {
                reached.insert(&slot.id);
                texts.push(Cow::Borrowed(slot.ts_source.as_str()));
            }
        }
        if reached.len() == before {
            break;
        }
    }
    candidates
        .into_iter()
        .map(|s| s.id.as_str())
        .filter(|id| !reached.contains(id))
        .collect()
}

/// The slots the rules left a body to, apart: the ones the model writes,
/// and the ones nothing of the core reaches, which it is not asked for
/// ([`unreached`]): module values, and constructors of record classes.
fn asked_and_left_out<'a>(job: &Job<'a>) -> (Vec<&'a Slot>, Vec<&'a Slot>) {
    let core: &'a Skeleton = job.core;
    let left = unreached(
        &core.slots,
        &core.modules,
        &core.classes,
        &job.extra,
        &job.classes,
    );
    core.slots
        .iter()
        .filter(|s| s.rule_body.is_none())
        .partition(|s| !left.contains(s.id.as_str()))
}

/// What the model writes.
fn model_slots<'a>(job: &Job<'a>) -> Vec<&'a Slot> {
    asked_and_left_out(job).0
}

/// Whether `filled` holds no code of the model's.
fn nothing_filled(filled: &Filled) -> bool {
    filled.functions.is_empty()
        && filled.items.is_empty()
        && filled.methods.is_empty()
        && filled.uses.values().all(BTreeSet::is_empty)
}

/// The ids of the slots the model was asked for whose body is not in
/// `filled`.
fn missing_bodies(job: &Job<'_>, filled: &Filled) -> Vec<String> {
    model_slots(job)
        .into_iter()
        .filter(|s| !filled.contains(&s.id))
        .map(|s| s.id.clone())
        .collect()
}

/// The core with `candidate` in place against the checks a build of it
/// starts with: `Some(reasons)` when a build would refuse it. The copy
/// is checked in a folder of its own, and its path is taken out of the
/// reasons (they go into a prompt).
fn refusal(job: &Job<'_>, candidate: &Filled) -> Result<Option<Vec<String>>, Error> {
    let rendered = core_crate::filled_library(job.core, candidate);
    let dir = fsutil::temp_dir("rustport-partial-answer-")
        .map_err(|e| Error::failed(format!("임시 폴더를 만들지 못했습니다: {e}")))?;
    let written = convert::write_crate(dir.path(), &rendered.files);
    let checked =
        written.map(|()| compare::check_core_source(dir.path(), job.core.runtime(), job.records));
    let mut prefixes = vec![format!("{}/", dir.path().display())];
    if let Ok(real) = fs::canonicalize(dir.path()) {
        prefixes.push(format!("{}/", real.display()));
    }
    fsutil::remove_temp(dir);
    Ok(checked?.err().map(|refused| {
        refused
            .reasons()
            .into_iter()
            .map(|reason| {
                prefixes
                    .iter()
                    .fold(reason, |text, prefix| text.replace(prefix.as_str(), ""))
            })
            .collect()
    }))
}

/// Puts an answer into the state when a build would take the core with
/// it; otherwise the whole answer is left out and the reasons are added
/// to `problems` for the next request. Returns whether the state changed.
fn take_answer(
    job: &Job<'_>,
    scrub: &Scrub,
    state: &mut State,
    answer: &accept::Answer,
    problems: &mut Vec<Problem>,
) -> Result<bool, Error> {
    if answer.accepted_ids().is_empty() && answer.uses.is_empty() {
        return Ok(false);
    }
    let mut candidate = state.filled.clone();
    answer.apply(&mut candidate);
    match refusal(job, &candidate)? {
        None => {
            state.filled = candidate;
            state.notes.extend(answer.dropped.iter().cloned());
            Ok(true)
        }
        Some(reasons) => {
            for reason in reasons {
                let message = scrub.clean(&reason);
                state.notes.push(format!(
                    "응답을 받지 않았습니다(빌드 전 검사가 허용하지 않는 내용): {message}"
                ));
                problems.push(Problem { id: None, message });
            }
            Ok(false)
        }
    }
}

/// Step 1: asks for every function, module by module. A module is asked
/// again, with the reasons, while functions are missing from the accepted
/// answers, up to `compile_retries` more times.
fn fill_modules(
    job: &Job<'_>,
    shown: &Shown<'_>,
    scrub: &Scrub,
    llm: &mut Llm<'_>,
    state: &mut State,
    limits: Limits,
) -> Result<(), Error> {
    let (asked, left_out) = asked_and_left_out(job);
    let (values, constructors): (Vec<&Slot>, Vec<&Slot>) =
        left_out.iter().copied().partition(|s| is_value(s));
    for (slots, what) in [
        (&values, "core의 어떤 함수도 읽지 않는 모듈 값"),
        (
            &constructors,
            "core의 어떤 함수도 만들지 않는 클래스의 생성자",
        ),
    ] {
        if slots.is_empty() {
            continue;
        }
        let ids: Vec<String> = slots.iter().map(|s| s.id.clone()).collect();
        let note = format!(
            "{what} {}개는 모델에 묻지 않습니다(core에는 뼈대대로 남습니다): {}",
            ids.len(),
            some_names(&ids)
        );
        say!("{note}");
        state.notes.push(note);
    }
    // Each module with a function to ask for takes a request of its own.
    let modules: BTreeSet<&str> = asked.iter().map(|s| s.module.as_str()).collect();
    let instead = "--partial에 함수를 더 적게 고르거나, 뼈대만 쓰려면 --skeleton-only를 붙이세요";
    if llm.expect_modules(modules.len(), instead).is_err() {
        return Ok(());
    }
    for module in &job.core.modules {
        let slots: Vec<&Slot> = asked
            .iter()
            .copied()
            .filter(|s| s.module == module.name)
            .collect();
        if slots.is_empty() {
            continue;
        }
        say!(
            "모듈 {}: 함수 {}개의 본문을 모델에 묻습니다",
            module.name,
            slots.len()
        );
        let mut problems: Vec<Problem> = Vec::new();
        let mut last_prompt: Option<String> = None;
        for _ in 0..=limits.compile_retries {
            let missing: Vec<&Slot> = slots
                .iter()
                .copied()
                .filter(|s| !state.filled.contains(&s.id))
                .collect();
            if missing.is_empty() {
                break;
            }
            let text = prompt::fill(shown, &state.filled, &module.name, &missing, &problems);
            // The same request would only get the same answer again.
            if last_prompt.as_deref() == Some(text.as_str()) {
                state.notes.push(format!(
                    "채우기 요청({})이 바로 앞 요청과 같아 다시 묻지 않았습니다",
                    module.name
                ));
                break;
            }
            last_prompt = Some(text.clone());
            let sent = llm.calls.len();
            let answer_text = llm.ask("fill", Some(&module.name), text);
            // Counted when the request went out, whatever came back; a
            // request the call limit held back asked nothing.
            if llm.calls.len() > sent {
                for slot in &missing {
                    *state.asked.entry(slot.id.clone()).or_default() += 1;
                }
            }
            let Ok(answer_text) = answer_text else {
                return Ok(());
            };
            let wanted: BTreeSet<String> = missing.iter().map(|s| s.id.clone()).collect();
            let answer = accept::read(
                &Ask {
                    skeleton: job.core,
                    default_module: Some(&module.name),
                    wanted: &wanted,
                    require_all: true,
                },
                &answer_text,
            );
            for problem in &answer.problems {
                state.notes.push(format!(
                    "채우기 응답에서 받지 않은 부분({}): {}",
                    problem.id.as_deref().unwrap_or(&module.name),
                    problem.message
                ));
            }
            problems = answer.problems.clone();
            take_answer(job, scrub, state, &answer, &mut problems)?;
        }
        for slot in &slots {
            if !state.filled.contains(&slot.id) {
                let why = problems
                    .iter()
                    .find(|p| p.id.as_deref() == Some(slot.id.as_str()))
                    .or_else(|| problems.iter().find(|p| p.id.is_none()))
                    .map_or("응답에 이 함수가 없습니다", |p| {
                        p.message.as_str()
                    });
                state.failed.insert(
                    slot.id.clone(),
                    format!("받아들일 수 있는 본문을 받지 못했습니다: {why}"),
                );
            }
        }
    }
    Ok(())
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

/// The first line of the first message.
fn first_line(messages: &[String]) -> &str {
    messages
        .first()
        .and_then(|m| m.lines().next())
        .unwrap_or("")
}

/// A function whose compile errors outlived its retries: a slot with a
/// rules' signature goes back to `todo!()`, anything else is dropped.
/// Returns false when there was no code of the model's to take out.
fn give_up(core: &Skeleton, state: &mut State, id: &str, messages: &[String]) -> bool {
    let first = first_line(messages).to_string();
    if !state.filled.remove(id) {
        return false;
    }
    if core.slot(id).is_some() {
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

/// Compiler errors of a failed check that an error's log shows.
const SHOWN_ERRORS: usize = 5;

/// The error of a failed `cargo check` with the compiler's errors in the
/// core's files as its log. The check asks cargo for JSON messages, so
/// cargo's own text ends at "could not compile" and says nothing of why
/// (review of PR #179).
fn with_compile_errors(failure: CheckFailure) -> Error {
    let errors = verify::compile_errors(&failure.messages);
    if errors.is_empty() {
        return failure.error;
    }
    let mut log = String::new();
    for error in errors.iter().take(SHOWN_ERRORS) {
        log.push_str(error.text.trim_end());
        log.push('\n');
    }
    if errors.len() > SHOWN_ERRORS {
        log.push_str(&format!(
            "(컴파일 오류 {}개 더)\n",
            errors.len() - SHOWN_ERRORS
        ));
    }
    if let Some(cargo) = failure.error.log() {
        log.push_str(cargo);
    }
    failure.error.with_log(log)
}

/// How the compile loop ended.
enum Compiled {
    /// The core in the folder passes `cargo check` with the bind crate.
    Yes,
    /// It does not, and asking cannot change that; why.
    No(String),
}

/// Step 2: writes the core and runs `cargo check` until it passes, asking
/// the model to fix the errors in its own code. Mirrors a whole
/// conversion's loop (`verify`): a model's `use` line the compiler
/// refuses is taken out, a function is asked `compile_retries` times and
/// then given up, and an error in code the model did not write ends the
/// loop, since asking cannot fix it.
fn compile_until_ok(
    job: &Job<'_>,
    shown: &Shown<'_>,
    scrub: &Scrub,
    llm: &mut Llm<'_>,
    state: &mut State,
    target: &Path,
    limits: Limits,
) -> Result<Compiled, Error> {
    let out = &job.options.out;
    let max_rounds = 2 + model_slots(job).len() * (limits.compile_retries + 1);
    // What the answer check refused of each module's last fix, and that
    // request: only the round right after a refusal quotes it.
    let mut refused: BTreeMap<String, Vec<Problem>> = BTreeMap::new();
    let mut asked: BTreeMap<String, String> = BTreeMap::new();
    for _ in 0..max_rounds {
        let rendered = core_crate::filled_library(job.core, &state.filled);
        convert::write_crate(&out.join("core"), &rendered.files)?;
        let Some(failure) = (job.check_core)(out, Some(target), job.isolation)? else {
            return Ok(Compiled::Yes);
        };
        let errors = verify::compile_errors(&failure.messages);
        if errors.is_empty() {
            // cargo failed with no error in the core's own files (the
            // bind crate against a signature, a step that is no compile).
            return Ok(Compiled::No(format!(
                "cargo check가 core의 코드 밖에서 실패했습니다: {}",
                failure.error.message()
            )));
        }
        // A `use` line of the model's that does not resolve: taken out.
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
                .and_then(|t| t.lines().nth(error.line.saturating_sub(1)))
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
            return Ok(Compiled::No(format!(
                "컴파일 오류가 함수 밖에 있습니다: {}",
                first_line(&unplaced)
            )));
        }
        let mut by_module: BTreeMap<String, BTreeMap<String, Vec<String>>> = BTreeMap::new();
        let mut gave_up = false;
        for (id, messages) in placed {
            let outside = || {
                Compiled::No(format!(
                    "컴파일 오류가 모델이 쓰지 않은 코드에 있습니다({id}): {}",
                    first_line(&messages)
                ))
            };
            if !state.filled.contains(&id) {
                return Ok(outside());
            }
            let fixes = state.compile_fixes.get(&id).copied().unwrap_or(0);
            if fixes >= limits.compile_retries {
                if !give_up(job.core, state, &id, &messages) {
                    return Ok(outside());
                }
                gave_up = true;
                continue;
            }
            let module = id.split("::").next().unwrap_or_default().to_string();
            by_module.entry(module).or_default().insert(id, messages);
        }
        if by_module.is_empty() {
            if gave_up {
                continue;
            }
            return Ok(Compiled::No(
                "컴파일 오류를 함수에 놓지 못했습니다".to_string(),
            ));
        }
        let mut quoted = std::mem::take(&mut refused);
        for (module, errors) in by_module {
            let code = rendered
                .files
                .get(&format!("src/{module}.rs"))
                .cloned()
                .unwrap_or_default();
            let problems = quoted.remove(&module).unwrap_or_default();
            let slots: Vec<&Slot> = errors.keys().filter_map(|id| job.core.slot(id)).collect();
            let errors: BTreeMap<String, Vec<String>> = errors
                .into_iter()
                .map(|(id, messages)| {
                    let shown = messages.iter().map(|m| scrub.compile_error(m)).collect();
                    (id, shown)
                })
                .collect();
            let text = prompt::compile_fix(
                shown,
                &state.filled,
                &module,
                &code,
                &slots,
                &errors,
                &problems,
            );
            // Refused again the same way, on the same code and errors:
            // the request is the one just asked. These functions are
            // given up as when their fixes run out.
            if !problems.is_empty() && asked.get(&module) == Some(&text) {
                state.notes.push(format!(
                    "컴파일 수정 요청({module})이 바로 앞 요청과 같아 다시 묻지 않았습니다(받지 않은 이유, 코드, 오류가 그대로입니다)"
                ));
                for (id, messages) in &errors {
                    if !give_up(job.core, state, id, messages) {
                        return Ok(Compiled::No(format!(
                            "컴파일 오류가 모델이 쓰지 않은 코드에 있습니다({id}): {}",
                            first_line(messages)
                        )));
                    }
                }
                continue;
            }
            asked.insert(module.clone(), text.clone());
            let wanted: BTreeSet<String> = errors
                .keys()
                .filter(|id| job.core.slot(id).is_some())
                .cloned()
                .collect();
            say!(
                "모듈 {module}: 컴파일 오류 {}곳을 모델에 묻습니다",
                errors.len()
            );
            let sent = llm.calls.len();
            let answer_text = llm.ask("compile_fix", Some(&module), text);
            // Counted when the request went out, whatever came back.
            if llm.calls.len() > sent {
                for id in errors.keys() {
                    *state.compile_fixes.entry(id.clone()).or_default() += 1;
                    *state.asked.entry(id.clone()).or_default() += 1;
                }
            }
            let Ok(answer_text) = answer_text else {
                return Ok(Compiled::No(
                    "모델 호출이 멈춰 컴파일 오류를 고치지 못했습니다".to_string(),
                ));
            };
            let answer = accept::read(
                &Ask {
                    skeleton: job.core,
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
            let mut problems = answer.problems.clone();
            take_answer(job, scrub, state, &answer, &mut problems)?;
            if !problems.is_empty() {
                refused.insert(module.clone(), problems);
            }
        }
    }
    Ok(Compiled::No(
        "cargo check 반복 횟수 상한에 닿았습니다".to_string(),
    ))
}

/// The conditions of acceptance (issue #110), each read from
/// `compare --partial`'s own report. A key that is missing or of another
/// type fails its condition: nothing is accepted on a guess.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Verdict {
    /// `compare --partial` passed.
    pub compare_passed: bool,
    /// Every case gives what the original gives.
    pub cases_same: bool,
    /// No call of a function differs from the original's.
    pub functions_same: bool,
    /// No call failed in the core.
    pub core_failures_none: bool,
    /// Every chosen function was compared, and every case's calls were
    /// recorded.
    pub all_compared: bool,
    /// Why each condition that failed did.
    pub reasons: Vec<String>,
    /// How far from acceptance, smaller is nearer: cases that differ,
    /// calls that differ or failed, things not compared.
    #[serde(skip)]
    distance: (u64, u64, u64),
}

impl Verdict {
    /// Whether every condition holds.
    pub fn accepted(&self) -> bool {
        self.compare_passed
            && self.cases_same
            && self.functions_same
            && self.core_failures_none
            && self.all_compared
    }

    /// Whether only something that was not compared is in the way: every
    /// case gives what the original gives, no call differs and none
    /// failed in the core. What is compared is decided by the cases and
    /// the original program (the calls are the ones it makes), so no
    /// answer of the model changes it.
    fn only_uncompared(&self) -> bool {
        self.cases_same && self.functions_same && self.core_failures_none && !self.all_compared
    }
}

/// Why the loop ends without another request when only things that were
/// not compared are left ([`Verdict::only_uncompared`]).
const NOT_COMPARED: &str = "원본과 다르거나 core에서 실패한 것은 없고 대조되지 않은 것만 남았습니다. 무엇이 대조되는지는 케이스와 원본 프로그램이 정하므로 모델에 다시 묻지 않았습니다";

/// `a, b, c` of the first names, and how many more.
fn some_names(names: &[String]) -> String {
    const SHOWN: usize = 8;
    let mut text = names
        .iter()
        .take(SHOWN)
        .map(|n| crate::text::escape_controls(n))
        .collect::<Vec<_>>()
        .join(", ");
    if names.len() > SHOWN {
        text.push_str(&format!(" 외 {}개", names.len() - SHOWN));
    }
    text
}

/// Reads the verdict from the report `compare --partial` wrote (`report`,
/// its text) and from what the command returned (`passed`).
pub fn verdict(report: &str, passed: bool, selected: &[String]) -> Verdict {
    let mut v = Verdict {
        compare_passed: passed,
        cases_same: false,
        functions_same: false,
        core_failures_none: false,
        all_compared: false,
        reasons: Vec::new(),
        distance: (u64::MAX, u64::MAX, u64::MAX),
    };
    let value: Value = match serde_json::from_str(report) {
        Ok(value) => value,
        Err(e) => {
            v.reasons
                .push(format!("비교 보고서를 읽지 못했습니다: {e}"));
            return v;
        }
    };
    if !passed {
        v.reasons
            .push("compare --partial이 통과하지 않았습니다".to_string());
    }

    // Every case the same.
    let mut differing_cases = u64::MAX;
    match value["cases"].as_array() {
        None => v
            .reasons
            .push("비교 보고서에 cases 배열이 없습니다".to_string()),
        Some(cases) if cases.is_empty() => v
            .reasons
            .push("비교한 케이스가 하나도 없습니다".to_string()),
        Some(cases) => {
            let differing: Vec<String> = cases
                .iter()
                .filter(|case| case["status"].as_str() != Some("pass"))
                .map(|case| case["name"].as_str().unwrap_or("?").to_string())
                .collect();
            let same = cases.len() - differing.len();
            differing_cases = differing.len() as u64;
            v.cases_same = differing.is_empty();
            if !differing.is_empty() {
                v.reasons.push(format!(
                    "케이스 {}개 중 {}개가 원본과 다릅니다: {}",
                    cases.len(),
                    differing.len(),
                    some_names(&differing)
                ));
            }
            if value["passed"].as_u64() != Some(same as u64) {
                v.cases_same = false;
                v.reasons
                    .push("비교 보고서의 passed가 통과한 케이스 수와 다릅니다".to_string());
            }
        }
    }

    // No function differs, and no call failed in the core.
    let mut failures = u64::MAX;
    let functions = value["functions"].as_object();
    match functions {
        None => v
            .reasons
            .push("비교 보고서에 functions 객체가 없습니다".to_string()),
        Some(functions) => {
            let mut same = true;
            let mut core_clean = true;
            let mut count: u64 = 0;
            for (id, entry) in functions {
                let id = crate::text::escape_controls(id);
                if entry.get("error").is_some_and(|e| !e.is_null()) {
                    same = false;
                    count = count.saturating_add(1);
                    v.reasons.push(format!("{id}: 함수를 대조하지 못했습니다"));
                }
                match entry["different"].as_u64() {
                    Some(0) => {}
                    Some(n) => {
                        same = false;
                        count = count.saturating_add(n);
                        v.reasons.push(format!("{id}: 함수 대조 차이 {n}건"));
                    }
                    None => {
                        same = false;
                        count = count.saturating_add(1);
                        v.reasons
                            .push(format!("{id}: 비교 보고서에 different 값이 없습니다"));
                    }
                }
                match entry.get("args_changed").map(Value::as_u64) {
                    None | Some(Some(0)) => {}
                    Some(Some(n)) => {
                        same = false;
                        count = count.saturating_add(n);
                        v.reasons.push(format!("{id}: 인자를 바꾼 호출 {n}건"));
                    }
                    Some(None) => {
                        same = false;
                        count = count.saturating_add(1);
                        v.reasons
                            .push(format!("{id}: args_changed 값이 수가 아닙니다"));
                    }
                }
                match entry["core_failed"].as_u64() {
                    Some(0) => {}
                    Some(n) => {
                        core_clean = false;
                        count = count.saturating_add(n);
                        v.reasons.push(format!("{id}: core 실패 {n}건"));
                    }
                    None => {
                        core_clean = false;
                        count = count.saturating_add(1);
                        v.reasons
                            .push(format!("{id}: 비교 보고서에 core_failed 값이 없습니다"));
                    }
                }
            }
            // The linking code's own judgment, case by case and summed.
            match value["core_failed"].as_object() {
                Some(kinds) if kinds.is_empty() => {}
                Some(kinds) => {
                    core_clean = false;
                    let total: u64 = kinds.values().filter_map(Value::as_u64).sum();
                    count = count.saturating_add(total.max(1));
                    v.reasons
                        .push(format!("케이스에서 core 실패 {}건", total.max(1)));
                }
                None => {
                    core_clean = false;
                    count = count.saturating_add(1);
                    v.reasons
                        .push("비교 보고서에 core_failed 객체가 없습니다".to_string());
                }
            }
            let case_failures = value["cases"].as_array().is_some_and(|cases| {
                cases.iter().all(|case| {
                    case["core_failed"]
                        .as_object()
                        .is_some_and(|f| f.is_empty())
                })
            });
            if !case_failures && core_clean {
                core_clean = false;
                count = count.saturating_add(1);
                v.reasons
                    .push("케이스의 core_failed가 비어 있지 않거나 없습니다".to_string());
            }
            v.functions_same = same;
            v.core_failures_none = core_clean;
            failures = count;
        }
    }

    // Everything was compared.
    let mut uncompared = u64::MAX;
    match (
        value["unchecked_functions"].as_array(),
        value["unrecorded_cases"].as_array(),
    ) {
        (Some(unchecked), Some(unrecorded)) => {
            let names = |list: &Vec<Value>| -> Vec<String> {
                list.iter()
                    .map(|n| n.as_str().unwrap_or("?").to_string())
                    .collect()
            };
            let missing: Vec<String> = selected
                .iter()
                .filter(|id| !functions.is_some_and(|f| f.contains_key(id.as_str())))
                .cloned()
                .collect();
            if !unchecked.is_empty() {
                v.reasons.push(format!(
                    "대조되지 않은 함수 {}개: {}",
                    unchecked.len(),
                    some_names(&names(unchecked))
                ));
            }
            if !unrecorded.is_empty() {
                v.reasons.push(format!(
                    "호출을 기록하지 못한 케이스 {}개: {}",
                    unrecorded.len(),
                    some_names(&names(unrecorded))
                ));
            }
            if !missing.is_empty() {
                v.reasons.push(format!(
                    "고른 함수가 비교 보고서에 없습니다: {}",
                    some_names(&missing)
                ));
            }
            uncompared = (unchecked.len() + unrecorded.len() + missing.len()) as u64;
            v.all_compared = uncompared == 0;
        }
        _ => v.reasons.push(
            "비교 보고서에 unchecked_functions나 unrecorded_cases 배열이 없습니다".to_string(),
        ),
    }
    v.distance = (differing_cases, failures, uncompared);
    v
}

/// The first `max` characters of `text`, and how much was cut.
fn capped(text: &str, max: usize) -> String {
    let total = text.chars().count();
    if total <= max {
        return text.to_string();
    }
    let kept: String = text.chars().take(max).collect();
    format!("{kept} ...[cut: {} more characters]", total - max)
}

/// The counts of a function entry the model is shown, in this order.
const COUNT_KEYS: &[&str] = &[
    "calls",
    "compared",
    "same",
    "different",
    "core_failed",
    "args_changed",
    "core_int_range",
    "unusable",
    "original_differs",
];
/// The calls of a function entry the model is shown, with what each list
/// holds.
const CALL_KEYS: &[(&str, &str)] = &[
    ("shown", "calls whose result differs from the original's"),
    ("core_failed_shown", "calls that failed in the core"),
    (
        "args_changed_shown",
        "calls where the core would change an argument",
    ),
    (
        "core_int_range_shown",
        "calls the core sent back to the original for an int outside i64",
    ),
];

/// A map of the report (counts by reason, by kind, by function) as the
/// model is shown it: at most [`SHOWN_ENTRIES`] entries and
/// [`MISMATCH_CHARS`] characters, with how much was left out. The keys of
/// such a map come from the program that was run, so neither their number
/// nor their length is known.
fn capped_map(map: &serde_json::Map<String, Value>) -> String {
    let kept: serde_json::Map<String, Value> = map
        .iter()
        .take(SHOWN_ENTRIES)
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect();
    let mut text = capped(&Value::Object(kept).to_string(), MISMATCH_CHARS);
    if map.len() > SHOWN_ENTRIES {
        text.push_str(&format!(
            " ...[cut: {} more entries]",
            map.len() - SHOWN_ENTRIES
        ));
    }
    text
}

/// What `compare --partial` reported, as the model is shown it: the
/// cases that differ with their differences, every function's counts and
/// the calls the report shows, and what was not compared. Only the keys
/// listed here are read, so no time measured in this run gets into a
/// prompt (a recording is keyed on the prompt). What the program that was
/// run decides the size of is cut at a length: the cases that differ and
/// their differences, the calls, the maps by reason, kind or function,
/// and the names of cases and of functions not compared. The list of
/// function entries is not cut; it holds the chosen functions. The paths
/// of this machine must be out of `report` already ([`Scrub::findings`]):
/// a value is cut by its length, and a path left in it would move the
/// cut.
pub fn findings(report: &Value) -> String {
    use std::fmt::Write as _;
    let mut out = String::new();
    let cases: &[Value] = report["cases"].as_array().map_or(&[], Vec::as_slice);
    let differing: Vec<&Value> = cases
        .iter()
        .filter(|case| case["status"].as_str() != Some("pass"))
        .collect();
    let _ = writeln!(
        out,
        "Cases: {} of {} give what the original gives.",
        cases.len() - differing.len(),
        cases.len()
    );
    for case in differing.iter().take(SHOWN_CASES) {
        let _ = writeln!(
            out,
            "- case `{}` ({}):",
            capped(case["name"].as_str().unwrap_or("?"), NAME_CHARS),
            capped(case["status"].as_str().unwrap_or("?"), NAME_CHARS)
        );
        if let Some(error) = case["error"].as_str() {
            let _ = writeln!(out, "  {}", capped(error, MISMATCH_CHARS));
        }
        let mismatches: &[Value] = case["mismatches"].as_array().map_or(&[], Vec::as_slice);
        for mismatch in mismatches.iter().take(SHOWN_MISMATCHES) {
            let text = match mismatch.as_str() {
                Some(text) => text.to_string(),
                None => mismatch.to_string(),
            };
            let _ = writeln!(out, "  - {}", capped(&text, MISMATCH_CHARS));
        }
        if mismatches.len() > SHOWN_MISMATCHES {
            let _ = writeln!(
                out,
                "  - ({} more differences)",
                mismatches.len() - SHOWN_MISMATCHES
            );
        }
        if let Some(failed) = case["core_failed"].as_object().filter(|f| !f.is_empty()) {
            let _ = writeln!(
                out,
                "  calls that failed in the core, by function and kind: {}",
                capped_map(failed)
            );
        }
    }
    if differing.len() > SHOWN_CASES {
        let _ = writeln!(
            out,
            "- ({} more cases differ)",
            differing.len() - SHOWN_CASES
        );
    }
    if let Some(reasons) = report["fallback_reasons"]
        .as_object()
        .filter(|r| !r.is_empty())
    {
        let _ = writeln!(
            out,
            "Calls that went back to the original function, by reason: {}",
            capped_map(reasons)
        );
    }
    out.push_str(
        "\nFunctions, each call compared with the original (`expected` is what the original returned):\n",
    );
    let empty = serde_json::Map::new();
    for (id, entry) in report["functions"].as_object().unwrap_or(&empty) {
        let mut counts = Vec::new();
        for key in COUNT_KEYS {
            if let Some(n) = entry[*key].as_u64() {
                counts.push(format!("{key} {n}"));
            }
        }
        let _ = writeln!(out, "- `{id}`: {}", counts.join(", "));
        if let Some(error) = entry["error"].as_str() {
            let _ = writeln!(out, "  not compared: {}", capped(error, MISMATCH_CHARS));
        }
        for key in ["core_failed_kinds", "fallbacks"] {
            if let Some(map) = entry[key].as_object().filter(|m| !m.is_empty()) {
                let _ = writeln!(out, "  {key}: {}", capped_map(map));
            }
        }
        for (key, what) in CALL_KEYS {
            // Each different call once, the short ones first: a call
            // repeated says nothing new, and a long one is cut before the
            // place that differs shows (review of PR #180).
            let mut calls: Vec<String> = entry[*key]
                .as_array()
                .map_or(&[][..], Vec::as_slice)
                .iter()
                .map(Value::to_string)
                .collect();
            calls.sort_by(|a, b| {
                (a.chars().count(), a.as_str()).cmp(&(b.chars().count(), b.as_str()))
            });
            calls.dedup();
            if calls.is_empty() {
                continue;
            }
            let _ = writeln!(out, "  {what}:");
            for call in calls.iter().take(SHOWN_CALLS) {
                let _ = writeln!(out, "    {}", capped(call, CALL_CHARS));
            }
        }
    }
    // What was not compared. A function no call of which was recorded has
    // no entry above, or one with no call; one that has calls gave no
    // value of the core on any of them (each went back to the original or
    // could not be recorded), and the counts above say what became of
    // them.
    let unchecked = listed(report, "unchecked_functions");
    if !unchecked.is_empty() {
        out.push_str("Functions no call of which was compared:\n");
        for id in unchecked.iter().take(SHOWN_NAMES) {
            let calls = report["functions"][*id]["calls"].as_u64().unwrap_or(0);
            let why = if calls == 0 {
                "no call of it was recorded in any case (changing its code cannot alter that)"
            } else {
                "the core returned a value on none of its calls (its counts and `fallbacks` are above)"
            };
            let _ = writeln!(out, "- `{}`: {why}", capped(id, NAME_CHARS));
        }
        if unchecked.len() > SHOWN_NAMES {
            let _ = writeln!(out, "- ({} more functions)", unchecked.len() - SHOWN_NAMES);
        }
    }
    let unrecorded = listed(report, "unrecorded_cases");
    if !unrecorded.is_empty() {
        let shown: Vec<String> = unrecorded
            .iter()
            .take(SHOWN_NAMES)
            .map(|name| capped(name, NAME_CHARS))
            .collect();
        let _ = write!(
            out,
            "Cases whose calls could not be recorded: {}",
            shown.join(", ")
        );
        if unrecorded.len() > SHOWN_NAMES {
            let _ = write!(out, " ({} more cases)", unrecorded.len() - SHOWN_NAMES);
        }
        out.push('\n');
    }
    out
}

/// The strings of the array `key` of `report`.
fn listed<'a>(report: &'a Value, key: &str) -> Vec<&'a str> {
    report[key]
        .as_array()
        .map_or(&[][..], Vec::as_slice)
        .iter()
        .filter_map(Value::as_str)
        .collect()
}

/// Whether `c` can be part of a file or folder name in a path.
fn name_char(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '_' | '-' | '.')
}

/// `text` without the paths of this machine and this run, which change
/// from run to run (a recording is keyed on the prompt): every
/// `<temp>/<folder>` under one of `temp` becomes `<tmp>`, and each path of
/// `named` its name. A path is replaced only where it is not part of a
/// longer name.
pub fn scrub(text: &str, temp: &[String], named: &[(String, String)]) -> String {
    let mut out = text.to_string();
    for base in temp {
        let base = base.trim_end_matches('/');
        if base.is_empty() {
            continue;
        }
        let mut cleaned = String::with_capacity(out.len());
        let mut rest = out.as_str();
        while let Some(at) = rest.find(base) {
            cleaned.push_str(&rest[..at]);
            let after = &rest[at + base.len()..];
            let folder = after
                .strip_prefix('/')
                .map(|tail| tail.find(|c: char| !name_char(c)).unwrap_or(tail.len()))
                .filter(|len| *len > 0);
            match folder {
                // `<temp>/<folder>`: one temporary folder of this run.
                Some(len) => {
                    cleaned.push_str("<tmp>");
                    rest = &after[1 + len..];
                }
                None if after.chars().next().is_some_and(name_char) => {
                    // Part of a longer name: not this folder.
                    cleaned.push_str(base);
                    rest = after;
                }
                None => {
                    cleaned.push_str("<tmp>");
                    rest = after;
                }
            }
        }
        cleaned.push_str(rest);
        out = cleaned;
    }
    for (path, name) in named {
        let path = path.trim_end_matches('/');
        if path.len() < 2 {
            continue;
        }
        let mut cleaned = String::with_capacity(out.len());
        let mut rest = out.as_str();
        let mut before: Option<char> = None;
        while let Some(at) = rest.find(path) {
            let prev = rest[..at].chars().next_back().or(before);
            let after = &rest[at + path.len()..];
            let inside = prev.is_some_and(name_char) || after.chars().next().is_some_and(name_char);
            cleaned.push_str(&rest[..at]);
            cleaned.push_str(if inside { path } else { name.as_str() });
            before = path.chars().next_back();
            rest = after;
        }
        cleaned.push_str(rest);
        out = cleaned;
    }
    out
}

/// The paths of this run that must not get into a prompt.
struct Scrub {
    temp: Vec<String>,
    named: Vec<(String, String)>,
}

impl Scrub {
    fn new(options: &ConvertOptions, target: &Path) -> Scrub {
        // Both spellings of a path: as given and with links resolved.
        let spellings = |path: &Path| -> Vec<String> {
            let mut out = Vec::new();
            for one in [std::path::absolute(path).ok(), fs::canonicalize(path).ok()]
                .into_iter()
                .flatten()
            {
                let text = one.to_string_lossy().into_owned();
                if !out.contains(&text) {
                    out.push(text);
                }
            }
            out
        };
        let temp = fsutil::temp_base()
            .map(|base| spellings(&base))
            .unwrap_or_default();
        let mut named: Vec<(String, String)> = Vec::new();
        let mut places = vec![
            (options.out.as_path(), "<out>"),
            (options.project.as_path(), "<project>"),
            (target, "<target>"),
        ];
        // The recording folders: what stopped a run names them (a
        // request the replay folder does not hold), and that text goes
        // into the fill's report.
        if let Some(dir) = &options.replay {
            places.push((dir.as_path(), "<replay>"));
        }
        if let Some(dir) = &options.record_llm {
            places.push((dir.as_path(), "<recording>"));
        }
        for (path, name) in places {
            for text in spellings(path) {
                named.push((text, name.to_string()));
            }
        }
        if let Some(home) = std::env::var_os("HOME").map(PathBuf::from)
            && home.is_absolute()
        {
            for text in spellings(&home) {
                named.push((text, "~".to_string()));
            }
        }
        // A path inside another is replaced first.
        named.sort_by(|a, b| b.0.len().cmp(&a.0.len()).then_with(|| a.0.cmp(&b.0)));
        Scrub { temp, named }
    }

    /// `text` as it may go into a prompt: no path of this run, and no
    /// thread id in a panic line.
    fn clean(&self, text: &str) -> String {
        without_thread_ids(&scrub(text, &self.temp, &self.named))
    }

    /// Every string in `value` cleaned ([`Scrub::clean`]), the keys of
    /// its maps too.
    fn clean_strings(&self, value: &mut Value) {
        match value {
            Value::String(text) => *text = self.clean(text),
            Value::Array(items) => items.iter_mut().for_each(|v| self.clean_strings(v)),
            Value::Object(map) => {
                for (key, mut entry) in std::mem::take(map) {
                    self.clean_strings(&mut entry);
                    map.insert(self.clean(&key), entry);
                }
            }
            _ => {}
        }
    }

    /// What the comparison reported, as a feedback request shows it
    /// ([`findings`]). The paths are taken out of the report's strings
    /// first and the values are cut to length after. Cut first, a long
    /// difference would end at another place on a machine whose paths
    /// are longer, and a path cut in half would stay in the prompt; a
    /// recording is keyed on the prompt (review of PR #179).
    fn findings(&self, report: &Value) -> String {
        let mut cleaned = report.clone();
        self.clean_strings(&mut cleaned);
        findings(&cleaned)
    }

    /// What a feedback request shows of a comparison that did not finish:
    /// a signal (`signal`, as [`compare::calls_signal`] gives it) ended
    /// the process that calls the core's functions with the recorded
    /// calls, and `log` is what it wrote last. A recursion without an end
    /// overflows the stack and takes the process with it; no panic is
    /// caught then, and no report is written. The model is shown that
    /// much, as it is shown a difference: a fill that just stopped here
    /// would throw away the answers it paid for (security review of PR
    /// #179). The paths are taken out of `log` before it is cut.
    fn died(&self, signal: &str, log: Option<&str>) -> String {
        let mut text = format!(
            "The comparison did not finish: `{signal}` ended the process that calls the core's functions with the recorded calls, before it reported a call. That is the core's doing more often than not. A recursion that does not end, or one much deeper than the original's, overflows the stack, and the process ends with a signal (11 or 6) instead of a panic.\n"
        );
        if let Some(log) = log.map(str::trim).filter(|log| !log.is_empty()) {
            text.push_str("What the process wrote last:\n");
            text.push_str(&capped(&self.clean(log), MISMATCH_CHARS));
            text.push('\n');
        }
        text
    }

    /// One compiler error as a compile fix request shows it: without
    /// this machine's paths ([`Scrub::clean`]) and without the lines in
    /// which rustc says where it wrote the full name of a long type.
    /// That file's name holds a hash that changes from run to run, so a
    /// request quoting it would never replay from its recording, and an
    /// answer that leaves out a `collect()` is enough for such a line
    /// (security review of PR #179). The model cannot read the file
    /// anyway.
    fn compile_error(&self, text: &str) -> String {
        let kept: Vec<&str> = text
            .lines()
            .filter(|line| !names_long_type_file(line))
            .collect();
        let mut cleaned = self.clean(&kept.join("\n"));
        if text.ends_with('\n') {
            cleaned.push('\n');
        }
        cleaned
    }
}

/// Whether `line` of a compiler message is one of rustc's two notes on a
/// type too long to print: where the full name was written (a file named
/// `<crate>-<hash>.long-type-<hash>.txt`), and the hint to print it with
/// `--verbose`.
fn names_long_type_file(line: &str) -> bool {
    let line = line.trim_start();
    line.starts_with("= note:")
        && (line.contains("the full name for the type has been written to")
            || line.contains(".long-type-")
            || line.contains("to print the full type name to the console"))
}

/// How a feedback request ended.
enum Round {
    /// An answer changed the core.
    Changed,
    /// Nothing of the answer was taken; the next request quotes why.
    Refused,
    /// The request would be the one just asked: not sent.
    Repeat,
    /// The model stopped.
    Stopped,
}

/// Step 3's request: shows what the comparison found (`found`, ready to
/// show: [`Scrub::findings`], or [`Scrub::died`] when it did not finish)
/// and takes corrected functions.
#[allow(clippy::too_many_arguments)]
fn feedback_round(
    job: &Job<'_>,
    shown: &Shown<'_>,
    scrub: &Scrub,
    llm: &mut Llm<'_>,
    state: &mut State,
    found: &str,
    problems: &mut Vec<Problem>,
    last_prompt: &mut Option<String>,
) -> Result<Round, Error> {
    let slots = model_slots(job);
    let rendered = core_crate::filled_library(job.core, &state.filled);
    let mut names: Vec<&str> = slots.iter().map(|s| s.module.as_str()).collect();
    names.dedup();
    let mut modules: Vec<(String, String)> = Vec::new();
    for module in &job.core.modules {
        if names.contains(&module.name.as_str())
            && let Some(code) = rendered.files.get(&format!("src/{}.rs", module.name))
        {
            modules.push((module.name.clone(), code.clone()));
        }
    }
    let text = prompt::feedback(shown, &state.filled, &modules, &slots, found, problems);
    if last_prompt.as_deref() == Some(text.as_str()) {
        state.notes.push(
            "되먹임 요청이 바로 앞 요청과 같아 다시 묻지 않았습니다(코드와 비교 결과가 그대로입니다)"
                .to_string(),
        );
        return Ok(Round::Repeat);
    }
    *last_prompt = Some(text.clone());
    say!(
        "비교 결과를 모델에 보여 주고 고칠 함수를 묻습니다({}번째)",
        state.feedback_rounds + 1
    );
    let sent = llm.calls.len();
    let answer_text = llm.ask("feedback", None, text);
    // A round is one request that went out.
    if llm.calls.len() > sent {
        state.feedback_rounds += 1;
    }
    let Ok(answer_text) = answer_text else {
        return Ok(Round::Stopped);
    };
    let wanted: BTreeSet<String> = slots.iter().map(|s| s.id.clone()).collect();
    let only = match modules.as_slice() {
        [(name, _)] => Some(name.as_str()),
        _ => None,
    };
    let answer = accept::read(
        &Ask {
            skeleton: job.core,
            default_module: only,
            wanted: &wanted,
            require_all: false,
        },
        &answer_text,
    );
    for problem in &answer.problems {
        state.notes.push(format!(
            "되먹임 응답에서 받지 않은 부분({}): {}",
            problem.id.as_deref().unwrap_or("응답"),
            problem.message
        ));
    }
    *problems = answer.problems.clone();
    if !take_answer(job, scrub, state, &answer, problems)? {
        return Ok(Round::Refused);
    }
    // Functions written again start over with the compiler.
    for id in answer.accepted_ids() {
        state.compile_fixes.remove(&id);
        state.failed.remove(&id);
    }
    Ok(Round::Changed)
}

/// The best compared state so far.
struct Best {
    verdict: Verdict,
    filled: Filled,
    report: String,
}

/// Which state of the core the loop left in the folder (`core_left` in
/// the fill's report).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum CoreLeft {
    /// The accepted core.
    Accepted,
    /// The best state that was compared, with its report.
    Compared,
    /// The last state that passed `cargo check`; none was compared.
    Compiled,
    /// The answers as received: none was compiled to the end.
    Received,
    /// The skeleton: no answer was taken.
    #[default]
    Skeleton,
}

impl CoreLeft {
    /// The line the screen shows for a core that was not accepted.
    fn on_screen(self) -> &'static str {
        match self {
            CoreLeft::Accepted => "core에는 수락한 본문이 있습니다",
            CoreLeft::Compared => {
                "core에는 비교한 상태 가운데 수락 조건에 가장 가까운 것을 그 비교 보고서와 함께 남겼습니다"
            }
            CoreLeft::Compiled => {
                "core에는 cargo check를 통과한 마지막 상태를 남겼습니다(비교하지 못한 코드입니다)"
            }
            CoreLeft::Received => {
                "core에는 받은 답을 그대로 남겼습니다(컴파일되는지 확인하지 못한 코드입니다)"
            }
            CoreLeft::Skeleton => "core는 뼈대 그대로입니다(받아들인 답이 없습니다)",
        }
    }
}

/// What the loop reached.
#[derive(Default)]
struct Outcome {
    accepted: bool,
    left: CoreLeft,
    /// The verdict of the state left in the folder, when it was compared.
    verdict: Option<Verdict>,
    /// Why the loop ended without acceptance.
    ended: Option<String>,
    /// The report of the state left in the folder.
    report: Option<Value>,
    /// An error that ended the loop (a build step that is no compile,
    /// the comparison itself): given back once the report is written.
    hard: Option<Error>,
}

/// Makes what `state` says of each of `slots` fit the state left in the
/// folder (`state.filled`): a body that is there has no failure, and one
/// that is not has a reason. A try that failed on the way (an answer
/// given up after the state that stays was compared, or before a fix
/// wrote the body) used to stay next to the body as its failure, so the
/// report said `written` and `failure` of one function (review of PR
/// #179); it is a note now.
fn settle_failures(slots: &[&Slot], state: &mut State) {
    for slot in slots {
        if state.filled.contains(&slot.id) {
            if let Some(why) = state.failed.remove(&slot.id) {
                state.notes.push(format!(
                    "{}: 본문은 core에 남긴 상태에 들어 있습니다. 도중에 실패한 시도가 있었습니다: {why}",
                    slot.id
                ));
            }
        } else {
            state
                .failed
                .entry(slot.id.clone())
                .or_insert_with(|| "본문을 쓰지 못했습니다".to_string());
        }
    }
}

/// The whole loop: fill, compile, compare, feedback. Leaves in the
/// folder the accepted core, or else the best compared one, or else the
/// last one that compiled, or else the answers as they were received, or
/// else the skeleton ([`CoreLeft`]).
fn drive(
    job: &Job<'_>,
    shown: &Shown<'_>,
    scrub: &Scrub,
    llm: &mut Llm<'_>,
    state: &mut State,
    target: &Path,
    limits: Limits,
) -> Result<Outcome, Error> {
    let out = &job.options.out;
    let report_path = out.join(REPORT_FILE);
    // The skeleton as written must pass on its own: an error there is
    // the rules', and no call is spent on it.
    if let Some(failure) = (job.check_core)(out, Some(target), job.isolation)? {
        return Err(with_compile_errors(failure));
    }
    say!("cargo check: 뼈대 core와 bind를 확인했습니다");
    let mut compiled: Option<Filled> = None;
    let mut best: Option<Best> = None;
    let mut outcome = Outcome::default();
    let stage = (|| -> Result<(), Error> {
        fill_modules(job, shown, scrub, llm, state, limits)?;
        let mut problems: Vec<Problem> = Vec::new();
        let mut last_prompt: Option<String> = None;
        loop {
            if let Some(stop) = &llm.stopped {
                outcome.ended = Some(stop.to_string());
                return Ok(());
            }
            match compile_until_ok(job, shown, scrub, llm, state, target, limits)? {
                Compiled::Yes => compiled = Some(state.filled.clone()),
                Compiled::No(why) => {
                    outcome.ended = Some(match &llm.stopped {
                        Some(stop) => stop.to_string(),
                        None => why,
                    });
                    return Ok(());
                }
            }
            say!("cargo check: 채운 core와 bind를 확인했습니다");
            // A report of an earlier state must not pass for this one's.
            match fs::remove_file(&report_path) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                    return Err(Error::failed(format!(
                        "앞선 비교 보고서를 지우지 못했습니다: {}: {e}",
                        show_path(&report_path)
                    )));
                }
                _ => {}
            }
            let compared = compare::compare_partial(&PartialCompareOptions {
                sample: job.options.project.clone(),
                partial: out.clone(),
                json: false,
                target_dir: Some(target.to_path_buf()),
                no_sandbox: false,
            });
            // What the next request shows, and why the fill ends when no
            // request is left for it.
            let (found, unmet) = match compared {
                Ok(passed) => {
                    let text = fs::read_to_string(&report_path).map_err(|e| {
                        Error::failed(format!(
                            "비교 보고서를 읽지 못했습니다: {}: {e}",
                            show_path(&report_path)
                        ))
                    })?;
                    let v = verdict(&text, passed, job.selected);
                    let value: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
                    let accepted = v.accepted();
                    if accepted
                        || best
                            .as_ref()
                            .is_none_or(|b| v.distance < b.verdict.distance)
                    {
                        best = Some(Best {
                            verdict: v.clone(),
                            filled: state.filled.clone(),
                            report: text,
                        });
                    }
                    if accepted {
                        // The conditions are read from the comparison,
                        // which sees what the cases reach. A body the
                        // model was asked for and that is not there (a
                        // helper only another input calls stays
                        // `todo!()`) is not accepted with them, and the
                        // requests for it are spent (review of PR #179).
                        let missing = missing_bodies(job, &state.filled);
                        if missing.is_empty() {
                            outcome.accepted = true;
                            outcome.left = CoreLeft::Accepted;
                            outcome.verdict = Some(v);
                            outcome.report = Some(value);
                            return Ok(());
                        }
                        outcome.ended = Some(format!(
                            "비교는 조건을 모두 채웠지만 본문이 빠진 항목이 {}개 있습니다: {}",
                            missing.len(),
                            some_names(&missing)
                        ));
                        return Ok(());
                    }
                    // Nothing the model wrote differs or failed. What is
                    // left (a chosen function no call of which was
                    // compared, a case whose calls were not recorded) is
                    // not the core's doing: no request is spent on it.
                    if v.only_uncompared() {
                        outcome.ended = Some(NOT_COMPARED.to_string());
                        return Ok(());
                    }
                    (
                        scrub.findings(&value),
                        format!(
                            "되먹임 {}번 뒤에도 수락 조건을 채우지 못했습니다",
                            limits.fix_rounds
                        ),
                    )
                }
                // A signal ended the process that calls the core: the
                // model is shown that much, like a difference. Any other
                // error of the comparison ends the fill.
                Err(e) => {
                    let Some(signal) = compare::calls_signal(&e) else {
                        return Err(e);
                    };
                    let note = format!("채운 core로는 비교를 끝내지 못했습니다: {}", e.message());
                    say!("{note}");
                    state.notes.push(note);
                    (
                        scrub.died(signal, e.log()),
                        format!(
                            "{}. 되먹임 {}번 뒤에도 비교를 끝내지 못했습니다",
                            e.message(),
                            limits.fix_rounds
                        ),
                    )
                }
            };
            loop {
                if state.feedback_rounds >= limits.fix_rounds {
                    outcome.ended = Some(unmet);
                    return Ok(());
                }
                match feedback_round(
                    job,
                    shown,
                    scrub,
                    llm,
                    state,
                    &found,
                    &mut problems,
                    &mut last_prompt,
                )? {
                    Round::Changed => break,
                    Round::Refused => continue,
                    Round::Repeat => {
                        outcome.ended =
                            Some("같은 되먹임 요청을 되풀이하게 되어 멈췄습니다".to_string());
                        return Ok(());
                    }
                    Round::Stopped => {
                        outcome.ended = llm.stopped.as_ref().map(ToString::to_string);
                        return Ok(());
                    }
                }
            }
        }
    })();
    let hard = stage.err();
    if !outcome.accepted {
        // Leave the best state, and its own report with it. With none
        // compared, the last one that compiled; with none of those, the
        // answers as they were received: they are paid for, and a rerun
        // would ask for them again (review of PR #179).
        let (keep, kept_report) = match (best, compiled) {
            (Some(best), _) => {
                outcome.left = CoreLeft::Compared;
                outcome.verdict = Some(best.verdict);
                (best.filled, Some(best.report))
            }
            (None, Some(compiled)) => {
                outcome.left = CoreLeft::Compiled;
                (compiled, None)
            }
            (None, None) if nothing_filled(&state.filled) => (Filled::default(), None),
            (None, None) => {
                outcome.left = CoreLeft::Received;
                state.notes.push(
                    "컴파일도 비교도 끝내지 못해, 받은 답을 core에 그대로 남겼습니다(컴파일되는지 확인하지 못한 코드입니다)"
                        .to_string(),
                );
                (state.filled.clone(), None)
            }
        };
        let rendered = core_crate::filled_library(job.core, &keep);
        convert::write_crate(&out.join("core"), &rendered.files)?;
        match &kept_report {
            Some(text) => {
                fs::write(&report_path, text).map_err(|e| {
                    Error::failed(format!(
                        "비교 보고서를 쓰지 못했습니다: {}: {e}",
                        show_path(&report_path)
                    ))
                })?;
                outcome.report = serde_json::from_str(text).ok();
            }
            None => {
                let _ = fs::remove_file(&report_path);
            }
        }
        state.filled = keep;
    }
    settle_failures(&model_slots(job), state);
    if let Some(e) = hard {
        outcome.ended = Some(e.message().to_string());
        outcome.hard = Some(e);
    }
    Ok(outcome)
}

/// One function in [`FILL_REPORT_FILE`].
#[derive(Serialize)]
struct FunctionReport<'a> {
    id: &'a str,
    /// The function's name in the original.
    original: &'a str,
    file: &'a str,
    kind: SlotKind,
    /// `rules` or `model`: who wrote the signature.
    signature_by: &'static str,
    /// Whether its body is in the core left in the folder.
    written: bool,
    /// Requests that asked for it.
    asked: usize,
    compile_fixes: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    failure: Option<&'a str>,
}

/// The model's part of [`FILL_REPORT_FILE`].
#[derive(Serialize)]
struct LlmReport<'a> {
    model: &'a str,
    /// Whether the answers came from recordings (`--replay`).
    replay: bool,
    calls: usize,
    limits: Limits,
    usage: LlmUsage,
    #[serde(skip_serializing_if = "Option::is_none")]
    stopped: Option<String>,
    log: &'a [CallRecord],
}

/// The speed section: the cases' times `compare --partial` measured for
/// the state left in the folder, against the rule of the language. The
/// rule is read on the sum of all cases (`met`) and, on its own, on the
/// case the original takes the longest for (`heaviest_case`): a short
/// case is mostly the start of the process and the loading of the bound
/// library, which no core changes, and many of them can outweigh the one
/// case that does the work.
fn speed(rule: SpeedRule, report: &Value) -> Value {
    let (original_ms, partial_ms) = (
        report["original_ms"].as_f64(),
        report["partial_ms"].as_f64(),
    );
    let mut functions = serde_json::Map::new();
    if let Some(entries) = report["functions"].as_object() {
        for (id, entry) in entries {
            if let Some(bench) = entry.get("bench").filter(|b| b.is_object()) {
                functions.insert(id.clone(), bench.clone());
            }
        }
    }
    let heaviest = report["cases"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|case| {
            Some((
                case["name"].as_str()?,
                case["original_ms"].as_f64()?,
                case["partial_ms"].as_f64()?,
            ))
        })
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(name, original, partial)| {
            serde_json::json!({
                "name": name,
                "original_ms": original,
                "partial_ms": partial,
                "met": rule.met(original, partial),
            })
        });
    serde_json::json!({
        "rule": rule.name(),
        "original_ms": original_ms,
        "partial_ms": partial_ms,
        "met": match (original_ms, partial_ms) {
            (Some(original), Some(partial)) => rule.met(original, partial),
            _ => false,
        },
        "heaviest_case": heaviest,
        "functions": functions,
        "boundary_us": report["boundary_us"],
    })
}

/// Runs the fill with `model` and writes [`FILL_REPORT_FILE`]. Returns
/// whether the result is accepted: `compare --partial` passed, every case
/// is the same, no function comparison differs, no call failed in the
/// core and nothing went uncompared.
pub fn run_with(job: &Job<'_>, model: Model<'_>) -> Result<bool, Error> {
    let started = Instant::now();
    let out = &job.options.out;
    // One target folder for every build of the run.
    let mut temp_target = None;
    let target: PathBuf = match &job.options.target_dir {
        Some(dir) => dir.clone(),
        None => {
            let dir = fsutil::temp_dir("rustport-target-")
                .map_err(|e| Error::failed(format!("임시 폴더를 만들지 못했습니다: {e}")))?;
            let path = dir.path().to_path_buf();
            temp_target = Some(dir);
            path
        }
    };
    let limits = model.limits;
    if let Some(recorder) = &model.recorder {
        write_recording_info(recorder.dir(), job.lang_id, job.selected)?;
    }
    let replay = job.options.replay.is_some();
    let mut llm = Llm::new(
        model.backend,
        &job.options.model,
        model.recorder,
        limits.max_calls,
    )
    .with_system(job.system);
    let (asked, left_out) = asked_and_left_out(job);
    let shown = Shown {
        core: job.core,
        lang: job.lang,
        fence: job.fence,
        runtime_intro: job.runtime_intro,
        runtime_outline: &job.runtime_outline,
        boundary: &job.boundary,
        extra: &job.extra,
        classes: &job.classes,
        left_out: &left_out,
    };
    let scrub = Scrub::new(job.options, &target);
    let mut state = State::default();
    let result = drive(job, &shown, &scrub, &mut llm, &mut state, &target, limits);
    if let Some(dir) = temp_target {
        fsutil::remove_temp(dir);
    }
    let mut outcome = result?;

    let functions: Vec<FunctionReport<'_>> = asked
        .iter()
        .map(|slot| FunctionReport {
            id: &slot.id,
            original: &slot.ts_name,
            file: &slot.ts_file,
            kind: slot.kind,
            signature_by: if slot.signature.is_some() {
                "rules"
            } else {
                "model"
            },
            written: state.filled.contains(&slot.id),
            asked: state.asked.get(&slot.id).copied().unwrap_or(0),
            compile_fixes: state.compile_fixes.get(&slot.id).copied().unwrap_or(0),
            failure: state.failed.get(&slot.id).map(String::as_str),
        })
        .collect();
    // What the model was asked for and is not in the core left in the
    // folder, and what it was not asked for.
    let missing: Vec<String> = asked
        .iter()
        .filter(|slot| !state.filled.contains(&slot.id))
        .map(|slot| slot.id.clone())
        .collect();
    let not_asked: Vec<&str> = left_out.iter().map(|slot| slot.id.as_str()).collect();
    let mut reasons: Vec<String> = Vec::new();
    if !outcome.accepted {
        reasons.extend(outcome.ended.clone());
        match &outcome.verdict {
            Some(v) => reasons.extend(v.reasons.iter().cloned()),
            None => reasons.push("비교까지 가지 못했습니다".to_string()),
        }
    }
    let mut report = serde_json::json!({
        "schema_version": FILL_REPORT_SCHEMA_VERSION,
        "lang": job.lang_id,
        "selected": job.selected,
        "bundle": job.bundle,
        "accepted": outcome.accepted,
        "core_left": outcome.left,
        "conditions": outcome.verdict,
        "reasons": reasons,
        "functions": functions,
        "missing": missing,
        "not_asked": not_asked,
        "llm": LlmReport {
            model: &job.options.model,
            replay,
            calls: llm.calls.len(),
            limits,
            usage: llm.usage(),
            stopped: llm.stopped.as_ref().map(ToString::to_string),
            log: &llm.calls,
        },
        "speed": outcome.report.as_ref().map(|report| speed(job.speed, report)),
        "notes": state.notes,
        "seconds": started.elapsed().as_secs_f64(),
    });
    // The report is a file people pass on. What stopped a run can name
    // the recording folder or the home folder (a request the replay
    // folder does not hold), so the paths of this machine are taken out
    // of every string of it, as out of a prompt (security review of PR
    // #179). The screen keeps the paths as they are.
    scrub.clean_strings(&mut report);
    let text = serde_json::to_string_pretty(&report)
        .map_err(|e| Error::failed(format!("JSON을 만들지 못했습니다: {e}")))?;
    let path = out.join(FILL_REPORT_FILE);
    fs::write(&path, format!("{text}\n")).map_err(|e| {
        Error::failed(format!(
            "채우기 보고서를 쓰지 못했습니다: {}: {e}",
            show_path(&path)
        ))
    })?;
    say!(
        "모델 호출 {}회(상한 {}회), 채우기 보고서: {}",
        llm.calls.len(),
        limits.max_calls,
        show_path(&path)
    );
    if let Some(e) = outcome.hard.take() {
        return Err(e);
    }
    if outcome.accepted {
        say!(
            "수락했습니다: compare --partial 통과, 케이스 모두 같음, 함수 대조 차이 0, core 실패 0, 대조되지 않은 함수 0"
        );
        if let Some(speed) = report["speed"].as_object()
            && speed["met"] == Value::Bool(false)
        {
            let ms = |v: Option<&Value>| {
                v.and_then(Value::as_f64)
                    .map_or_else(|| "?".to_string(), |n| format!("{n:.1}"))
            };
            note!(
                "속도 기준({})에는 못 미쳤습니다: 케이스 합계가 원본 {}ms, 부분 변환 {}ms입니다(수락 조건은 아닙니다)",
                job.speed.name(),
                ms(speed.get("original_ms")),
                ms(speed.get("partial_ms"))
            );
            if let Some(case) = speed.get("heaviest_case").and_then(Value::as_object) {
                note!(
                    "원본이 가장 오래 걸리는 케이스 {}: 원본 {}ms, 부분 변환 {}ms",
                    case.get("name").and_then(Value::as_str).unwrap_or("?"),
                    ms(case.get("original_ms")),
                    ms(case.get("partial_ms"))
                );
            }
        }
    } else {
        note!("수락하지 않았습니다:");
        for reason in &reasons {
            note!("- {reason}");
        }
        note!("{}", outcome.left.on_screen());
        if !missing.is_empty() {
            note!(
                "본문이 빠진 항목 {}개(core에 todo!()로 남았거나 없습니다): {}",
                missing.len(),
                some_names(&missing)
            );
        }
    }
    Ok(outcome.accepted)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    /// A report every condition holds for.
    fn clean() -> Value {
        json!({
            "schema_version": 1,
            "sample": "s",
            "passed": 2,
            "fallback_reasons": {"type": 5},
            "core_failed": {},
            "cases": [
                {"name": "a", "status": "pass", "error": null, "mismatches": [],
                 "original_ms": 10.0, "partial_ms": 5.0, "fallbacks": {}, "core_failed": {}, "judged": true},
                {"name": "b", "status": "pass", "error": null, "mismatches": [],
                 "original_ms": 30.0, "partial_ms": 9.0, "fallbacks": {}, "core_failed": {}, "judged": true},
            ],
            "functions": {
                "m.py:f": {"calls": 4, "same": 4, "different": 0, "core_failed": 0, "args_changed": 0,
                           "bench": {"original_us": 9.0, "rust_us": 1.0, "speedup": 9.0, "rounds": 3}},
                "m.py:g": {"calls": 1, "same": 1, "different": 0, "core_failed": 0},
            },
            "unrecorded_cases": [],
            "unchecked_functions": [],
            "boundary_us": 0.4,
            "original_ms": 40.0,
            "partial_ms": 14.0,
        })
    }

    fn selected() -> Vec<String> {
        vec!["m.py:f".to_string(), "m.py:g".to_string()]
    }

    fn read(report: &Value, passed: bool) -> Verdict {
        verdict(&report.to_string(), passed, &selected())
    }

    #[test]
    fn a_clean_report_of_a_passing_comparison_is_accepted() {
        let v = read(&clean(), true);
        assert!(v.accepted(), "{:?}", v.reasons);
        assert_eq!(v.reasons, Vec::<String>::new());
        assert_eq!(v.distance, (0, 0, 0));
    }

    #[test]
    fn a_comparison_that_did_not_pass_is_not_accepted_whatever_the_report_says() {
        let v = read(&clean(), false);
        assert!(!v.accepted());
        assert!(!v.compare_passed);
        // The other four are read from the report and hold.
        assert!(v.cases_same && v.functions_same && v.core_failures_none && v.all_compared);
        assert_eq!(v.reasons, ["compare --partial이 통과하지 않았습니다"]);
    }

    #[test]
    fn a_case_that_differs_fails_the_cases_condition_alone() {
        let mut report = clean();
        report["cases"][1]["status"] = json!("fail");
        report["passed"] = json!(1);
        let v = read(&report, true);
        assert!(!v.accepted());
        assert!(!v.cases_same);
        assert!(v.functions_same && v.core_failures_none && v.all_compared);
        assert_eq!(v.reasons, ["케이스 2개 중 1개가 원본과 다릅니다: b"]);
        assert_eq!(v.distance, (1, 0, 0));
    }

    #[test]
    fn a_case_in_error_and_a_passed_count_that_disagrees_fail_the_cases_condition() {
        let mut report = clean();
        report["cases"][0]["status"] = json!("error");
        report["passed"] = json!(1);
        assert!(!read(&report, true).cases_same);
        // Every case passes, but the count says otherwise.
        let mut report = clean();
        report["passed"] = json!(1);
        let v = read(&report, true);
        assert!(!v.cases_same);
        assert_eq!(
            v.reasons,
            ["비교 보고서의 passed가 통과한 케이스 수와 다릅니다"]
        );
        // A count of another type is no count.
        let mut report = clean();
        report["passed"] = json!(true);
        assert!(!read(&report, true).cases_same);
    }

    #[test]
    fn no_cases_at_all_is_not_every_case_the_same() {
        let mut report = clean();
        report["cases"] = json!([]);
        report["passed"] = json!(0);
        let v = read(&report, true);
        assert!(!v.cases_same);
        assert_eq!(v.reasons[0], "비교한 케이스가 하나도 없습니다");
        let mut report = clean();
        report.as_object_mut().unwrap().remove("cases");
        let v = read(&report, true);
        assert!(!v.cases_same);
        assert!(
            !v.core_failures_none,
            "the cases' core failures are unknown"
        );
    }

    #[test]
    fn one_differing_call_fails_the_functions_condition_alone() {
        let mut report = clean();
        report["functions"]["m.py:g"]["different"] = json!(1);
        let v = read(&report, true);
        assert!(!v.accepted());
        assert!(!v.functions_same);
        assert!(v.cases_same && v.core_failures_none && v.all_compared);
        assert_eq!(v.reasons, ["m.py:g: 함수 대조 차이 1건"]);
        assert_eq!(v.distance, (0, 1, 0));
    }

    #[test]
    fn a_changed_argument_or_an_entry_in_error_fails_the_functions_condition() {
        let mut report = clean();
        report["functions"]["m.py:f"]["args_changed"] = json!(2);
        let v = read(&report, true);
        assert!(!v.functions_same);
        assert_eq!(v.reasons, ["m.py:f: 인자를 바꾼 호출 2건"]);
        let mut report = clean();
        report["functions"]["m.py:g"] = json!({"error": "could not import"});
        let v = read(&report, true);
        assert!(!v.functions_same);
        assert!(!v.core_failures_none, "its core failures are unknown");
        assert_eq!(v.reasons[0], "m.py:g: 함수를 대조하지 못했습니다");
    }

    #[test]
    fn a_count_that_is_missing_or_no_number_fails_its_condition() {
        let mut report = clean();
        report["functions"]["m.py:g"]
            .as_object_mut()
            .unwrap()
            .remove("different");
        let v = read(&report, true);
        assert!(!v.functions_same);
        assert!(v.core_failures_none);
        let mut report = clean();
        report["functions"]["m.py:g"]["different"] = json!("0");
        assert!(!read(&report, true).functions_same);
        let mut report = clean();
        report["functions"]["m.py:g"]["different"] = json!(-1);
        assert!(!read(&report, true).functions_same);
        let mut report = clean();
        report["functions"]["m.py:f"]["args_changed"] = json!(null);
        assert!(!read(&report, true).functions_same);
        let mut report = clean();
        report["functions"]["m.py:g"]
            .as_object_mut()
            .unwrap()
            .remove("core_failed");
        let v = read(&report, true);
        assert!(v.functions_same);
        assert!(!v.core_failures_none);
        let mut report = clean();
        report["functions"] = json!([]);
        let v = read(&report, true);
        assert!(!v.functions_same && !v.core_failures_none && !v.all_compared);
    }

    #[test]
    fn a_core_failure_fails_its_condition_wherever_it_is_counted() {
        // On a function.
        let mut report = clean();
        report["functions"]["m.py:f"]["core_failed"] = json!(3);
        let v = read(&report, true);
        assert!(!v.core_failures_none);
        assert!(v.cases_same && v.functions_same && v.all_compared);
        assert_eq!(v.reasons, ["m.py:f: core 실패 3건"]);
        assert_eq!(v.distance, (0, 3, 0));
        // In the sum over the cases.
        let mut report = clean();
        report["core_failed"] = json!({"panic": 2});
        let v = read(&report, true);
        assert!(!v.core_failures_none);
        assert_eq!(v.reasons, ["케이스에서 core 실패 2건"]);
        // In one case only.
        let mut report = clean();
        report["cases"][0]["core_failed"] = json!({"m.py:f": {"int-range": 1}});
        let v = read(&report, true);
        assert!(!v.core_failures_none);
        assert_eq!(
            v.reasons,
            ["케이스의 core_failed가 비어 있지 않거나 없습니다"]
        );
        // A sum that is no object, or missing.
        let mut report = clean();
        report["core_failed"] = json!(0);
        assert!(!read(&report, true).core_failures_none);
        let mut report = clean();
        report["cases"][1]
            .as_object_mut()
            .unwrap()
            .remove("core_failed");
        assert!(!read(&report, true).core_failures_none);
    }

    #[test]
    fn an_unchecked_function_or_an_unrecorded_case_fails_the_last_condition_alone() {
        let mut report = clean();
        report["unchecked_functions"] = json!(["m.py:g"]);
        let v = read(&report, true);
        assert!(!v.accepted());
        assert!(!v.all_compared);
        assert!(v.cases_same && v.functions_same && v.core_failures_none);
        assert_eq!(v.reasons, ["대조되지 않은 함수 1개: m.py:g"]);
        assert_eq!(v.distance, (0, 0, 1));
        let mut report = clean();
        report["unrecorded_cases"] = json!(["a"]);
        let v = read(&report, true);
        assert!(!v.all_compared);
        assert_eq!(v.reasons, ["호출을 기록하지 못한 케이스 1개: a"]);
        let mut report = clean();
        report
            .as_object_mut()
            .unwrap()
            .remove("unchecked_functions");
        assert!(!read(&report, true).all_compared);
        let mut report = clean();
        report["unrecorded_cases"] = json!(null);
        assert!(!read(&report, true).all_compared);
    }

    #[test]
    fn a_chosen_function_the_report_does_not_hold_was_not_compared() {
        let mut report = clean();
        report["functions"]
            .as_object_mut()
            .unwrap()
            .remove("m.py:g");
        let v = read(&report, true);
        assert!(!v.all_compared);
        assert_eq!(v.reasons, ["고른 함수가 비교 보고서에 없습니다: m.py:g"]);
    }

    #[test]
    fn a_report_that_is_no_json_accepts_nothing() {
        let v = verdict("not json", true, &selected());
        assert!(!v.accepted());
        assert!(!v.cases_same && !v.functions_same && !v.core_failures_none && !v.all_compared);
        assert_eq!(v.distance, (u64::MAX, u64::MAX, u64::MAX));
        let v = verdict("{}", true, &selected());
        assert!(!v.cases_same && !v.functions_same && !v.core_failures_none && !v.all_compared);
    }

    #[test]
    fn a_state_nearer_to_acceptance_has_the_smaller_distance() {
        let mut one_case = clean();
        one_case["cases"][0]["status"] = json!("fail");
        one_case["passed"] = json!(1);
        let mut one_call = clean();
        one_call["functions"]["m.py:f"]["different"] = json!(7);
        // A case that differs is further than any number of calls.
        assert!(read(&one_call, false).distance < read(&one_case, false).distance);
        assert!(read(&clean(), true).distance < read(&one_call, false).distance);
        assert!(read(&one_case, false).distance < verdict("{}", false, &selected()).distance);
    }

    #[test]
    fn the_speed_rules_hold_at_their_limits() {
        assert!(SpeedRule::Faster.met(100.0, 99.9));
        assert!(!SpeedRule::Faster.met(100.0, 100.0));
        assert!(SpeedRule::WithinTenPercent.met(100.0, 110.0));
        assert!(!SpeedRule::WithinTenPercent.met(100.0, 110.1));
        // No time, or an original that took none, meets nothing.
        assert!(!SpeedRule::Faster.met(0.0, 0.0));
        assert!(!SpeedRule::WithinTenPercent.met(f64::NAN, 1.0));
        assert!(!SpeedRule::Faster.met(10.0, f64::INFINITY));
    }

    #[test]
    fn the_speed_section_takes_the_times_and_benches_of_the_report() {
        let section = speed(SpeedRule::Faster, &clean());
        assert_eq!(section["rule"], "faster");
        assert_eq!(section["original_ms"], 40.0);
        assert_eq!(section["partial_ms"], 14.0);
        assert_eq!(section["met"], true);
        assert_eq!(section["functions"]["m.py:f"]["speedup"], 9.0);
        assert!(section["functions"].get("m.py:g").is_none());
        assert_eq!(section["boundary_us"], 0.4);
        assert_eq!(
            section["heaviest_case"],
            json!({"name": "b", "original_ms": 30.0, "partial_ms": 9.0, "met": true})
        );
        let mut slow = clean();
        slow["partial_ms"] = json!(44.1);
        assert_eq!(speed(SpeedRule::WithinTenPercent, &slow)["met"], false);
        slow["partial_ms"] = json!(44.0);
        assert_eq!(speed(SpeedRule::WithinTenPercent, &slow)["met"], true);
        assert_eq!(speed(SpeedRule::Faster, &slow)["met"], false);
        assert_eq!(speed(SpeedRule::Faster, &json!({}))["met"], false);
    }

    /// Short cases that got slower can outweigh the one case that does
    /// the work: the section shows the sum and that case, each against
    /// the rule.
    #[test]
    fn the_speed_section_shows_the_heaviest_case_on_its_own() {
        let mut mixed = clean();
        mixed["cases"][0]["partial_ms"] = json!(40.0);
        mixed["partial_ms"] = json!(49.0);
        let section = speed(SpeedRule::Faster, &mixed);
        assert_eq!(section["met"], false);
        assert_eq!(
            section["heaviest_case"],
            json!({"name": "b", "original_ms": 30.0, "partial_ms": 9.0, "met": true})
        );
        // The heaviest case alone misses the rule: 30ms became 33.1ms.
        mixed["cases"][1]["partial_ms"] = json!(33.1);
        let section = speed(SpeedRule::WithinTenPercent, &mixed);
        assert_eq!(section["heaviest_case"]["met"], false);
        mixed["cases"][1]["partial_ms"] = json!(33.0);
        let section = speed(SpeedRule::WithinTenPercent, &mixed);
        assert_eq!(section["heaviest_case"]["met"], true);
        // A case without both times is not the heaviest; no case, none.
        let untimed = json!({"cases": [
            {"name": "x", "original_ms": 50.0},
            {"name": "y", "original_ms": 2.0, "partial_ms": 1.0},
        ]});
        assert_eq!(
            speed(SpeedRule::Faster, &untimed)["heaviest_case"]["name"],
            "y"
        );
        assert_eq!(
            speed(SpeedRule::Faster, &json!({}))["heaviest_case"],
            Value::Null
        );
        assert_eq!(
            speed(SpeedRule::Faster, &json!({"cases": []}))["heaviest_case"],
            Value::Null
        );
    }

    #[test]
    fn the_findings_show_counts_and_calls_and_no_time() {
        let mut report = clean();
        report["cases"][1]["status"] = json!("fail");
        report["cases"][1]["mismatches"] = json!(["stdout differs: line 1"]);
        report["cases"][1]["core_failed"] = json!({"m.py:f": {"panic": 1}});
        report["passed"] = json!(1);
        report["core_failed"] = json!({"panic": 1});
        report["functions"]["m.py:f"]["different"] = json!(1);
        report["functions"]["m.py:f"]["core_failed"] = json!(1);
        report["functions"]["m.py:f"]["core_failed_kinds"] = json!({"panic": 1});
        report["functions"]["m.py:f"]["shown"] =
            json!([{"args": [1, 2], "expected": 3, "linked": 4}]);
        report["functions"]["m.py:f"]["core_failed_shown"] =
            json!([{"args": [9], "expected": 1, "rust": null, "kinds": ["panic"]}]);
        report["functions"]["m.py:g"] = json!({
            "calls": 2, "compared": 0, "same": 2, "different": 0, "core_failed": 0,
            "fallbacks": {"type": 2},
        });
        report["unchecked_functions"] = json!(["m.py:g"]);
        assert_eq!(
            findings(&report),
            "\
Cases: 1 of 2 give what the original gives.
- case `b` (fail):
  - stdout differs: line 1
  calls that failed in the core, by function and kind: {\"m.py:f\":{\"panic\":1}}
Calls that went back to the original function, by reason: {\"type\":5}

Functions, each call compared with the original (`expected` is what the original returned):
- `m.py:f`: calls 4, same 4, different 1, core_failed 1, args_changed 0
  core_failed_kinds: {\"panic\":1}
  calls whose result differs from the original's:
    {\"args\":[1,2],\"expected\":3,\"linked\":4}
  calls that failed in the core:
    {\"args\":[9],\"expected\":1,\"rust\":null,\"kinds\":[\"panic\"]}
- `m.py:g`: calls 2, compared 0, same 2, different 0, core_failed 0
  fallbacks: {\"type\":2}
Functions no call of which was compared:
- `m.py:g`: the core returned a value on none of its calls (its counts and `fallbacks` are above)
"
        );
    }

    /// A report as `compare --partial` writes it when it compared no call
    /// of chosen functions, which fails the comparison: `m.py:g` was
    /// called and every call was one it cannot compare, `m.py:h` has an
    /// entry and no call, `m.py:k` no entry. `unchecked_reasons` is what
    /// PR #140 adds for the person who reads the report.
    fn none_compared() -> Value {
        let mut report = clean();
        report["functions"]["m.py:g"] = json!({
            "calls": 3, "compared": 0, "same": 0, "different": 0, "core_failed": 0,
            "args_changed": 0, "unusable": 3, "original_differs": 2, "fallbacks": {},
        });
        report["functions"]["m.py:h"] =
            json!({"calls": 0, "same": 0, "different": 0, "core_failed": 0});
        report["unchecked_functions"] = json!(["m.py:g", "m.py:h", "m.py:k"]);
        report["unchecked_reasons"] = json!({
            "m.py:g": "모든 호출이 비교할 수 없는 것입니다: 인자나 결과를 기록할 수 없는 호출 1개, 케이스 밖에서 원본이 다르게 답하는 호출 2개",
            "m.py:h": "기록된 호출이 없습니다(그 함수를 부르는 케이스를 더해 주세요)",
            "m.py:k": "기록된 호출이 없습니다(그 함수를 부르는 케이스를 더해 주세요)",
        });
        report
    }

    #[test]
    fn a_function_no_call_of_which_was_compared_is_not_accepted() {
        let chosen: Vec<String> = ["m.py:f", "m.py:g", "m.py:h", "m.py:k"]
            .iter()
            .map(ToString::to_string)
            .collect();
        let v = verdict(&none_compared().to_string(), false, &chosen);
        assert!(!v.accepted());
        assert!(!v.compare_passed && !v.all_compared);
        assert!(v.cases_same && v.functions_same && v.core_failures_none);
        assert_eq!(
            v.reasons,
            [
                "compare --partial이 통과하지 않았습니다",
                "대조되지 않은 함수 3개: m.py:g, m.py:h, m.py:k",
                "고른 함수가 비교 보고서에 없습니다: m.py:k",
            ]
        );
        assert_eq!(v.distance, (0, 0, 4));
        assert!(v.only_uncompared());
    }

    #[test]
    fn only_what_was_not_compared_is_left_when_nothing_differs_or_failed() {
        // A function not compared, a case not recorded, a chosen function
        // the report does not hold: each alone is such a state, whatever
        // the command returned.
        let mut unchecked = clean();
        unchecked["unchecked_functions"] = json!(["m.py:g"]);
        let mut unrecorded = clean();
        unrecorded["unrecorded_cases"] = json!(["a"]);
        let mut missing = clean();
        missing["functions"]
            .as_object_mut()
            .unwrap()
            .remove("m.py:g");
        for report in [&unchecked, &unrecorded, &missing] {
            assert!(read(report, false).only_uncompared(), "{report}");
            assert!(read(report, true).only_uncompared(), "{report}");
        }
        // With a case, a call or a core failure in the way as well, there
        // is something an answer can change.
        let mut case = unchecked.clone();
        case["cases"][1]["status"] = json!("fail");
        case["passed"] = json!(1);
        let mut call = unchecked.clone();
        call["functions"]["m.py:f"]["different"] = json!(1);
        let mut failure = unchecked.clone();
        failure["functions"]["m.py:f"]["core_failed"] = json!(1);
        for report in [&case, &call, &failure] {
            let v = read(report, false);
            assert!(!v.all_compared && !v.only_uncompared(), "{report}");
        }
        // Everything compared: accepted, or refused by the command alone.
        assert!(!read(&clean(), true).only_uncompared());
        assert!(!read(&clean(), false).only_uncompared());
    }

    #[test]
    fn the_findings_say_what_became_of_the_calls_of_a_function_not_compared() {
        let mut report = none_compared();
        report["unrecorded_cases"] = json!(["b"]);
        let text = findings(&report);
        assert!(
            text.ends_with(
                "\
- `m.py:g`: calls 3, compared 0, same 0, different 0, core_failed 0, args_changed 0, unusable 3, original_differs 2
- `m.py:h`: calls 0, same 0, different 0, core_failed 0
Functions no call of which was compared:
- `m.py:g`: the core returned a value on none of its calls (its counts and `fallbacks` are above)
- `m.py:h`: no call of it was recorded in any case (changing its code cannot alter that)
- `m.py:k`: no call of it was recorded in any case (changing its code cannot alter that)
Cases whose calls could not be recorded: b
"
            ),
            "{text}"
        );
        // What the report says to the person is not copied into a prompt.
        assert!(!text.contains("케이스를 더해"), "{text}");
        assert!(!text.contains("unchecked_reasons"), "{text}");
    }

    #[test]
    fn the_findings_of_two_runs_that_differ_only_in_times_are_the_same() {
        let mut later = clean();
        later["original_ms"] = json!(4000.5);
        later["partial_ms"] = json!(1.25);
        later["boundary_us"] = json!(77.0);
        later["cases"][0]["original_ms"] = json!(999.0);
        later["cases"][0]["partial_ms"] = json!(0.001);
        later["functions"]["m.py:f"]["bench"] =
            json!({"original_us": 1.0, "rust_us": 2.0, "speedup": 0.5, "rounds": 9});
        assert_eq!(findings(&later), findings(&clean()));
        assert!(!findings(&clean()).contains("bench"));
    }

    #[test]
    fn the_findings_cut_long_and_many_entries() {
        let mut report = clean();
        report["cases"] = json!(
            (0..8)
                .map(|i| json!({"name": format!("c{i}"), "status": "fail",
                    "mismatches": (0..7).map(|j| format!("d{j}")).collect::<Vec<_>>(),
                    "core_failed": {}}))
                .collect::<Vec<_>>()
        );
        report["functions"]["m.py:f"]["shown"] =
            json!((0..5).map(|i| json!({"args": [i]})).collect::<Vec<_>>());
        let text = findings(&report);
        assert!(text.contains("- case `c5` (fail):"));
        assert!(!text.contains("`c6`"));
        assert!(text.contains("- (2 more cases differ)"));
        assert!(text.contains("  - d5\n  - (1 more differences)"));
        assert!(text.contains("{\"args\":[2]}") && !text.contains("{\"args\":[3]}"));
        assert_eq!(capped("abcdef", 6), "abcdef");
        assert_eq!(capped("abcdefg", 6), "abcdef ...[cut: 1 more characters]");
        // Characters, not bytes.
        assert_eq!(capped("가나다라", 2), "가나 ...[cut: 2 more characters]");
    }

    #[test]
    fn temporary_folders_and_named_paths_are_taken_out_of_a_text() {
        let temp = vec!["/home/u/.cache/rustport/tmp".to_string()];
        let named = vec![
            ("/home/u/work/out".to_string(), "<out>".to_string()),
            ("/home/u".to_string(), "~".to_string()),
        ];
        assert_eq!(
            scrub(
                "File \"/home/u/.cache/rustport/tmp/rustport-partial-Ab3_x/python/main.py\", line 3",
                &temp,
                &named
            ),
            "File \"<tmp>/python/main.py\", line 3"
        );
        // Two folders in one text, and the base alone.
        assert_eq!(
            scrub(
                "/home/u/.cache/rustport/tmp/a1 /home/u/.cache/rustport/tmp/b2/x and /home/u/.cache/rustport/tmp",
                &temp,
                &named
            ),
            "<tmp> <tmp>/x and <tmp>"
        );
        // Named paths: the longer one first, and only whole names.
        assert_eq!(
            scrub("/home/u/work/out/core/src/a.rs in /home/u/x", &temp, &named),
            "<out>/core/src/a.rs in ~/x"
        );
        assert_eq!(
            scrub("/home/user/x /data/home/u/x /home/u.txt", &temp, &named),
            "/home/user/x /data/home/u/x /home/u.txt"
        );
        assert_eq!(
            scrub("/home/u/.cache/rustport/tmpfile", &temp, &named),
            "~/.cache/rustport/tmpfile"
        );
        assert_eq!(scrub("nothing here", &temp, &named), "nothing here");
        // An empty base or a root path replaces nothing.
        assert_eq!(
            scrub(
                "/a/b",
                &[String::new()],
                &[("/".to_string(), "~".to_string())]
            ),
            "/a/b"
        );
    }

    #[test]
    fn a_recording_is_replayed_only_for_its_own_language_and_selection() {
        let dir = tempfile::tempdir().unwrap();
        let ids = |names: &[&str]| names.iter().map(|n| n.to_string()).collect::<Vec<_>>();
        // No info file: not checked.
        check_replay(dir.path(), "python", &ids(&["m.py:f"])).unwrap();
        write_recording_info(dir.path(), "python", &ids(&["m.py:g", "m.py:f"])).unwrap();
        // The selection as it was recorded, in its order.
        check_replay(dir.path(), "python", &ids(&["m.py:g", "m.py:f"])).unwrap();
        // The same functions in another order: the prompts follow the
        // order, so the first request would find no recording.
        let reordered =
            check_replay(dir.path(), "python", &ids(&["m.py:f", "m.py:g"])).unwrap_err();
        assert_eq!(reordered.kind(), crate::error::ErrorKind::Usage);
        assert_eq!(
            reordered.message(),
            "이 녹화는 같은 함수를 다른 순서로 골라 만들었습니다(녹화: python m.py:g, m.py:f / 지금: python m.py:f, m.py:g). 프롬프트가 고른 순서를 따르므로 재생되지 않습니다. 녹화와 같은 순서로 고르세요"
        );
        let other = check_replay(dir.path(), "python", &ids(&["m.py:f"])).unwrap_err();
        assert_eq!(other.kind(), crate::error::ErrorKind::Usage);
        assert_eq!(
            other.message(),
            "이 녹화는 다른 선택으로 만들었습니다(녹화: python m.py:g, m.py:f / 지금: python m.py:f). 프롬프트가 달라 재생되지 않습니다. 녹화와 같은 함수를 고르세요"
        );
        // The same functions of another language are another selection.
        let lang = check_replay(dir.path(), "c", &ids(&["m.py:g", "m.py:f"])).unwrap_err();
        assert_eq!(lang.kind(), crate::error::ErrorKind::Usage);
        assert!(
            lang.message().starts_with(
                "이 녹화는 다른 선택으로 만들었습니다(녹화: python m.py:g, m.py:f / 지금: c m.py:g, m.py:f)"
            ),
            "{}",
            lang.message()
        );
        // A whole conversion's info file.
        fs::write(
            dir.path().join(RECORDING_INFO),
            "{\"frontend\": \"python 3.13\"}\n",
        )
        .unwrap();
        let whole = check_replay(dir.path(), "python", &ids(&["m.py:f"])).unwrap_err();
        assert_eq!(whole.kind(), crate::error::ErrorKind::Usage);
        assert!(
            whole
                .message()
                .contains("부분 변환(convert --partial)의 녹화가 아닙니다"),
            "{}",
            whole.message()
        );
        fs::write(dir.path().join(RECORDING_INFO), "not json").unwrap();
        let broken = check_replay(dir.path(), "python", &ids(&["m.py:f"])).unwrap_err();
        assert!(broken.message().contains("녹화 정보를 읽지 못했습니다"));
    }

    /// A recording folder can come from elsewhere, and what its info file
    /// says is printed: an escape sequence in it must not reach the
    /// terminal as one.
    #[test]
    fn what_a_recording_says_of_itself_is_shown_with_its_control_characters_escaped() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join(RECORDING_INFO),
            "{\"kind\": \"partial\", \"lang\": \"py\\u001b[2Jthon\", \"selected\": [\"m.py:\\u001b[1mf\"]}\n",
        )
        .unwrap();
        let error = check_replay(dir.path(), "python", &["m.py:f".to_string()]).unwrap_err();
        assert_eq!(error.kind(), crate::error::ErrorKind::Usage);
        assert!(!error.message().contains('\u{1b}'), "{:?}", error.message());
        assert!(
            error
                .message()
                .contains("녹화: py\\u{1b}[2Jthon m.py:\\u{1b}[1mf / 지금: python m.py:f"),
            "{:?}",
            error.message()
        );
    }

    /// A slot of module `m` as the skeleton holds one.
    fn slot(name: &str, original: &str, kind: SlotKind, source: &str) -> Slot {
        Slot {
            state: None,
            id: format!("m::{name}"),
            module: "m".to_string(),
            ts_file: "m.py".to_string(),
            owner: None,
            name: name.to_string(),
            ts_name: original.to_string(),
            kind,
            signature: None,
            unmapped: None,
            ts_source: source.to_string(),
            writes_files: false,
            file_modes: Vec::new(),
            rule_body: None,
            regex_helper: false,
            hints: Vec::new(),
        }
    }

    fn module(name: &str, header: &str) -> RustModule {
        RustModule {
            name: name.to_string(),
            ts_file: format!("{name}.py"),
            header: header.to_string(),
            inits: Vec::new(),
        }
    }

    /// The ids [`unreached`] gives for `slots` of the one module `m`, when
    /// no class's name in the original is known.
    fn unread(slots: &[Slot]) -> Vec<&str> {
        unreached(slots, &[module("m", "")], &BTreeMap::new(), &[], &[])
            .into_iter()
            .collect()
    }

    /// The same when the core holds the classes `sources` whole.
    fn unread_beside<'a>(slots: &'a [Slot], sources: &[&str]) -> Vec<&'a str> {
        let classes: Vec<prompt::ClassSource> = sources
            .iter()
            .map(|source| prompt::ClassSource {
                module: "m".to_string(),
                owner: "Oops".to_string(),
                source: (*source).to_string(),
            })
            .collect();
        unreached(slots, &[module("m", "")], &BTreeMap::new(), &[], &classes)
            .into_iter()
            .collect()
    }

    #[test]
    fn a_name_is_found_only_as_a_whole_name() {
        assert!(has_name("return TABLE[x]", "TABLE"));
        assert!(has_name("TABLE", "TABLE"));
        assert!(has_name("m.TABLE.get(k)", "TABLE"));
        // Part of a longer name is another name.
        assert!(!has_name("return TABLES[x]", "TABLE"));
        assert!(!has_name("return _TABLE[x]", "TABLE"));
        assert!(!has_name("return TABLE2", "TABLE"));
        assert!(!has_name("return $TABLE", "TABLE"));
        assert!(!has_name("return 표TABLE", "TABLE"));
        // The second place counts when the first is a longer name.
        assert!(has_name("TABLES = TABLE", "TABLE"));
        assert!(!has_name("", "TABLE"));
        // A name that is not known counts as there.
        assert!(has_name("anything", ""));
    }

    #[test]
    fn a_module_value_no_function_of_the_core_reads_is_not_asked_for() {
        let f = slot(
            "f",
            "f",
            SlotKind::Function,
            "def f(x):\n    return TABLE[x]\n",
        );
        let table = slot("table", "TABLE", SlotKind::Constant, "TABLE = build()\n");
        let cache = slot("cache", "_CACHE", SlotKind::SharedConstant, "_CACHE = {}\n");
        let key = slot("key", "K", SlotKind::Constant, "K = TypeVar(\"K\")\n");
        assert_eq!(
            unread(&[f.clone(), table.clone(), cache.clone(), key.clone()]),
            ["m::cache", "m::key"]
        );
        // A function of the core that the rules wrote reads values too.
        let mut ruled = slot(
            "g",
            "g",
            SlotKind::Function,
            "def g():\n    return len(_CACHE)\n",
        );
        ruled.rule_body = Some("{ 0 }".to_string());
        assert_eq!(unread(&[f.clone(), ruled, cache.clone()]), [] as [&str; 0]);
        // A longer name that only starts like the value does not read it.
        let other = slot(
            "h",
            "h",
            SlotKind::Function,
            "def h():\n    return _CACHED\n",
        );
        assert_eq!(unread(&[other, cache.clone()]), ["m::cache"]);
        // No function at all: every value is unread.
        assert_eq!(unread(&[table, key]), ["m::key", "m::table"]);
    }

    #[test]
    fn a_value_read_only_through_another_value_is_read_when_that_one_is() {
        let f = slot(
            "f",
            "f",
            SlotKind::Function,
            "def f(x):\n    return TABLE[x]\n",
        );
        // `_SEED` comes before the value that names it: one pass in order
        // would not find it.
        let seed = slot("seed", "_SEED", SlotKind::Constant, "_SEED = make()\n");
        let table = slot(
            "table",
            "TABLE",
            SlotKind::Constant,
            "TABLE = build(_SEED)\n",
        );
        assert_eq!(unread(&[f, seed.clone(), table.clone()]), [] as [&str; 0]);
        // Without a function that reads `TABLE`, neither is read.
        assert_eq!(unread(&[seed, table]), ["m::seed", "m::table"]);
    }

    #[test]
    fn a_value_another_module_imports_or_the_shown_original_names_is_read() {
        let limit = slot("limit", "Config.LIMIT", SlotKind::Constant, "LIMIT = 3\n");
        let slots = [limit];
        // Nothing names it.
        assert_eq!(unread(&slots), ["m::limit"]);
        // Another module imports it by its Rust name.
        let imports = [
            module("m", ""),
            module("n", "use crate::m::{limit, other};\n"),
        ];
        assert!(unreached(&slots, &imports, &BTreeMap::new(), &[], &[]).is_empty());
        // A longer name, another module's item of that name, and the
        // module's own header are no import of it.
        let near = [
            module("m", "use crate::m::limit;\n"),
            module("n", "use crate::m::limits;\nuse crate::k::limit;\n"),
        ];
        assert_eq!(
            unreached(&slots, &near, &BTreeMap::new(), &[], &[])
                .into_iter()
                .collect::<Vec<_>>(),
            ["m::limit"]
        );
        // The original's name is the part after the last dot, and the
        // other parts of the original the model is shown count as readers.
        let extra = [("Macros".to_string(), "#define MAX LIMIT\n".to_string())];
        assert!(unreached(&slots, &[module("m", "")], &BTreeMap::new(), &extra, &[]).is_empty());
        let not_it = [("Macros".to_string(), "#define MAX LIMITS\n".to_string())];
        assert_eq!(
            unreached(&slots, &[module("m", "")], &BTreeMap::new(), &not_it, &[])
                .into_iter()
                .collect::<Vec<_>>(),
            ["m::limit"]
        );
        // A value whose original name is not known is never left out.
        let unnamed = [slot("x", "", SlotKind::Constant, "")];
        assert!(unread(&unnamed).is_empty());
    }

    /// A class the core holds whole is shown as the file has it, and only
    /// its members have slots. A field that starts from a module value is
    /// in no slot's original: the class reads the value all the same.
    #[test]
    fn a_value_only_a_class_shown_whole_names_is_read() {
        let code = slot(
            "code",
            "DEFAULT_CODE",
            SlotKind::Constant,
            "const DEFAULT_CODE = loadCode();\n",
        );
        let table = slot("table", "TABLE", SlotKind::Constant, "TABLE = build()\n");
        let mut constructor = slot(
            "new",
            "constructor",
            SlotKind::Constructor,
            "constructor(message: string) {\n    super(message);\n  }",
        );
        constructor.owner = Some("Oops".to_string());
        constructor.ts_file = "m.ts".to_string();
        let slots = [code, table, constructor];
        // No member of the class names either value.
        assert_eq!(unread(&slots), ["m::code", "m::table"]);
        let oops = "class Oops extends Error {\n  code = DEFAULT_CODE;\n  constructor(message: string) {\n    super(message);\n  }\n}";
        assert_eq!(unread_beside(&slots, &[oops]), ["m::table"]);
        // A longer name in the class is another name.
        let near = "class Oops extends Error {\n  code = DEFAULT_CODES;\n}";
        assert_eq!(unread_beside(&slots, &[near]), ["m::code", "m::table"]);
    }

    /// `UserId = NewType("UserId", int)` and `Names = Sequence[str]` stay
    /// module values in the Python frontend. A signature that names one
    /// in a hint reads no value: asked for, such a value had no Rust form
    /// to write, and left unwritten it stood in the way of acceptance
    /// (re-review of PR #179).
    #[test]
    fn a_value_only_the_hints_of_a_python_signature_name_is_not_asked_for() {
        let user = slot(
            "user_id",
            "UserId",
            SlotKind::Constant,
            "UserId = NewType(\"UserId\", int)\n",
        );
        let names = slot(
            "names",
            "Names",
            SlotKind::Constant,
            "Names = Sequence[str]\n",
        );
        let limit = slot("limit", "LIMIT", SlotKind::Constant, "LIMIT = load()\n");
        let label = slot(
            "label",
            "label",
            SlotKind::Function,
            "def label(user: UserId, most: int = LIMIT) -> Names:\n    return [str(user)] * most\n",
        );
        // The hints name two of them; the default value reads the third.
        assert_eq!(
            unread(&[user.clone(), names.clone(), limit, label]),
            ["m::names", "m::user_id"]
        );
        // Code that names one reads it: a call in the body, and the hint
        // of a local variable, which is left as it is.
        let make = slot(
            "make",
            "make",
            SlotKind::Function,
            "def make(raw: int) -> UserId:\n    return UserId(raw)\n",
        );
        assert_eq!(unread(&[user.clone(), make]), [] as [&str; 0]);
        let local = slot(
            "found",
            "found",
            SlotKind::Function,
            "def found(raw: list) -> Names:\n    kept: Names = list(raw)\n    return kept\n",
        );
        assert_eq!(unread(&[names.clone(), local]), [] as [&str; 0]);
        // The original of another language is read whole.
        let mut typed = slot(
            "f",
            "f",
            SlotKind::Function,
            "function f(user: UserId): Names { return []; }\n",
        );
        typed.ts_file = "m.ts".to_string();
        assert_eq!(unread(&[user, names, typed]), [] as [&str; 0]);
    }

    /// What a core imports of a module decides what is asked for there
    /// (`core_crate::prune_with_constants` leaves imported only the
    /// constants that are read): a value imported under another name is
    /// read, and a module imported whole (`import m`) makes none of its
    /// values read by that alone.
    #[test]
    fn a_value_imported_under_another_name_is_read_and_a_module_imported_whole_reads_none() {
        let rates = slot("rates", "RATES", SlotKind::Constant, "RATES = build()\n");
        let step = slot("step", "STEP", SlotKind::Constant, "STEP = 3\n");
        let slots = [rates, step];
        let renamed = [
            module("m", ""),
            module("n", "use crate::m::{rates as r};\n"),
        ];
        assert_eq!(
            unreached(&slots, &renamed, &BTreeMap::new(), &[], &[])
                .into_iter()
                .collect::<Vec<_>>(),
            ["m::step"]
        );
        let whole = [module("m", ""), module("n", "use crate::m as m;\n")];
        assert_eq!(
            unreached(&slots, &whole, &BTreeMap::new(), &[], &[])
                .into_iter()
                .collect::<Vec<_>>(),
            ["m::rates", "m::step"]
        );
    }

    /// The constructor of the class `class` of module `m`, a dataclass's
    /// generated `__init__`: its original is the class.
    fn constructor(class: &str, source: &str) -> Slot {
        let mut new = slot("new", "constructor", SlotKind::Constructor, source);
        new.id = format!("m::{class}::new");
        new.owner = Some(class.to_string());
        new
    }

    /// A skeleton's `classes` for the classes `names` of `m.py`: each has
    /// a struct of its own name in `m`.
    fn structs(names: &[&str]) -> BTreeMap<(String, String), (String, String)> {
        names
            .iter()
            .map(|name| {
                (
                    ("m.py".to_string(), (*name).to_string()),
                    ("m".to_string(), (*name).to_string()),
                )
            })
            .collect()
    }

    /// The ids [`unreached`] gives for `slots` of the one module `m` when
    /// the classes `names` are known by their names in the original.
    fn unbuilt<'a>(slots: &'a [Slot], names: &[&str]) -> Vec<&'a str> {
        unreached(slots, &[module("m", "")], &structs(names), &[], &[])
            .into_iter()
            .collect()
    }

    const NODE: &str = "class Node:\n    weight: int\n    left: \"Node | None\" = field(default=None, compare=False)\n";

    /// `encode` names no class.
    fn encode() -> Slot {
        slot(
            "encode",
            "encode",
            SlotKind::Function,
            "def encode(text: str, codes: dict[str, str]) -> str:\n    return \"\".join(codes[c] for c in text)\n",
        )
    }

    /// `leaf` builds a `Node`.
    fn leaf() -> Slot {
        slot(
            "leaf",
            "leaf",
            SlotKind::Function,
            "def leaf(weight: int) -> Node:\n    return Node(weight)\n",
        )
    }

    /// A Python core keeps every record class of the program with its
    /// constructor. One the rules left to the model (the default of
    /// `left` is no literal) was asked for although nothing of the core
    /// builds a `Node`, and left unwritten it stood in the way of
    /// acceptance (second re-review of PR #179).
    #[test]
    fn the_constructor_of_a_record_class_nothing_of_the_core_builds_is_not_asked_for() {
        let node = constructor("Node", NODE);
        // A hint names types: `weigh` reads a `Node` and builds none. The
        // class's own original names the class and builds none either.
        let weigh = slot(
            "weigh",
            "weigh",
            SlotKind::Function,
            "def weigh(node: Node) -> int:\n    return node.weight\n",
        );
        assert_eq!(
            unbuilt(&[encode(), weigh, node.clone()], &["Node"]),
            ["m::Node::new"]
        );
        // A function that builds one reaches the constructor.
        assert_eq!(
            unbuilt(&[encode(), leaf(), node.clone()], &["Node"]),
            [] as [&str; 0]
        );
        // A longer name is another class.
        let many = slot(
            "many",
            "many",
            SlotKind::Function,
            "def many():\n    return NodeList([_Node(1)])\n",
        );
        assert_eq!(unbuilt(&[many, node.clone()], &["Node"]), ["m::Node::new"]);
        // Without the class's name in the original there is nothing to
        // look for: the constructor is asked for as before.
        assert_eq!(unread(&[encode(), node.clone()]), [] as [&str; 0]);
        assert_eq!(
            unbuilt(&[encode(), node.clone()], &["Other"]),
            [] as [&str; 0]
        );
        // A constructor the rules wrote is weighed like one they left to
        // the model (what is asked for is chosen after this).
        let mut ruled = node;
        ruled.rule_body = Some("{ Node { weight, left } }".to_string());
        assert_eq!(unbuilt(&[encode(), ruled], &["Node"]), ["m::Node::new"]);
    }

    /// What reaches a constructor without the class's name in a function:
    /// a member of the class in the core (`type(self)(..)`, `cls(..)`)
    /// and a module that brings the class in under another name.
    #[test]
    fn a_member_of_the_class_and_a_renamed_import_reach_its_constructor() {
        let node = constructor("Node", NODE);
        let mut merged = slot(
            "merged",
            "Node.merged",
            SlotKind::Method,
            "def merged(self, other):\n    return type(self)(self.weight + other.weight)\n",
        );
        merged.owner = Some("Node".to_string());
        assert_eq!(
            unbuilt(&[encode(), merged.clone(), node.clone()], &["Node"]),
            [] as [&str; 0]
        );
        // A member of another class is none of this one's.
        merged.owner = Some("Tree".to_string());
        assert_eq!(
            unbuilt(&[encode(), merged, node.clone()], &["Node"]),
            ["m::Node::new"]
        );

        let slots = [encode(), node];
        let known = structs(&["Node"]);
        let renamed = [
            module("m", ""),
            module("n", "use crate::m::{Node as Leaf};\n"),
        ];
        assert!(unreached(&slots, &renamed, &known, &[], &[]).is_empty());
        // Brought in under its own name, the class is built only where a
        // function names it; a longer name renamed is another class.
        for header in [
            "use crate::m::{Node};\n",
            "use crate::m::{TreeNode as Leaf};\n",
        ] {
            let plain = [module("m", ""), module("n", header)];
            assert_eq!(
                unreached(&slots, &plain, &known, &[], &[])
                    .into_iter()
                    .collect::<Vec<_>>(),
                ["m::Node::new"],
                "{header}"
            );
        }
    }

    /// The constructor of a class the core holds whole (an exception
    /// class) is asked for as before, whoever names the class: the model
    /// is shown the class with it.
    #[test]
    fn the_constructor_of_a_class_shown_whole_is_asked_for_as_before() {
        let slots = [
            encode(),
            constructor(
                "Oops",
                "def __init__(self, index: int):\n        super().__init__(\"empty\")\n",
            ),
        ];
        let known = structs(&["Oops"]);
        let classes = [prompt::ClassSource {
            module: "m".to_string(),
            owner: "Oops".to_string(),
            source: "class Oops(ValueError):\n    def __init__(self, index: int):\n        super().__init__(\"empty\")\n".to_string(),
        }];
        assert!(unreached(&slots, &[module("m", "")], &known, &[], &classes).is_empty());
        // The same class when the core does not hold it whole.
        assert_eq!(unbuilt(&slots, &["Oops"]), ["m::Oops::new"]);
    }

    /// A class is built through another class and through a value, and a
    /// value is read through a class: each only when that one is reached
    /// itself, in whatever order the slots come.
    #[test]
    fn constructors_and_values_are_reached_through_each_other() {
        let node = constructor("Node", NODE);
        // `Tree` holds a `Node`, and the rules wrote its constructor.
        let mut tree = constructor("Tree", "class Tree:\n    root: Node\n    size: int = 0\n");
        tree.rule_body = Some("{ Tree { root, size: size.unwrap_or_else(|| 0) } }".to_string());
        let grow = slot(
            "grow",
            "grow",
            SlotKind::Function,
            "def grow(root):\n    return Tree(root)\n",
        );
        // `Node` comes before the class that names it: one pass in order
        // would not find it.
        assert_eq!(
            unbuilt(&[grow, node.clone(), tree.clone()], &["Node", "Tree"]),
            [] as [&str; 0]
        );
        // Without a function that builds a `Tree`, neither is built.
        assert_eq!(
            unbuilt(&[encode(), node.clone(), tree], &["Node", "Tree"]),
            ["m::Node::new", "m::Tree::new"]
        );

        // A value that is read builds the class it starts from.
        let root = slot("root", "ROOT", SlotKind::Constant, "ROOT = Node(0)\n");
        let top = slot(
            "top",
            "top",
            SlotKind::Function,
            "def top():\n    return ROOT.weight\n",
        );
        assert_eq!(
            unbuilt(&[top, node.clone(), root.clone()], &["Node"]),
            [] as [&str; 0]
        );
        assert_eq!(
            unbuilt(&[encode(), node, root], &["Node"]),
            ["m::Node::new", "m::root"]
        );

        // A value only a class's field starts from is read when the class
        // is built, and not asked for when it is not.
        let weighted = constructor("Node", "class Node:\n    weight: int = DEFAULT\n");
        let default = slot(
            "default",
            "DEFAULT",
            SlotKind::Constant,
            "DEFAULT = load()\n",
        );
        assert_eq!(
            unbuilt(&[leaf(), default.clone(), weighted.clone()], &["Node"]),
            [] as [&str; 0]
        );
        assert_eq!(
            unbuilt(&[encode(), default, weighted], &["Node"]),
            ["m::Node::new", "m::default"]
        );
    }

    #[test]
    fn what_the_report_says_of_a_function_fits_the_state_left_in_the_folder() {
        let f = slot("f", "f", SlotKind::Function, "");
        let g = slot("g", "g", SlotKind::Function, "");
        let h = slot("h", "h", SlotKind::Function, "");
        let mut state = State::default();
        state
            .filled
            .functions
            .insert("m::f".to_string(), "pub fn f() {}".to_string());
        state
            .filled
            .functions
            .insert("m::h".to_string(), "pub fn h() {}".to_string());
        // `f` is in the state that stays, and a later answer for it was
        // given up; `g` is not there and has its reason; `h` is there and
        // never failed.
        state.failed.insert(
            "m::f".to_string(),
            "컴파일 오류가 재시도 뒤에도 남았습니다: error[E0308]: mismatched types".to_string(),
        );
        state.failed.insert(
            "m::g".to_string(),
            "받아들일 수 있는 본문을 받지 못했습니다: 응답에 이 함수가 없습니다".to_string(),
        );
        settle_failures(&[&f, &g, &h], &mut state);
        assert_eq!(
            state.failed,
            BTreeMap::from([(
                "m::g".to_string(),
                "받아들일 수 있는 본문을 받지 못했습니다: 응답에 이 함수가 없습니다".to_string()
            )])
        );
        assert_eq!(
            state.notes,
            [
                "m::f: 본문은 core에 남긴 상태에 들어 있습니다. 도중에 실패한 시도가 있었습니다: 컴파일 오류가 재시도 뒤에도 남았습니다: error[E0308]: mismatched types"
            ]
        );
        // A body that is missing without a reason gets one.
        let mut state = State::default();
        settle_failures(&[&f], &mut state);
        assert_eq!(
            state.failed,
            BTreeMap::from([("m::f".to_string(), "본문을 쓰지 못했습니다".to_string())])
        );
        assert_eq!(state.notes, Vec::<String>::new());
    }

    #[test]
    fn the_state_left_in_the_folder_has_a_name_in_the_report_and_a_line_on_the_screen() {
        let names: Vec<Value> = [
            CoreLeft::Accepted,
            CoreLeft::Compared,
            CoreLeft::Compiled,
            CoreLeft::Received,
            CoreLeft::Skeleton,
        ]
        .iter()
        .map(|left| serde_json::to_value(left).unwrap())
        .collect();
        assert_eq!(
            names,
            ["accepted", "compared", "compiled", "received", "skeleton"]
        );
        assert_eq!(CoreLeft::default(), CoreLeft::Skeleton);
        // What was not checked is said as plainly as what was.
        assert_eq!(
            CoreLeft::Received.on_screen(),
            "core에는 받은 답을 그대로 남겼습니다(컴파일되는지 확인하지 못한 코드입니다)"
        );
        assert_eq!(
            CoreLeft::Compiled.on_screen(),
            "core에는 cargo check를 통과한 마지막 상태를 남겼습니다(비교하지 못한 코드입니다)"
        );
        assert_eq!(
            CoreLeft::Skeleton.on_screen(),
            "core는 뼈대 그대로입니다(받아들인 답이 없습니다)"
        );
    }

    /// The paths a test's [`Scrub`] knows.
    fn scrubber() -> Scrub {
        Scrub {
            temp: Vec::new(),
            named: vec![
                ("/home/somebody/work/out".to_string(), "<out>".to_string()),
                ("/home/somebody/t".to_string(), "<target>".to_string()),
            ],
        }
    }

    #[test]
    fn the_paths_are_taken_out_of_a_difference_before_it_is_cut() {
        let mut report = clean();
        report["cases"][1]["status"] = json!("fail");
        report["passed"] = json!(1);
        report["cases"][1]["mismatches"] = json!([format!(
            "{} /home/somebody/work/out/core/src/a.rs:3 differs",
            "x".repeat(1190)
        )]);
        let text = scrubber().findings(&report);
        // Cut first, the 1200 characters end inside the path (`/home/som`),
        // and what is left of it is no path that could be taken out.
        assert!(!text.contains("/home/som"), "{text}");
        assert!(
            text.contains(&format!(
                "  - {} <out>/cor ...[cut: 20 more characters]\n",
                "x".repeat(1190)
            )),
            "{text}"
        );
    }

    #[test]
    fn a_compile_error_is_shown_without_the_file_rustc_wrote_a_long_type_to() {
        let scrub = scrubber();
        let error = "\
error[E0308]: mismatched types
  --> src/textcore.rs:12:18: expected `i64`, found `Map<Iter<'_, String>, ...>`
     |     let n: i64 = names.iter().map(|name| name.len());
  = note: expected type `i64`
  = note: the full name for the type has been written to '/home/somebody/t/release/deps/partial_core-0e5dd15592198776.long-type-3360942924589053710.txt'
  = note: consider using `--verbose` to print the full type name to the console
";
        assert_eq!(
            scrub.compile_error(error),
            "\
error[E0308]: mismatched types
  --> src/textcore.rs:12:18: expected `i64`, found `Map<Iter<'_, String>, ...>`
     |     let n: i64 = names.iter().map(|name| name.len());
  = note: expected type `i64`
"
        );
        // Two runs of one answer differ in the hash of that file's name
        // and in nothing else: what is shown is the same.
        let again = error.replace("3360942924589053710", "1122334455667788990");
        assert_ne!(again, error);
        assert_eq!(scrub.compile_error(&again), scrub.compile_error(error));
        // Any other note stays, without this machine's paths.
        assert_eq!(
            scrub.compile_error("  = note: required by /home/somebody/t/x.rs\n"),
            "  = note: required by <target>/x.rs\n"
        );
        // A line of the code that quotes such a name is no note of rustc's.
        let code = "     |     let name = \"a.long-type-1.txt\";\n";
        assert_eq!(scrub.compile_error(code), code);
        // No line end is added to a text without one.
        assert_eq!(scrub.compile_error("error: x"), "error: x");
    }

    #[test]
    fn a_comparison_a_signal_ended_is_shown_with_what_the_process_wrote_last() {
        let scrub = scrubber();
        let said = scrub.died("signal 11", None);
        assert_eq!(
            said,
            "The comparison did not finish: `signal 11` ended the process that calls the core's functions with the recorded calls, before it reported a call. That is the core's doing more often than not. A recursion that does not end, or one much deeper than the original's, overflows the stack, and the process ends with a signal (11 or 6) instead of a panic.\n"
        );
        // Nothing written is not shown as an empty log.
        assert_eq!(scrub.died("signal 11", Some(" \n")), said);
        // What it wrote: without this machine's paths, and cut after that.
        let log = format!(
            "thread 'main' (4242) has overflowed its stack at /home/somebody/work/out/core/src/m.rs\n{}",
            "y".repeat(1200)
        );
        // The first line is 68 characters without the path, then its line
        // end and 1131 of the 1200 `y`: 1200 in all, 69 cut.
        assert_eq!(
            scrub.died("signal 6", Some(&log)),
            format!(
                "{}What the process wrote last:\nthread 'main' (4242) has overflowed its stack at <out>/core/src/m.rs\n{} ...[cut: 69 more characters]\n",
                said.replace("`signal 11`", "`signal 6`"),
                "y".repeat(1131)
            )
        );
    }

    #[test]
    fn a_skeleton_that_does_not_compile_shows_the_compiler_s_errors() {
        let line = |n: usize| {
            json!({"reason": "compiler-message", "message": {
                "level": "error",
                "message": format!("cannot find type `T{n}` in this scope"),
                "code": {"code": "E0412"},
                "spans": [{
                    "file_name": "src/m.rs", "line_start": n, "column_start": 9,
                    "is_primary": true, "label": "not found in this scope",
                    "text": [{"text": format!("    pub x: T{n},")}],
                }],
                "children": [],
            }})
            .to_string()
        };
        let cargo = "error: could not compile `partial_core` (lib) due to 1 previous error";
        let failure = |errors: usize| CheckFailure {
            error: Error::failed("cargo check가 실패했습니다").with_log(cargo),
            messages: (1..=errors)
                .map(line)
                .chain(["{\"reason\":\"build-finished\",\"success\":false}".to_string()])
                .collect::<Vec<_>>()
                .join("\n")
                .into_bytes(),
        };
        // One error: its text, then what cargo said itself.
        let one = with_compile_errors(failure(1));
        assert_eq!(one.message(), "cargo check가 실패했습니다");
        assert_eq!(
            one.log(),
            Some(
                "error[E0412]: cannot find type `T1` in this scope\n  --> src/m.rs:1:9: not found in this scope\n     |     pub x: T1,\nerror: could not compile `partial_core` (lib) due to 1 previous error"
            )
        );
        // Five are shown whole; a sixth is counted.
        let five = with_compile_errors(failure(5));
        let log = five.log().unwrap();
        assert!(log.contains("`T5`") && !log.contains("개 더"), "{log}");
        let six = with_compile_errors(failure(6));
        let log = six.log().unwrap();
        assert!(log.contains("`T5`") && !log.contains("`T6`"), "{log}");
        assert!(
            log.contains("     |     pub x: T5,\n(컴파일 오류 1개 더)\nerror: could not compile"),
            "{log}"
        );
        // No compiler error in the core's files: the error as it was.
        let none = with_compile_errors(failure(0));
        assert_eq!(none.log(), Some(cargo));
    }

    #[test]
    fn a_call_shown_twice_is_shown_once_and_the_short_calls_come_first() {
        let mut report = clean();
        let long =
            json!({"args": ["a much longer argument than the others"], "expected": 1, "linked": 2});
        let short = json!({"args": [1], "expected": 1, "linked": 2});
        let mid = json!({"args": [10, 20], "expected": 1, "linked": 2});
        let other = json!({"args": [2], "expected": 1, "linked": 2});
        report["functions"]["m.py:f"]["different"] = json!(6);
        report["functions"]["m.py:f"]["shown"] = json!([long, short, short, mid, short, other]);
        let text = findings(&report);
        // Three different calls, the shortest first and equal lengths in
        // the order of their text; the long one is the fourth and not
        // shown.
        assert!(
            text.contains(
                "  calls whose result differs from the original's:\n    {\"args\":[1],\"expected\":1,\"linked\":2}\n    {\"args\":[2],\"expected\":1,\"linked\":2}\n    {\"args\":[10,20],\"expected\":1,\"linked\":2}\n- `m.py:g`"
            ),
            "{text}"
        );
        assert_eq!(text.matches("{\"args\":[1],").count(), 1, "{text}");
        assert!(!text.contains("a much longer argument"), "{text}");
    }

    #[test]
    fn the_findings_cut_the_maps_and_the_lists_of_names_too() {
        let reasons = |n: usize| -> Value {
            Value::Object(
                (0..n)
                    .map(|i| (format!("reason{i:02}"), json!(1)))
                    .collect(),
            )
        };
        // Twelve entries are shown whole, a thirteenth is counted.
        let mut report = clean();
        report["fallback_reasons"] = reasons(12);
        let text = findings(&report);
        assert!(
            text.contains("\"reason11\":1}\n") && !text.contains("more entries"),
            "{text}"
        );
        report["fallback_reasons"] = reasons(13);
        report["functions"]["m.py:f"]["fallbacks"] = reasons(14);
        report["functions"]["m.py:f"]["core_failed_kinds"] = reasons(15);
        report["cases"][1]["status"] = json!("fail");
        report["cases"][1]["core_failed"] = reasons(16);
        report["passed"] = json!(1);
        let text = findings(&report);
        assert!(
            text.contains("by reason: {\"reason00\":1,")
                && text.contains("\"reason11\":1} ...[cut: 1 more entries]\n"),
            "{text}"
        );
        assert!(!text.contains("reason12"), "{text}");
        assert!(text.contains("  fallbacks: {\"reason00\":1,"), "{text}");
        assert!(
            text.contains("\"reason11\":1} ...[cut: 2 more entries]\n"),
            "{text}"
        );
        assert!(
            text.contains("  core_failed_kinds: {\"reason00\":1,"),
            "{text}"
        );
        assert!(
            text.contains("\"reason11\":1} ...[cut: 3 more entries]\n"),
            "{text}"
        );
        assert!(
            text.contains("by function and kind: {\"reason00\":1,")
                && text.contains("\"reason11\":1} ...[cut: 4 more entries]\n"),
            "{text}"
        );
        // A map of few entries and long keys is cut by its length.
        let mut report = clean();
        report["fallback_reasons"] = json!({"k".repeat(1300): 1});
        let text = findings(&report);
        assert!(
            text.contains(&format!(
                "by reason: {{\"{} ...[cut: 106 more characters]\n",
                "k".repeat(1198)
            )),
            "{text}"
        );
        // Names: twelve functions and cases are listed, the rest counted,
        // and a name of 201 characters is cut where one of 200 is not.
        let mut report = clean();
        let ids: Vec<String> = (0..13).map(|i| format!("m.py:f{i:02}")).collect();
        report["unchecked_functions"] = json!(ids);
        report["unrecorded_cases"] =
            json!((0..14).map(|i| format!("case{i:02}")).collect::<Vec<_>>());
        let text = findings(&report);
        assert!(
            text.contains("- `m.py:f11`: no call of it was recorded"),
            "{text}"
        );
        assert!(!text.contains("m.py:f12"), "{text}");
        assert!(text.contains("- (1 more functions)\n"), "{text}");
        assert!(
            text.ends_with("case10, case11 (2 more cases)\n") && !text.contains("case12"),
            "{text}"
        );
        let mut report = clean();
        report["unchecked_functions"] = json!(["f".repeat(200), "g".repeat(201)]);
        report["unrecorded_cases"] = json!(["c".repeat(200), "d".repeat(201)]);
        report["cases"][0]["name"] = json!("n".repeat(201));
        report["cases"][0]["status"] = json!("fail");
        report["passed"] = json!(1);
        let text = findings(&report);
        assert!(
            text.contains(&format!("- `{}`: no call", "f".repeat(200))),
            "{text}"
        );
        assert!(
            text.contains(&format!(
                "- `{} ...[cut: 1 more characters]`: no call",
                "g".repeat(200)
            )),
            "{text}"
        );
        assert!(
            text.ends_with(&format!(
                "recorded: {}, {} ...[cut: 1 more characters]\n",
                "c".repeat(200),
                "d".repeat(200)
            )),
            "{text}"
        );
        assert!(
            text.contains(&format!(
                "- case `{} ...[cut: 1 more characters]` (fail):\n",
                "n".repeat(200)
            )),
            "{text}"
        );
    }
}
