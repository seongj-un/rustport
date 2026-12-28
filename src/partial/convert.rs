//! `rustport convert --partial` (`docs/partial.md`): the chosen functions
//! become the `core` crate (the skeleton; 5A writes no bodies), the rules
//! write the `bind` crate, and a copy of the original's source calls them
//! (`python/`). Nothing in the project changes.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use crate::convert::{self, ConvertOptions};
use crate::error::Error;
use crate::frontend;
use crate::fsutil::{self, TREE_LIMITS};
use crate::lang::Lang;
use crate::partial::bind_py::{self, BoundFn, BoundParam, ParamKind};
use crate::partial::suggest::{self, Analysis};
use crate::partial::{
    FILL_REPORT_FILE, FunctionFacts, PLAN_FILE, Plan, REPORT_FILE, SELECTION_FILE, core_crate,
    fill, read_selection, records, selection_toml,
};
use crate::skeleton::{self, Skeleton, SlotKind};
use crate::text::{escape_controls, show_path};

/// Version of `rustport-partial.json` (2: each parameter's kind; 3:
/// records, and methods with their class and kind).
pub const PLAN_SCHEMA_VERSION: u32 = 3;

/// Makes `out` ready: a new or empty folder, or an earlier partial output
/// (it has [`PLAN_FILE`]), whose parts are removed. Any other folder is
/// refused.
///
/// The parts are every file and folder a partial conversion writes there,
/// of all three languages: what is written afterwards is written as new,
/// and a link left under one of those names is removed with it instead of
/// being written through. An earlier C output kept its `c/` (issue #191).
pub(crate) fn prepare_out(out: &Path) -> Result<(), Error> {
    let fail = |e: std::io::Error| {
        Error::failed(format!(
            "--out 폴더를 준비하지 못했습니다: {}: {e}",
            show_path(out)
        ))
    };
    match fs::symlink_metadata(out) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return fs::create_dir_all(out).map_err(fail);
        }
        Err(e) => return Err(fail(e)),
        Ok(meta) if !meta.is_dir() => {
            return Err(Error::usage(format!(
                "--out 경로가 폴더가 아닙니다: {}",
                show_path(out)
            )));
        }
        Ok(_) => {}
    }
    if fs::read_dir(out).map_err(fail)?.next().is_none() {
        return Ok(());
    }
    if !out.join(PLAN_FILE).is_file() {
        return Err(Error::usage(format!(
            "--out 폴더가 비어 있지 않고 이전 부분 변환 결과({PLAN_FILE})도 아닙니다. 새 경로나 빈 폴더를 주세요: {}",
            show_path(out)
        )));
    }
    for name in [PLAN_FILE, SELECTION_FILE, REPORT_FILE, FILL_REPORT_FILE] {
        match fs::remove_file(out.join(name)) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(fail(e)),
        }
    }
    // `python`, `ts` and `c` are the linked copies of the three languages.
    for dir in ["core", "bind", "python", "ts", "c"] {
        match fs::remove_dir_all(out.join(dir)) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(fail(e)),
        }
    }
    Ok(())
}

/// The chosen functions and every project function they call, directly or
/// not, by id; refuses a function `suggest` leaves out, naming why.
pub fn bundle_of(
    selected: &[String],
    analysis: &Analysis,
    facts: &[FunctionFacts],
) -> Result<Vec<String>, Error> {
    let by_id: BTreeMap<&str, &FunctionFacts> = facts.iter().map(|f| (f.id.as_str(), f)).collect();
    for id in selected {
        let Some(judged) = analysis.get(id) else {
            return Err(Error::usage(format!(
                "--partial의 함수가 프로젝트에 없습니다(모듈 수준 함수는 파일.py:이름, 레코드의 메서드는 파일.py:클래스.메서드): {}",
                escape_controls(id)
            )));
        };
        if !judged.reasons.is_empty() {
            let reasons: Vec<&str> = judged.reasons.iter().map(|r| r.detail.as_str()).collect();
            return Err(Error::usage(format!(
                "옮길 수 없는 함수입니다: {}: {}",
                escape_controls(id),
                escape_controls(&reasons.join("; "))
            )));
        }
    }
    let mut seen: BTreeSet<String> = BTreeSet::new();
    let mut queue: Vec<String> = selected.to_vec();
    while let Some(id) = queue.pop() {
        if !seen.insert(id.clone()) {
            continue;
        }
        if let Some(f) = by_id.get(id.as_str()) {
            queue.extend(f.calls.iter().cloned());
        }
    }
    Ok(seen.into_iter().collect())
}

