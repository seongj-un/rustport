//! `rustport compare --partial` for TypeScript (docs/partial.md
//! "TypeScript"): the same verdict as Python's. The cases run on a copy
//! linked again from the sample's source with the built addon beside it
//! (`rustport.node`), the linking code judging every call that goes back;
//! a second copy whose chosen functions report their calls captures what
//! the cases gave them; `partial_calls.mjs` runs each recorded call on the
//! original, the linked function and the core alone, and times them.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs;
use std::path::Path;

use serde_json::{Value, json};

use crate::commands;
use crate::error::Error;
use crate::frontend;
use crate::fsutil::{self, TREE_LIMITS};
use crate::partial::PLAN_FILE;
use crate::partial::compare::{
    BENCH_SECONDS, BindTemplate, Built, CheckFailure, PartialCompareOptions, build_with,
    capture_with, check_messages, report, run_calls, run_linked,
};
use crate::partial::suggest::record_name;
use crate::partial::ts::convert::plan_for;
use crate::partial::ts::{self as tsp, bind};
use crate::sample::{self, Sample};
use crate::sandbox::Isolation;
use crate::text::show_path;

/// Why a case whose linking-code record is missing fails.
const UNJUDGED: &str = "판정하지 못함: 연결 코드의 판정 기록이 없습니다. 프로그램이 exit 이벤트 없이 끝났을 수 있습니다(시그널, process.abort, process.reallyExit). 원본으로 되돌아간 호출을 판정할 수 없어 실패로 셉니다";

/// How a run may end without writing its record.
const ENDED_WITHOUT: &str =
    "원본이 exit 이벤트 없이 끝났을 수 있습니다(시그널, process.abort, process.reallyExit)";

/// Checks and builds the core and the napi-rs bind crate of `partial`
/// (`check`: `cargo check` only).
pub fn build(
    partial: &Path,
    target_dir: Option<&Path>,
    isolation: Isolation,
    check: bool,
) -> Result<Built, Error> {
    let plan = tsp::read_plan(partial)?;
    build_with(partial, &template(&plan), target_dir, isolation, check)
}

/// What the rules give the bind crate of a TypeScript plan.
fn template(plan: &tsp::TsPlan) -> BindTemplate<'static> {
    BindTemplate {
        files: bind::files(&plan.functions),
        env: &[],
        build_rs_sha256: Some(bind::BUILD_RS_SHA256),
        // The TS plan has no record structs (stage 5A-ts).
        records: &[],
        runtime: crate::crate_check::CoreRuntime::Js,
        library: "librustport_bind.so",
    }
}

/// [`check_messages`] on a TypeScript partial folder.
pub(crate) fn check_core(
    partial: &Path,
    target_dir: Option<&Path>,
    isolation: Isolation,
) -> Result<Option<CheckFailure>, Error> {
    let plan = tsp::read_plan(partial)?;
    check_messages(partial, &template(&plan), target_dir, isolation)
}

/// A copy of `src` in `parent`, linked by `json`.
fn linked_copy(src: &Path, parent: &Path, json: &str) -> Result<std::path::PathBuf, Error> {
    let copy = parent.join("ts");
    fsutil::copy_tree(src, &copy, TREE_LIMITS, &[])
        .map_err(|e| Error::failed(format!("원본 소스를 복사하지 못했습니다: {e}")))?;
    tsp::link(&copy, json)?;
    copy.canonicalize()
        .map_err(|e| Error::failed(format!("연결된 복사본을 열지 못했습니다: {e}")))
}

