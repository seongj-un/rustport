//! `rustport compare --partial` for C (docs/partial.md "C"): the same
//! verdict as Python's and TypeScript's, every program built from a copy
//! of the sample's source with its own `[original] build` command,
//! confined as the original's build is:
//!
//! - the original as it is (issue #96-4), only timed;
//! - the run build, whose chosen functions answer from Rust: its cases
//!   are compared with `expected/` and timed, its linking code counting
//!   every call that went back to the original and why (a panic of the
//!   core is a core failure);
//! - the check build, whose chosen functions run the original and the
//!   core on every call and compare them (the core writing copies of the
//!   buffers): each chosen function's verdict, call by call, and the time
//!   of each side.
//!
//! A run without its linking code's record fails, as does a chosen
//! function no call compared.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs;
use std::path::Path;

use serde_json::{Value, json};

use crate::commands::{self, Original};
use crate::crate_check::CoreRuntime;
use crate::error::Error;
use crate::exec;
use crate::partial::PLAN_FILE;
use crate::partial::c::convert::{linked_files, plan_for, run_sources};
use crate::partial::c::link::{LINK_FILE, Mode};
use crate::partial::c::suggest::{build_refused, read_sources, source_copy};
use crate::partial::c::{bind, read_plan};
use crate::partial::compare::{
    BindTemplate, Built, CheckFailure, PartialCompareOptions, build_with, check_messages, report,
    run_linked,
};
use crate::partial::suggest::record_name;
use crate::sample::Sample;
use crate::sandbox::Isolation;
use crate::text::escape_controls;

/// Why a case whose linking-code record is missing fails.
const UNJUDGED: &str = "판정하지 못함: 연결 코드의 판정 기록이 없습니다. 프로그램이 atexit 없이 끝났을 수 있습니다(_exit, 시그널, exec, abort). 원본으로 되돌아간 호출을 판정할 수 없어 실패로 셉니다";

/// How a run may end without writing its record.
const ENDED_WITHOUT: &str = "프로그램이 atexit 없이 끝났을 수 있습니다(_exit, 시그널, exec, abort)";

/// The static library's name in the build's source copy.
const LIBRARY_IN_COPY: &str = "__rustport_bind.a";

/// Checks and builds the core and the bind crate of `partial` (`check`:
/// `cargo check` only).
pub fn build(
    partial: &Path,
    target_dir: Option<&Path>,
    isolation: Isolation,
    check: bool,
) -> Result<Built, Error> {
    let plan = read_plan(partial)?;
    build_with(partial, &template(&plan), target_dir, isolation, check)
}

/// What the rules give the bind crate of a C plan.
fn template(plan: &crate::partial::c::CPlan) -> BindTemplate<'static> {
    BindTemplate {
        files: bind::files(&plan.functions, &plan.structs),
        env: &[],
        build_rs_sha256: None,
        records: &[],
        runtime: CoreRuntime::C,
        library: bind::LIBRARY,
    }
}

/// [`check_messages`] on a C partial folder.
pub(crate) fn check_core(
    partial: &Path,
    target_dir: Option<&Path>,
    isolation: Isolation,
) -> Result<Option<CheckFailure>, Error> {
    let plan = read_plan(partial)?;
    check_messages(partial, &template(&plan), target_dir, isolation)
}

/// `e` with `what` in front of its message, its build log kept.
fn failed_build(what: &str, e: Error) -> Error {
    let out = Error::failed(format!("{what} 빌드에 실패했습니다: {}", e.message()));
    match e.log() {
        Some(log) => out.with_log(log.to_string()),
        None => out,
    }
}

/// A linked program: its build and the record its linking code writes.
struct Linked {
    program: Original,
    record: String,
    _copy: tempfile::TempDir,
}

/// Builds the sample's source with `plan`'s functions linked to `library`.
fn linked_build(
    sample: &Sample,
    plan: &crate::partial::c::CPlan,
    facts: &crate::partial::c::facts::CFacts,
    sources: &BTreeMap<String, String>,
    library: &Path,
    mode: Mode,
    isolation: Isolation,
) -> Result<Linked, Error> {
    let record = record_name(match mode {
        Mode::Run => "crun",
        Mode::Check => "ccheck",
    });
    let files = run_sources(plan, facts, sources, mode, &record)?;
    let (dir, copy) = source_copy(sample, &files, "rustport-clinked-")?;
    let lib = copy.join(LIBRARY_IN_COPY);
    fs::copy(library, &lib)
        .map_err(|e| Error::failed(format!("정적 라이브러리를 놓지 못했습니다: {e}")))?;
    let mut extra: Vec<OsString> = vec![copy.join(LINK_FILE).into(), lib.into()];
    extra.extend(bind::NATIVE_LIBS.iter().map(OsString::from));
    let program = commands::build_original(sample, isolation, &copy, &extra).map_err(|e| {
        let what = match mode {
            Mode::Run => "연결본",
            Mode::Check => "대조용 연결본",
        };
        failed_build(what, e)
    })?;
    Ok(Linked {
        program,
        record,
        _copy: dir,
    })
}