/// The module state the functions of `bundle` read, as the facts name it
/// (`reads_state`): each as the file that defines the name, and the name.
/// [`core_crate::prune_with_constants`] follows the imports of the program
/// and is told of the rest by this: an import inside a function.
pub fn reads_of(bundle: &[String], facts: &[FunctionFacts]) -> BTreeSet<(String, String)> {
    let by_id: BTreeMap<&str, &FunctionFacts> = facts.iter().map(|f| (f.id.as_str(), f)).collect();
    bundle
        .iter()
        .filter_map(|id| by_id.get(id.as_str()))
        .flat_map(|f| f.reads_state.iter())
        .filter_map(|state| state.split_once(':'))
        .map(|(file, name)| (file.to_string(), name.to_string()))
        .collect()
}

/// `rustport convert --partial`: the skeleton core, the bind crate and
/// the linked copy; then, unless `--skeleton-only`, the model writes the
/// core's bodies (stage 5B, [`fill`]). Returns whether the result is
/// complete: with `--skeleton-only` the crates pass `cargo check`,
/// otherwise the filled core is accepted on `compare --partial`.
pub fn convert_partial(options: &ConvertOptions, partial: &str) -> Result<bool, Error> {
    convert_partial_with(options, partial, None)
}

/// [`convert_partial`] with the model given (a test's own backend).
/// `None`: `claude`, or the `--replay` recordings.
pub fn convert_partial_with(
    options: &ConvertOptions,
    partial: &str,
    model: Option<fill::Model<'_>>,
) -> Result<bool, Error> {
    if options.skeleton_only && (options.record_llm.is_some() || options.replay.is_some()) {
        return Err(Error::usage(
            "--skeleton-only에는 --record-llm과 --replay를 쓸 수 없습니다(뼈대만 쓸 때는 모델에 묻지 않습니다)",
        ));
    }
    let lang = crate::partial::ts::suggest::project_lang(&options.project, options.lang)?;
    let selected = read_selection(partial)?;
    if !options.skeleton_only {
        // Before anything is written: a fill needs cases to judge with.
        fill::precheck(options)?;
    }
    match lang {
        Lang::Ts => {
            return crate::partial::ts::convert::convert_partial(options, selected, model);
        }
        Lang::C => return crate::partial::c::convert::convert_partial(options, selected, model),
        _ => {}
    }
    let isolation = convert::isolation()?;
    let Planned {
        plan,
        core,
        others,
        classes,
    } = plan_for(&options.project, options.lang, selected, false)?;
    let (selected, bundle) = (&plan.selected, &plan.bundle);
    if !options.skeleton_only
        && let Some(dir) = &options.replay
    {
        fill::check_replay(dir, &plan.lang, selected)?;
    }
    prepare_out(&options.out)?;
    let out = &options.out;
    convert::write_crate(&out.join("core"), &core_crate::library_files(&core))?;
    convert::write_crate(
        &out.join("bind"),
        &bind_py::files(&plan.functions, &plan.records),
    )?;
    let plan_text = serde_json::to_string_pretty(&plan)
        .map_err(|e| Error::failed(format!("JSON을 만들지 못했습니다: {e}")))?;
    convert::write_crate(
        out,
        &BTreeMap::from([
            (
                SELECTION_FILE.to_string(),
                selection_toml(selected, &others),
            ),
            (PLAN_FILE.to_string(), format!("{plan_text}\n")),
        ]),
    )?;
    let src = frontend::source_folder(&options.project.join("src"))?;
    let python = out.join("python");
    fsutil::copy_tree(&src, &python, TREE_LIMITS, &["__pycache__"])
        .map_err(|e| Error::failed(format!("원본 소스를 복사하지 못했습니다: {e}")))?;
    link(&python, &plan)?;
    say!(
        "부분 변환: 고른 함수 {}개, 함께 옮길 함수 {}개, 확장 모듈 {}개",
        selected.len(),
        others.len(),
        plan.link_modules().len()
    );
    for id in bundle {
        say!("  core  {}", escape_controls(id));
    }
    say!("결과: {}", show_path(out));
    if options.skeleton_only {
        crate::partial::compare::check_build(out, options.target_dir.as_deref(), isolation)?;
        say!("cargo check: core와 bind를 확인했습니다");
        return Ok(true);
    }
    // What the requests say about the core's functions decides which
    // parts of the runtime the outline shows (`py::pattern`, issue #182):
    // one outline for every request of the fill, as in a whole conversion.
    let hints: Vec<&str> = core
        .slots
        .iter()
        .flat_map(|slot| slot.hints.iter().map(String::as_str))
        .collect();
    fill::run(
        &fill::Job {
            options,
            isolation,
            lang: "Python",
            lang_id: "python",
            fence: "python",
            core: &core,
            records: &plan.records,
            selected,
            bundle,
            system: fill::python::system(),
            runtime_intro: fill::python::RUNTIME_INTRO,
            runtime_outline: crate::fill::prompt::runtime_outline_py(&hints),
            boundary: fill::python::boundary(&plan.functions),
            extra: Vec::new(),
            classes,
            speed: fill::SpeedRule::Faster,
            check_core: crate::partial::compare::check_core,
        },
        model,
    )
}

