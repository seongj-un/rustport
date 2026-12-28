//! `rustport convert --partial` for TypeScript (docs/partial.md
//! "TypeScript"): the core crate as for Python, the napi-rs bind crate the
//! rules write ([`bind`]), and a copy of the original's source (`ts/`)
//! whose chosen functions call into Rust.

use std::collections::{BTreeMap, BTreeSet};

use crate::convert::{self, ConvertOptions};
use crate::error::Error;
use crate::frontend;
use crate::fsutil::{self, TREE_LIMITS};
use crate::lang::Lang;
use crate::partial::bind_py::CORE_LIB;
use crate::partial::convert::{bundle_of, prepare_out, reads_of};
use crate::partial::ts::bind;
use crate::partial::ts::suggest::{analyze, boundaries, entry_file, read_ts};
use crate::partial::ts::{self as tsp, TS_PLAN_SCHEMA_VERSION, TsBoundFn, TsParam, TsPlan};
use crate::partial::{PLAN_FILE, SELECTION_FILE, core_crate, fill, selection_toml};
use crate::skeleton::{self, Filled, Skeleton, SlotKind};
use crate::text::{escape_controls, show_path};

/// What the rules make of a selection; `classes`: the exception classes
/// the core holds whole, for a fill's prompts; `node`: what the program
/// uses of Node, for the runtime's outline in those prompts.
pub struct Planned {
    pub plan: TsPlan,
    pub core: Skeleton,
    pub others: Vec<String>,
    pub classes: Vec<fill::prompt::ClassSource>,
    pub node: crate::fill::prompt::NodeUse,
}

/// The rules' plan for `selected` in `project` (`convert --partial` writes
/// it; `compare --partial` makes it again and requires the folder's plan
/// to be the same).
pub fn plan_for(
    project: &std::path::Path,
    lang: Option<Lang>,
    selected: Vec<String>,
    stdout_is_json: bool,
) -> Result<Planned, Error> {
    let (input, facts, skeleton) = read_ts(project, lang, stdout_is_json)?;
    let entry = input.sample.as_ref().and_then(entry_file);
    let analysis = analyze(&input.program, &facts, &skeleton, None, entry.as_deref());
    let bundle = bundle_of(&selected, &analysis, &facts.facts.functions)?;
    let mut keep: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for id in &bundle {
        if let Some((file, name)) = id.split_once(':') {
            keep.entry(file.to_string())
                .or_default()
                .insert(name.to_string());
        }
    }
    // No record classes: 5A-ts moves no class (interfaces and type aliases
    // stay with their modules, as for Python). A function reads constants
    // of other files too (`import { daysInYear } from "./consts.ts"`): the
    // module of each stays with its constants, as for Python, so the
    // constant is in the core's outline, and one the rules could not write
    // is asked for before the function that reads it (review of PR #180).
    let reads = reads_of(&bundle, &facts.facts.functions);
    let pruned = core_crate::prune_with_constants(&input.program, &keep, &BTreeSet::new(), &reads);
    let core = skeleton::generate_partial(&pruned, CORE_LIB);
    // The boundary read again on the core the bind crate calls: its
    // structs and signatures are the ones that will be built.
    let found = boundaries(&pruned, &core);
    let slots: BTreeMap<(&str, &str), &skeleton::Slot> = core
        .slots
        .iter()
        .filter(|s| s.kind == SlotKind::Function && s.owner.is_none())
        .map(|s| ((s.ts_file.as_str(), s.ts_name.as_str()), s))
        .collect();
    let mut functions = Vec::with_capacity(selected.len());
    for (i, id) in selected.iter().enumerate() {
        let (file, name) = id.split_once(':').expect("checked ids");
        let slot = slots.get(&(file, name)).copied().ok_or_else(|| {
            Error::failed(format!(
                "core 뼈대에 함수 자리가 없습니다: {}",
                escape_controls(id)
            ))
        })?;
        let (_, boundary) = match found.get(id) {
            Some(Ok(b)) => b.clone(),
            Some(Err(why)) => {
                return Err(Error::usage(format!(
                    "경계를 넘을 수 없습니다: {}: {}",
                    escape_controls(id),
                    escape_controls(why)
                )));
            }
            None => {
                return Err(Error::failed(format!(
                    "core 뼈대에 함수 자리가 없습니다: {}",
                    escape_controls(id)
                )));
            }
        };
        functions.push(TsBoundFn {
            id: id.clone(),
            file: file.to_string(),
            name: name.to_string(),
            export: format!("f{i}"),
            rust_path: format!("{CORE_LIB}::{}::{}", slot.module, slot.name),
            params: boundary
                .params
                .into_iter()
                .map(|(name, shape, pass)| TsParam { name, shape, pass })
                .collect(),
            returns: boundary.returns,
            throws: boundary.throws,
        });
    }
    let chosen: BTreeSet<&String> = selected.iter().collect();
    let others: Vec<String> = bundle
        .iter()
        .filter(|id| !chosen.contains(id))
        .cloned()
        .collect();
    let plan = TsPlan {
        schema_version: TS_PLAN_SCHEMA_VERSION,
        lang: "ts".to_string(),
        selected,
        bundle,
        functions,
    };
    plan.validate()?;
    let classes = fill::prompt::exception_classes(&pruned, &core);
    // Asked of every file of the program, as a full conversion asks (issue
    // #266): a prompt shows the functions of the core, and `import { join }
    // from "node:path"` stands at the top of their file or of another.
    let node = crate::fill::prompt::NodeUse::of(input.sources.values().map(String::as_str));
    Ok(Planned {
        plan,
        core,
        others,
        classes,
        node,
    })
}