/// Per chosen function, what the check build's records of every case
/// counted.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Checked {
    pub calls: u64,
    pub same: u64,
    pub different: u64,
    pub panic: u64,
    pub null: u64,
    pub length: u64,
    pub align: u64,
    pub alias: u64,
    pub original_ns: u64,
    pub core_ns: u64,
}

impl Checked {
    /// Adds one record's counts of a function; None when one is missing
    /// (a record not the linking code's is not trusted).
    fn add(&mut self, f: &Value) -> Option<()> {
        let n = |key: &str| f[key].as_u64();
        let fields = [
            n("calls")?,
            n("same")?,
            n("different")?,
            n("panic")?,
            n("null")?,
            n("length")?,
            n("align")?,
            n("alias")?,
            n("original_ns")?,
            n("core_ns")?,
        ];
        let mine = [
            &mut self.calls,
            &mut self.same,
            &mut self.different,
            &mut self.panic,
            &mut self.null,
            &mut self.length,
            &mut self.align,
            &mut self.alias,
            &mut self.original_ns,
            &mut self.core_ns,
        ];
        for (to, add) in mine.into_iter().zip(fields) {
            *to = to.saturating_add(add);
        }
        Some(())
    }

    /// Calls the original and the core both ran and were compared.
    pub fn compared(&self) -> u64 {
        self.same.saturating_add(self.different)
    }

    /// The function's entry in the report, as the other languages'.
    pub fn value(&self) -> Value {
        let mut fallbacks = serde_json::Map::new();
        for (why, n) in [
            ("panic", self.panic),
            ("null", self.null),
            ("length", self.length),
            ("align", self.align),
            ("alias", self.alias),
        ] {
            if n > 0 {
                fallbacks.insert(why.to_string(), json!(n));
            }
        }
        let mut out = json!({
            "calls": self.calls,
            "same": self.same,
            "different": self.different,
            "unusable": 0,
            "core_failed": self.panic,
            "core_failed_kinds": if self.panic > 0 { json!({"panic": self.panic}) } else { json!({}) },
            "fallbacks": fallbacks,
            "compared": self.compared(),
        });
        let compared = self.compared();
        if compared > 0 {
            let original_us = self.original_ns as f64 / compared as f64 / 1e3;
            let rust_us = self.core_ns as f64 / compared as f64 / 1e3;
            out["bench"] = json!({
                "original_us": original_us,
                "rust_us": rust_us,
                "speedup": if rust_us > 0.0 { original_us / rust_us } else { 0.0 },
            });
        }
        out
    }
}

/// Reads one check-build record into `checked`: every function of the
/// plan must be in it.
fn add_record(checked: &mut BTreeMap<String, Checked>, ids: &[String], value: &Value) -> bool {
    let Some(functions) = value["functions"].as_object() else {
        return false;
    };
    let mut one: BTreeMap<String, Checked> = BTreeMap::new();
    for id in ids {
        let mut c = Checked::default();
        if functions.get(id).and_then(|f| c.add(f)).is_none() {
            return false;
        }
        one.insert(id.clone(), c);
    }
    for (id, c) in one {
        let to = checked.entry(id).or_default();
        let add = |a: &mut u64, b: u64| *a = a.saturating_add(b);
        add(&mut to.calls, c.calls);
        add(&mut to.same, c.same);
        add(&mut to.different, c.different);
        add(&mut to.panic, c.panic);
        add(&mut to.null, c.null);
        add(&mut to.length, c.length);
        add(&mut to.align, c.align);
        add(&mut to.alias, c.alias);
        add(&mut to.original_ns, c.original_ns);
        add(&mut to.core_ns, c.core_ns);
    }
    true
}