/// `rustport compare <sample> --partial <folder>` on a TypeScript sample.
pub fn compare_partial(
    options: &PartialCompareOptions,
    sample: &Sample,
    isolation: Isolation,
) -> Result<bool, Error> {
    let plan = tsp::read_plan(&options.partial)?;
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
    // The plan must be the rules' plan for its selection on this sample,
    // and the linked copy is made again from the sample's source: the
    // folder's `ts/` is never run.
    let again = plan_for(&options.sample, None, plan.selected.clone(), options.json)?.plan;
    if again != plan {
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
    let src = frontend::source_folder(&sample.src_dir())?;
    let linked_dir = fsutil::temp_dir("rustport-linked-")
        .map_err(|e| Error::failed(format!("임시 폴더를 만들지 못했습니다: {e}")))?;
    let linked = linked_copy(&src, linked_dir.path(), &plan.link_json("link"))?;
    let addon = linked.join("rustport.node");
    fs::copy(&built.library, &addon).map_err(|e| {
        Error::failed(format!(
            "네이티브 애드온을 놓지 못했습니다: {}: {e}",
            show_path(&addon)
        ))
    })?;
    let watch_dir = fsutil::temp_dir("rustport-watch-")
        .map_err(|e| Error::failed(format!("임시 폴더를 만들지 못했습니다: {e}")))?;
    let watched = linked_copy(&src, watch_dir.path(), &plan.link_json("watch"))?;
    let hooks_dir = frontend::ts_frontend_dir();
    let not_node = "[original] run이 node로 시작하지 않습니다";
    let mut results = Vec::new();
    let mut calls: BTreeMap<String, Vec<Value>> = BTreeMap::new();
    let mut unrecorded = Vec::new();
    for case in &sample.cases {
        // The original runs under the same hooks (`run` mode) as the linked
        // copy, from the sample's source, so both times carry their fixed
        // cost (issue #92).
        let record = record_name("run");
        let hooked = |dir: &Path, linked: Option<&Path>| {
            let argv = sample::expand(&sample.run, dir, None);
            tsp::node_argv(&argv, &[tsp::hooks_flag("run", &record)]).map(|full| {
                let jail = commands::original_jail(isolation, &full, dir, linked, Some(&hooks_dir));
                (full, jail)
            })
        };
        let run = hooked(&linked, Some(&linked));
        if run.is_none() {
            return Err(Error::usage(not_node));
        }
        results.push(run_linked(case, hooked(&src, None), run, &record, UNJUDGED));
        let record = record_name("capture");
        let argv = sample::expand(&sample.run, &watched, None);
        let full = tsp::node_argv(&argv, &[tsp::hooks_flag("capture", &record)])
            .ok_or_else(|| Error::usage(not_node))?;
        let jail = commands::original_jail(isolation, &full, &watched, None, Some(&hooks_dir));
        if !capture_with(case, &full, &jail, &record, &mut calls) {
            unrecorded.push(case.name.clone());
        }
    }
    let unchecked: Vec<String> = plan
        .selected
        .iter()
        .filter(|id| calls.get(*id).is_none_or(Vec::is_empty))
        .cloned()
        .collect();
    let functions: BTreeMap<&str, Value> = plan
        .functions
        .iter()
        .map(|f| {
            (
                f.id.as_str(),
                json!({"file": f.file, "name": f.name, "export": f.export}),
            )
        })
        .collect();
    let input = serde_json::to_string(&json!({"calls": calls, "functions": functions}))
        .map_err(|e| Error::failed(format!("JSON을 만들지 못했습니다: {e}")))?;
    let argv: Vec<OsString> = vec![
        "node".into(),
        "--disable-warning=ExperimentalWarning".into(),
        hooks_dir.join("partial_calls.mjs").into(),
        linked.clone().into(),
        "calls.json".into(),
        BENCH_SECONDS.to_string().into(),
    ];
    let value = if calls.is_empty() {
        json!({})
    } else {
        run_calls(argv, &input, &linked, &hooks_dir, isolation)?
    };
    let compared: BTreeMap<String, Value> = value["functions"]
        .as_object()
        .map(|m| m.iter().map(|(k, v)| (k.clone(), v.clone())).collect())
        .unwrap_or_default();
    report(
        options,
        sample,
        &results,
        &compared,
        &unrecorded,
        &unchecked,
        ENDED_WITHOUT,
        value["boundary_us"].as_f64(),
    )
}