/// `rustport convert --partial` on a TypeScript project: the skeleton
/// core, the bind crate and the linked copy; then, unless
/// `--skeleton-only`, the model writes the core's bodies (stage 5B,
/// [`fill`]). `model`: a test's own backend; `None` is `claude`, or the
/// `--replay` recordings.
pub fn convert_partial(
    options: &ConvertOptions,
    selected: Vec<String>,
    model: Option<fill::Model<'_>>,
) -> Result<bool, Error> {
    let isolation = convert::isolation()?;
    let Planned {
        plan,
        core,
        others,
        classes,
        node,
    } = plan_for(&options.project, options.lang, selected, false)?;
    if !options.skeleton_only
        && let Some(dir) = &options.replay
    {
        fill::check_replay(dir, &plan.lang, &plan.selected)?;
    }
    prepare_out(&options.out)?;
    let out = &options.out;
    convert::write_crate(&out.join("core"), &core_crate::library_files(&core))?;
    convert::write_crate(&out.join("bind"), &bind::files(&plan.functions))?;
    let plan_text = serde_json::to_string_pretty(&plan)
        .map_err(|e| Error::failed(format!("JSON을 만들지 못했습니다: {e}")))?;
    convert::write_crate(
        out,
        &BTreeMap::from([
            (
                SELECTION_FILE.to_string(),
                selection_toml(&plan.selected, &others),
            ),
            (PLAN_FILE.to_string(), format!("{plan_text}\n")),
        ]),
    )?;
    let src = frontend::source_folder(&options.project.join("src"))?;
    let copy = out.join("ts");
    fsutil::copy_tree(&src, &copy, TREE_LIMITS, &[])
        .map_err(|e| Error::failed(format!("원본 소스를 복사하지 못했습니다: {e}")))?;
    tsp::link(&copy, &plan.link_json("link"))?;
    say!(
        "부분 변환: 고른 함수 {}개, 함께 옮길 함수 {}개, 네이티브 애드온 1개(rustport.node)",
        plan.selected.len(),
        others.len()
    );
    for id in &plan.bundle {
        say!("  core  {}", escape_controls(id));
    }
    say!("결과: {}", show_path(out));
    if !options.skeleton_only {
        // The TypeScript the prompts show (the functions, and the classes
        // shown whole), for the runtime's outline: `js::NumKey` is listed
        // only where a `Map<number, ...>` is. The functions of `node:path`,
        // `js::cwd` and `js::homedir` are listed by what the program uses
        // (`node`).
        let shown: Vec<&str> = core
            .slots
            .iter()
            .map(|s| s.ts_source.as_str())
            .chain(classes.iter().map(|c| c.source.as_str()))
            .collect();
        return fill::run(
            &fill::Job {
                options,
                isolation,
                lang: "TypeScript",
                lang_id: "ts",
                fence: "ts",
                core: &core,
                // As in the build's own check of a TypeScript core
                // (`compare::build`): the TS plan has no record structs.
                records: &[],
                selected: &plan.selected,
                bundle: &plan.bundle,
                system: fill::ts::system(),
                runtime_intro: fill::ts::RUNTIME_INTRO,
                runtime_outline: crate::fill::prompt::runtime_outline(
                    &core.outline(&Filled::default()),
                    &shown.join("\n"),
                    node,
                ),
                boundary: fill::ts::boundary(&plan.functions),
                extra: Vec::new(),
                classes,
                speed: fill::SpeedRule::Faster,
                check_core: crate::partial::ts::compare::check_core,
            },
            model,
        );
    }
    crate::partial::ts::compare::build(out, options.target_dir.as_deref(), isolation, true)?;
    say!("cargo check: core와 bind를 확인했습니다");
    say!(
        "연결된 복사본({})은 빌드한 애드온을 rustport.node로 옆에 두면 실행됩니다(compare --partial이 그렇게 합니다)",
        show_path(&copy)
    );
    Ok(true)
}