/// `rustport compare <sample> --partial <folder>` on a C sample.
pub fn compare_partial(
    options: &PartialCompareOptions,
    sample: &Sample,
    isolation: Isolation,
) -> Result<bool, Error> {
    let plan = read_plan(&options.partial)?;
    if !options.json {
        say!(
            "샘플: {} ({}), 케이스 {}개, 부분 변환 함수 {}개",
            sample.name,
            sample.lang,
            sample.cases.len(),
            plan.functions.len()
        );
        say!("격리: {isolation}");
    }
    if let Some(why) = build_refused(sample) {
        return Err(Error::usage(format!(
            "C 부분 변환은 원본 빌드 명령에 파일을 더해 빌드합니다: {why}"
        )));
    }
    // The plan must be the rules' plan for its selection on this sample,
    // and every build is made again from the sample's source: the
    // folder's `c/` is never built.
    let planned = plan_for(&options.sample, None, plan.selected.clone(), options.json)?;
    if planned.plan != plan {
        return Err(Error::failed(format!(
            "{PLAN_FILE}이 이 샘플에서 규칙이 만드는 계획과 다릅니다(같은 선택으로 convert --partial을 다시 실행해 주세요)"
        )));
    }
    let built = build(
        &options.partial,
        options.target_dir.as_deref(),
        isolation,
        false,
    )?;
    let sources = read_sources(sample, &linked_files(&plan))?;
    // The original, built as `compare` builds it (issue #96-4).
    let original =
        commands::prepare_original(sample, isolation).map_err(|e| failed_build("원본", e))?;
    let run = linked_build(
        sample,
        &plan,
        &planned.facts,
        &sources,
        &built.library,
        Mode::Run,
        isolation,
    )?;
    let check = linked_build(
        sample,
        &plan,
        &planned.facts,
        &sources,
        &built.library,
        Mode::Check,
        isolation,
    )?;
    let mut results = Vec::new();
    let mut checked: BTreeMap<String, Checked> = BTreeMap::new();
    let mut unrecorded = Vec::new();
    for case in &sample.cases {
        results.push(run_linked(
            case,
            Some((original.argv.clone(), original.jail.clone())),
            Some((run.program.argv.clone(), run.program.jail.clone())),
            &run.record,
            UNJUDGED,
        ));
        let recorded = exec::run_case(&check.program.argv, case, &check.program.jail)
            .ok()
            .and_then(|(observed, _)| {
                observed
                    .files
                    .get(&check.record)
                    .and_then(|bytes| serde_json::from_slice::<Value>(bytes).ok())
            })
            .is_some_and(|value| add_record(&mut checked, &plan.selected, &value));
        if !recorded {
            unrecorded.push(case.name.clone());
        }
    }
    // A chosen function no call compared (none made, or every one refused
    // by the bind's checks) was never judged.
    let unchecked: Vec<String> = plan
        .selected
        .iter()
        .filter(|id| checked.get(*id).is_none_or(|c| c.compared() == 0))
        .cloned()
        .collect();
    let functions: BTreeMap<String, Value> = checked
        .iter()
        .map(|(id, c)| (id.clone(), c.value()))
        .collect();
    if !options.json {
        for id in &unchecked {
            say!(
                "함수 {}: 원본과 Rust를 함께 돌린 호출이 없습니다",
                escape_controls(id)
            );
        }
    }
    report(
        options,
        sample,
        &results,
        &functions,
        &unrecorded,
        &unchecked,
        ENDED_WITHOUT,
        None,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(calls: u64, same: u64, different: u64, panic: u64, nulls: u64) -> Value {
        json!({
            "calls": calls, "same": same, "different": different, "panic": panic,
            "null": nulls, "length": 0, "align": 0, "alias": 0,
            "original_ns": 1000, "core_ns": 500,
        })
    }

    #[test]
    fn records_sum_per_function_and_need_every_function() {
        let ids = vec!["a.c:f".to_string(), "a.c:g".to_string()];
        let mut checked = BTreeMap::new();
        let full = json!({"functions": {"a.c:f": one(3, 2, 1, 0, 0), "a.c:g": one(1, 0, 0, 1, 0)}});
        assert!(add_record(&mut checked, &ids, &full));
        assert!(add_record(&mut checked, &ids, &full));
        assert_eq!(checked["a.c:f"].same, 4);
        assert_eq!(checked["a.c:f"].different, 2);
        assert_eq!(checked["a.c:g"].panic, 2);
        // A record without a function, or with a field missing, is not
        // read at all.
        let partial = json!({"functions": {"a.c:f": one(1, 1, 0, 0, 0)}});
        assert!(!add_record(&mut checked, &ids, &partial));
        let mut broken = full.clone();
        broken["functions"]["a.c:g"]["alias"] = Value::Null;
        assert!(!add_record(&mut checked, &ids, &broken));
        assert_eq!(checked["a.c:f"].same, 4);
    }

    #[test]
    fn a_function_whose_calls_were_all_refused_was_never_compared() {
        let mut c = Checked::default();
        c.add(&one(5, 0, 0, 0, 5)).unwrap();
        assert_eq!(c.compared(), 0);
        let v = c.value();
        assert_eq!(v["fallbacks"]["null"], 5);
        assert!(v.get("bench").is_none());
        let mut p = Checked::default();
        p.add(&one(2, 1, 0, 1, 0)).unwrap();
        assert_eq!(p.value()["core_failed"], 1);
        assert_eq!(p.value()["bench"]["original_us"], 1.0);
    }
}