/// What the rules make of a selection: the plan, the core skeleton, the
/// bundle's functions beyond the selection, and the exception classes the
/// core holds whole, for a fill's prompts.
pub struct Planned {
    pub plan: Plan,
    pub core: Skeleton,
    pub others: Vec<String>,
    pub classes: Vec<fill::prompt::ClassSource>,
}

/// The rules' plan for `selected` in `project` (`convert --partial`
/// writes it; `compare --partial` makes it again and requires the
/// folder's plan to be the same). Progress lines go to stderr when
/// `stdout_is_json`.
pub fn plan_for(
    project: &Path,
    lang: Option<Lang>,
    selected: Vec<String>,
    stdout_is_json: bool,
) -> Result<Planned, Error> {
    let (input, facts, skeleton) = suggest::read_python(project, lang, stdout_is_json)?;
    let entry = input.sample.as_ref().and_then(suggest::entry_script);
    let analysis = suggest::analyze(&input.program, &facts, &skeleton, None, entry.as_deref());
    let bundle = bundle_of(&selected, &analysis, &facts.functions)?;
    let by_id: BTreeMap<&str, &FunctionFacts> =
        facts.functions.iter().map(|f| (f.id.as_str(), f)).collect();
    let mut keep: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for id in &bundle {
        if let Some((file, name)) = id.split_once(':') {
            keep.entry(file.to_string())
                .or_default()
                .insert(name.to_string());
        }
    }
    // Every record class stays in the core (its struct and its rule-written
    // constructor; only the bundle's methods), so a function's types and a
    // record's fields find it.
    let record_classes: BTreeSet<(String, String)> = facts
        .classes
        .iter()
        .filter(|c| c.is_record())
        .map(|c| (c.file.clone(), c.name.clone()))
        .collect();
    // A function reads constants of other modules too (`from consts import
    // RATES as R`): the module of each stays with its constants, so the
    // model is shown the constant and asked for it like one of the
    // function's own module. The facts name what a function reads by the
    // file that defines it, an import inside the function included.
    let reads = reads_of(&bundle, &facts.functions);
    let pruned = core_crate::prune_with_constants(&input.program, &keep, &record_classes, &reads);
    let core = skeleton::generate_partial(&pruned, bind_py::CORE_LIB);
    let records = records::records(&facts, &core);
    let slots: BTreeMap<(&str, &str), &skeleton::Slot> = core
        .slots
        .iter()
        .filter(|s| match s.kind {
            SlotKind::Function => s.owner.is_none(),
            SlotKind::Method => true,
            _ => false,
        })
        .map(|s| ((s.ts_file.as_str(), s.ts_name.as_str()), s))
        .collect();
    let extensions =
        bind_py::extensions(selected.iter().filter_map(|id| Some(id.split_once(':')?.0)));
    let mut functions = Vec::new();
    for id in &selected {
        let (file, name) = id.split_once(':').expect("checked ids");
        let f = by_id[id.as_str()];
        let slot = slots.get(&(file, name)).copied().ok_or_else(|| {
            Error::failed(format!(
                "core 뼈대에 함수 자리가 없습니다: {}",
                escape_controls(id)
            ))
        })?;
        let signature = slot.signature.as_deref().ok_or_else(|| {
            Error::failed(format!(
                "core 뼈대가 시그니처를 정하지 못했습니다: {}",
                escape_controls(id)
            ))
        })?;
        let kind = bind_py::FnKind::of_method(f.method_kind.as_deref()).ok_or_else(|| {
            Error::usage(format!(
                "경계를 넘을 수 없는 메서드 종류입니다: {}",
                escape_controls(id)
            ))
        })?;
        let record = match &f.owner {
            Some(owner) => Some(records.records.get(owner).ok_or_else(|| {
                Error::usage(format!(
                    "레코드(필드만으로 정해지는 dataclass·NamedTuple)가 아닌 클래스의 메서드입니다: {}",
                    escape_controls(id)
                ))
            })?),
            None => None,
        };
        let resolver = records.resolver(&slot.module, slot.owner.as_deref());
        let bind_py::Boundary {
            receiver,
            params,
            returns,
            throws,
        } = bind_py::boundary_of(signature, &resolver).map_err(|why| {
            Error::usage(format!(
                "경계를 넘을 수 없는 타입입니다: {}: {why}",
                escape_controls(id)
            ))
        })?;
        let mut facts_params = f.params.iter();
        let mut bound = Vec::with_capacity(params.len() + 1);
        // A method's `self`, a class method's `cls`: the first Python
        // parameter, not one of the core function's.
        let first = match (kind, receiver, record) {
            (bind_py::FnKind::Method | bind_py::FnKind::Property, Some((owned, pass)), Some(_)) => {
                Some((ParamKind::Receiver, owned, pass))
            }
            (bind_py::FnKind::Class, None, Some(record)) => Some((
                ParamKind::Cls,
                record.rust_path.clone(),
                bind_py::Pass::Value,
            )),
            (bind_py::FnKind::Function | bind_py::FnKind::Static, None, _) => None,
            _ => {
                return Err(Error::failed(format!(
                    "메서드 종류와 core 시그니처의 self가 맞지 않습니다: {}",
                    escape_controls(id)
                )));
            }
        };
        if let Some((kind, owned, pass)) = first {
            let p = facts_params.next().ok_or_else(|| {
                Error::failed(format!(
                    "메서드에 self(또는 cls) 매개변수가 없습니다: {}",
                    escape_controls(id)
                ))
            })?;
            bound.push(BoundParam {
                name: p.name.clone(),
                kind,
                owned,
                pass,
            });
        }
        let facts_params: Vec<_> = facts_params.collect();
        if facts_params.len() != params.len() {
            return Err(Error::failed(format!(
                "Python 매개변수와 core 시그니처의 매개변수 수가 다릅니다: {}",
                escape_controls(id)
            )));
        }
        for (p, (owned, pass)) in facts_params.into_iter().zip(params) {
            let kind = match p.kind.as_str() {
                "positional" => ParamKind::Positional,
                "keyword_only" => ParamKind::KeywordOnly,
                // `suggest` leaves out `*args` and `**kwargs`.
                other => {
                    return Err(Error::failed(format!(
                        "경계를 넘을 수 없는 매개변수 종류입니다: {}: {} ({})",
                        escape_controls(id),
                        escape_controls(&p.name),
                        escape_controls(other)
                    )));
                }
            };
            bound.push(BoundParam {
                name: p.name.clone(),
                kind,
                owned,
                pass,
            });
        }
        let rust_path = match &slot.owner {
            Some(owner) => format!(
                "{}::{}::{owner}::{}",
                bind_py::CORE_LIB,
                slot.module,
                slot.name
            ),
            None => format!("{}::{}::{}", bind_py::CORE_LIB, slot.module, slot.name),
        };
        functions.push(BoundFn {
            id: id.clone(),
            file: file.to_string(),
            name: f.name.clone(),
            extension: extensions[file].clone(),
            rust_path,
            params: bound,
            returns,
            throws,
            owner: f.owner.clone(),
            kind,
        });
    }
    let chosen: BTreeSet<&String> = selected.iter().collect();
    let others: Vec<String> = bundle
        .iter()
        .filter(|id| !chosen.contains(id))
        .cloned()
        .collect();
    let plan = Plan {
        schema_version: PLAN_SCHEMA_VERSION,
        lang: "python".to_string(),
        selected,
        bundle,
        functions,
        records: records.records.into_values().collect(),
    };
    let classes = fill::prompt::exception_classes(&pruned, &core);
    Ok(Planned {
        plan,
        core,
        others,
        classes,
    })
}

/// Runs `partial_link.py` on the copy, confined, writing only there.
pub fn link(python: &Path, plan: &Plan) -> Result<(), Error> {
    let dir = frontend::py_frontend_dir();
    let script = dir.join("partial_link.py");
    let modules = serde_json::json!({ "modules": plan.link_modules() }).to_string();
    let python = python.canonicalize().map_err(|e| {
        Error::failed(format!(
            "복사본 폴더를 열지 못했습니다: {}: {e}",
            show_path(python)
        ))
    })?;
    frontend::run_tool(
        "Python 연결 코드",
        "python3",
        &dir,
        &python,
        |src, work| {
            vec![
                "python3".into(),
                "-I".into(),
                "-B".into(),
                script.clone().into(),
                src.into(),
                work.join("plan.json").into(),
            ]
        },
        Some(("plan.json", &modules)),
        &[&python],
    )?;
    Ok(())
}
