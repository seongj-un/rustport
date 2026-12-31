//! `rustport convert --partial` for C (docs/partial.md "C"): the core
//! crate as for Python and TypeScript, the static-library bind crate the
//! rules write ([`bind`]), and a copy of the original's source (`c/`)
//! whose chosen functions call into Rust ([`link`], the run build).

use std::collections::{BTreeMap, BTreeSet};

use crate::convert::{self, ConvertOptions};
use crate::error::Error;
use crate::frontend_c::SIGNED_CHAR;
use crate::lang::Lang;
use crate::partial::bind_py::CORE_LIB;
use crate::partial::c::facts::{CFacts, CFunction};
use crate::partial::c::link::{self, LINK_FILE, Mode};
use crate::partial::c::suggest::{analyze, boundaries, read_c, read_sources, source_copy};
use crate::partial::c::{C_PLAN_SCHEMA_VERSION, CBoundFn, CParam, CPass, CPlan, bind, export_name};
use crate::partial::convert::prepare_out;
use crate::partial::suggest::Analysis;
use crate::partial::{PLAN_FILE, SELECTION_FILE, core_crate, fill, selection_toml};
use crate::skeleton::{self, Skeleton, SlotKind};
use crate::text::{escape_controls, show_path};

/// The record name the `c/` copy's run build writes (each case runs in a
/// folder of its own).
pub const COPY_RECORD: &str = ".rustport-c-run.json";

/// What the rules make of a selection.
pub struct Planned {
    pub plan: CPlan,
    pub core: Skeleton,
    pub others: Vec<String>,
    pub facts: CFacts,
    /// The project's sample, read with the facts (no second clang run and
    /// no c2rust: the prompts of a partial fill show the C source alone).
    pub sample: Option<crate::sample::Sample>,
    /// What the core's functions name outside their own text, for the
    /// prompts of a fill (stage 5B), title and text: the `#define`s of
    /// their files, the project headers those include
    /// ([`fill::c::context`]) and the constants of the files left out
    /// ([`fill::c::constants`]).
    pub context: Vec<(String, String)>,
}

/// The selected functions and every project function they call, directly
/// or not: the core crate holds them all.
pub fn bundle_of(
    selected: &[String],
    analysis: &Analysis,
    facts: &CFacts,
) -> Result<Vec<String>, Error> {
    let by_id: BTreeMap<&str, &CFunction> =
        facts.functions.iter().map(|f| (f.id.as_str(), f)).collect();
    for id in selected {
        let Some(judged) = analysis.get(id) else {
            return Err(Error::usage(format!(
                "--partial의 함수가 프로젝트에 없습니다(파일.c:함수, 파일은 정의가 있는 .c 파일): {}",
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

/// The rules' plan for `selected` in `project` (`convert --partial` writes
/// it; `compare --partial` makes it again and requires the folder's plan
/// to be the same).
pub fn plan_for(
    project: &std::path::Path,
    lang: Option<Lang>,
    selected: Vec<String>,
    stdout_is_json: bool,
) -> Result<Planned, Error> {
    let (input, facts, skeleton) = read_c(project, lang, stdout_is_json)?;
    let analysis = analyze(&input.program, &facts, &skeleton, None);
    let bundle = bundle_of(&selected, &analysis, &facts)?;
    let by_id: BTreeMap<&str, &CFunction> =
        facts.functions.iter().map(|f| (f.id.as_str(), f)).collect();
    let mut keep: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for id in &bundle {
        if let Some((file, name)) = id.split_once(':') {
            keep.entry(file.to_string())
                .or_default()
                .insert(name.to_string());
        }
    }
    let pruned = core_crate::prune(&input.program, &keep, &BTreeSet::new());
    let mut core = skeleton::generate(&pruned, CORE_LIB);
    // The boundary read again on the core the bind crate calls: its
    // structs and signatures are the ones that will be built.
    let found = boundaries(&pruned, &core, &facts);
    let slots: BTreeMap<(&str, &str), &skeleton::Slot> = core
        .slots
        .iter()
        .filter(|s| s.kind == SlotKind::Function && s.owner.is_none())
        .map(|s| ((s.ts_file.as_str(), s.ts_name.as_str()), s))
        .collect();
    let mut structs = Vec::new();
    let mut functions = Vec::with_capacity(selected.len());
    let mut signatures: BTreeMap<String, String> = BTreeMap::new();
    for (i, id) in selected.iter().enumerate() {
        let (file, name) = id.split_once(':').expect("checked ids");
        let missing = || {
            Error::failed(format!(
                "core 뼈대에 함수 자리가 없습니다: {}",
                escape_controls(id)
            ))
        };
        let slot = slots.get(&(file, name)).copied().ok_or_else(missing)?;
        let f = by_id.get(id.as_str()).copied().ok_or_else(missing)?;
        let boundary = match found.get(id) {
            Some(Ok((_, _, b))) => b.clone().merged(&mut structs),
            Some(Err(why)) => {
                return Err(Error::usage(format!(
                    "경계를 넘을 수 없습니다: {}: {}",
                    escape_controls(id),
                    escape_controls(why)
                )));
            }
            None => return Err(missing()),
        };
        let signature = slot
            .signature
            .as_deref()
            .and_then(|s| uninit_outputs(s, &boundary.params))
            .and_then(|s| public(&s))
            .ok_or_else(|| {
                Error::failed(format!(
                    "core 뼈대의 시그니처를 고치지 못했습니다: {}",
                    escape_controls(id)
                ))
            })?;
        signatures.insert(slot.id.clone(), signature);
        let params = boundary
            .params
            .into_iter()
            .zip(&f.params)
            .map(|((name, pass), facts)| CParam {
                name,
                c_type: facts.c_type.clone(),
                pass,
            })
            .collect();
        functions.push(CBoundFn {
            id: id.clone(),
            file: file.to_string(),
            name: name.to_string(),
            export: export_name(i),
            rust_path: format!("{CORE_LIB}::{}::{}", slot.module, slot.name),
            is_static: f.storage.as_deref() == Some("static"),
            params,
            c_returns: f.returns.clone(),
            returns: boundary.returns,
        });
    }
    for slot in &mut core.slots {
        if let Some(signature) = signatures.remove(&slot.id) {
            slot.signature = Some(signature);
        }
    }
    let chosen: BTreeSet<&String> = selected.iter().collect();
    let others: Vec<String> = bundle
        .iter()
        .filter(|id| !chosen.contains(id))
        .cloned()
        .collect();
    let plan = CPlan {
        schema_version: C_PLAN_SCHEMA_VERSION,
        lang: "c".to_string(),
        selected,
        bundle,
        functions,
        structs,
    };
    plan.validate()?;
    let read = plan.bundle.iter().filter_map(|id| by_id.get(id.as_str()));
    // Without those of the functions' own files: the core has them.
    let read = read.flat_map(|f| {
        let own = pruned.module(&f.module).map_or(&[][..], |m| &m.items);
        let outside = |c: &&String| !own.iter().any(|item| item.name() == c.as_str());
        f.constants.iter().filter(outside).cloned()
    });
    let read = read.collect();
    let mut context = fill::c::context(&pruned, &input.sources);
    context.extend(fill::c::constants(&pruned, &input.program, &read));
    Ok(Planned {
        plan,
        core,
        others,
        facts,
        sample: input.sample,
        context,
    })
}

/// The core type of what a function writes through a pointer.
const UNINIT: &str = "std::mem::MaybeUninit";

/// The rules' `signature` of a chosen function with what it writes
/// through a pointer as `MaybeUninit` (`&mut [T]` to `&mut
/// [MaybeUninit<T>]`, `&mut T` to `&mut MaybeUninit<T>`): the bind hands
/// over the program's memory, which may be uninitialized (`malloc`), and
/// the core can write it but not read what it did not write. None when
/// the text is not the rules' (`mut name: type`, joined by `, `) or the
/// result does not parse.
fn uninit_outputs(signature: &str, params: &[(String, CPass)]) -> Option<String> {
    let open = signature.find('(')?;
    let close = signature.rfind(')')?;
    let inner = signature.get(open + 1..close)?;
    let parts: Vec<&str> = if inner.is_empty() {
        Vec::new()
    } else {
        inner.split(", ").collect()
    };
    if parts.len() != params.len() {
        return None;
    }
    let mut out = Vec::with_capacity(parts.len());
    for (part, (_, pass)) in parts.iter().zip(params) {
        let (pat, ty) = part.split_once(": ")?;
        let ty = match pass {
            CPass::Slice { mutable: true, .. } => {
                let item = ty.strip_prefix("&mut [")?.strip_suffix(']')?;
                format!("&mut [{UNINIT}<{item}>]")
            }
            CPass::Ref { mutable: true, .. } => {
                format!("&mut {UNINIT}<{}>", ty.strip_prefix("&mut ")?)
            }
            _ => ty.to_string(),
        };
        out.push(format!("{pat}: {ty}"));
    }
    let new = format!(
        "{}({}){}",
        &signature[..open],
        out.join(", "),
        &signature[close + 1..]
    );
    syn::parse_str::<syn::ItemFn>(&format!("{new} {{}}")).ok()?;
    Some(new)
}

/// `signature` made `pub`: the bind crate calls a chosen function from
/// outside the core crate, and the rules write a `static` C function's as
/// private (`fn`) or, in a header, crate-wide (`pub(crate) fn`). None for
/// any other start.
fn public(signature: &str) -> Option<String> {
    let rest = ["pub fn ", "pub(crate) fn ", "fn "]
        .iter()
        .find_map(|start| signature.strip_prefix(start))?;
    Some(format!("pub fn {rest}"))
}

/// The run build's sources for `plan`: the rewritten files and the
/// linking code's runtime writing `record`.
pub fn run_sources(
    plan: &CPlan,
    facts: &CFacts,
    sample_sources: &BTreeMap<String, String>,
    mode: Mode,
    record: &str,
) -> Result<BTreeMap<String, String>, Error> {
    let mut files =
        link::linked_sources(plan, facts, sample_sources, mode).map_err(Error::failed)?;
    files.insert(
        LINK_FILE.to_string(),
        link::link_runtime(plan, mode, record).map_err(Error::failed)?,
    );
    Ok(files)
}

/// The files of `plan` the linking code rewrites.
pub fn linked_files(plan: &CPlan) -> Vec<&str> {
    let files: BTreeSet<&str> = plan.functions.iter().map(|f| f.file.as_str()).collect();
    files.into_iter().collect()
}

/// `rustport convert --partial` on a C project: the skeleton core, the
/// bind crate and the linked copy; then, unless `--skeleton-only`, the
/// model writes the core's bodies (stage 5B, [`fill`]). `model`: a test's
/// own backend; `None` is `claude`, or the `--replay` recordings.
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
        facts,
        sample,
        context,
    } = plan_for(&options.project, options.lang, selected, false)?;
    let sample = sample.as_ref();
    if !options.skeleton_only
        && let Some(dir) = &options.replay
    {
        fill::check_replay(dir, &plan.lang, &plan.selected)?;
    }
    prepare_out(&options.out)?;
    let out = &options.out;
    convert::write_crate(&out.join("core"), &core_crate::library_files(&core))?;
    convert::write_crate(
        &out.join("bind"),
        &bind::files(&plan.functions, &plan.structs),
    )?;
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
    // The linked copy, for people to read: `compare --partial` makes and
    // builds it again from the sample's source.
    if let Some(sample) = sample {
        let sources = read_sources(sample, &linked_files(&plan))?;
        let files = run_sources(&plan, &facts, &sources, Mode::Run, COPY_RECORD)?;
        let (_dir, copy) = source_copy(sample, &files, "rustport-ccopy-")?;
        let to = out.join("c");
        crate::fsutil::copy_tree(&copy, &to, crate::fsutil::TREE_LIMITS, &[])
            .map_err(|e| Error::failed(format!("연결된 복사본을 쓰지 못했습니다: {e}")))?;
    }
    say!(
        "부분 변환: 고른 함수 {}개, 함께 옮길 함수 {}개, 정적 라이브러리 1개({})",
        plan.selected.len(),
        others.len(),
        bind::LIBRARY
    );
    for id in &plan.bundle {
        say!("  core  {}", escape_controls(id));
    }
    say!("결과: {}", show_path(out));
    if !options.skeleton_only {
        if fill::c::cuts_headers(&context) {
            say!(
                "헤더가 커서 요청마다 앞부분만 넣습니다(모두 합쳐 32768바이트까지). 함수가 쓰는 #define은 잘린 곳에 있어도 넣습니다"
            );
        }
        return fill::run(
            &fill::Job {
                options,
                isolation,
                lang: "C",
                lang_id: "c",
                fence: "c",
                core: &core,
                // As in the build's own check of a C core
                // (`compare::build`): a C plan has no record structs.
                records: &[],
                selected: &plan.selected,
                bundle: &plan.bundle,
                system: fill::c::system(),
                runtime_intro: fill::c::RUNTIME_INTRO,
                // What the prompts describe only on use
                // (`skeleton::RUNTIME_C_ON_USE`: `sscanf`, `getline`,
                // `strtoll`) is shown when a function of the core calls
                // it: `core_crate::prune` leaves the core only the calls
                // of its own functions (issue #184).
                runtime_outline: crate::fill::prompt::runtime_outline_c(&core),
                boundary: fill::c::boundary(&plan.functions, &plan.structs),
                extra: context,
                // C has no classes.
                classes: Vec::new(),
                speed: fill::SpeedRule::WithinTenPercent,
                check_core: crate::partial::c::compare::check_core,
            },
            model,
        );
    }
    crate::partial::c::compare::build(out, options.target_dir.as_deref(), isolation, true)?;
    say!("cargo check: core와 bind를 확인했습니다");
    if sample.is_some() {
        say!(
            "연결된 복사본({})은 원본 빌드 명령에 {SIGNED_CHAR}를 주고, 뒤에 {LINK_FILE}, 빌드한 {}과 시스템 라이브러리를 더해 빌드합니다(compare --partial이 그렇게 합니다)",
            show_path(&out.join("c")),
            bind::LIBRARY
        );
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::partial::c::Scalar;

    fn slice(mutable: bool) -> (String, CPass) {
        (
            "p".into(),
            CPass::Slice {
                c: Scalar::U8,
                core: Scalar::U8,
                len: 0,
                mutable,
            },
        )
    }

    fn value() -> (String, CPass) {
        (
            "n".into(),
            CPass::Value {
                c: Scalar::U64,
                core: Scalar::Usize,
            },
        )
    }

    #[test]
    fn written_buffers_and_values_become_maybe_uninit() {
        let sig = "pub fn pack_block(mut src: &[u8], mut src_len: usize, mut dst: &mut [u8], mut dst_size: usize) -> usize";
        let params = [slice(false), value(), slice(true), value()];
        assert_eq!(
            uninit_outputs(sig, &params).as_deref(),
            Some(
                "pub fn pack_block(mut src: &[u8], mut src_len: usize, mut dst: &mut [std::mem::MaybeUninit<u8>], mut dst_size: usize) -> usize"
            )
        );
        let sig = "pub fn minmax(mut lo: &mut i32)";
        let lo = (
            "lo".into(),
            CPass::Ref {
                c: Scalar::I32,
                core: Scalar::I32,
                mutable: true,
            },
        );
        assert_eq!(
            uninit_outputs(sig, &[lo]).as_deref(),
            Some("pub fn minmax(mut lo: &mut std::mem::MaybeUninit<i32>)")
        );
        assert_eq!(
            uninit_outputs("pub fn f()", &[]).as_deref(),
            Some("pub fn f()")
        );
        // Not the rules' text: refused, not guessed.
        assert_eq!(uninit_outputs(sig, &[]), None);
        assert_eq!(
            uninit_outputs("pub fn f(mut p: Vec<u8>)", &[slice(true)]),
            None
        );
    }

    #[test]
    fn chosen_functions_are_public_in_the_core() {
        for sig in [
            "fn get_le32(mut at: &[u8], mut at_size: usize) -> u32",
            "pub(crate) fn get_le32(mut at: &[u8], mut at_size: usize) -> u32",
            "pub fn get_le32(mut at: &[u8], mut at_size: usize) -> u32",
        ] {
            assert_eq!(
                public(sig).as_deref(),
                Some("pub fn get_le32(mut at: &[u8], mut at_size: usize) -> u32")
            );
        }
        assert_eq!(public("unsafe fn f()"), None);
    }

    /// Issue #191: an earlier C output kept its `c/` when the folder was
    /// written again, so the linked copy was written through the links
    /// left in it. Every folder a partial conversion writes is removed
    /// first, and a link is removed, not followed.
    #[test]
    fn an_earlier_output_loses_its_linked_copy_before_it_is_written_again() {
        use std::fs;
        use std::os::unix::fs::symlink;
        use std::path::Path;

        let dir = tempfile::tempdir().unwrap();
        let outside = dir.path().join("outside");
        fs::create_dir(&outside).unwrap();
        fs::write(outside.join("victim.c"), "KEEP").unwrap();
        let names = |folder: &Path| {
            let mut names: Vec<String> = fs::read_dir(folder)
                .unwrap()
                .flatten()
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .collect();
            names.sort();
            names
        };
        // Links inside `c/`, then `c` itself as a link.
        for whole in [false, true] {
            let out = dir.path().join(if whole { "whole" } else { "inside" });
            for folder in ["core", "bind", "python", "ts"] {
                fs::create_dir_all(out.join(folder).join("src")).unwrap();
                fs::write(out.join(folder).join("src/old.rs"), "old").unwrap();
            }
            if whole {
                symlink(&outside, out.join("c")).unwrap();
            } else {
                fs::create_dir(out.join("c")).unwrap();
                symlink(outside.join("victim.c"), out.join("c/table.c")).unwrap();
                symlink(&outside, out.join("c/include")).unwrap();
            }
            for name in [PLAN_FILE, SELECTION_FILE, crate::partial::REPORT_FILE] {
                fs::write(out.join(name), "{}\n").unwrap();
            }
            fs::write(out.join("notes.txt"), "mine").unwrap();

            prepare_out(&out).unwrap();

            // Only what no conversion writes is left.
            assert_eq!(names(&out), ["notes.txt"], "whole: {whole}");
            // What the links named is as it was.
            assert_eq!(names(&outside), ["victim.c"], "whole: {whole}");
            assert_eq!(
                fs::read_to_string(outside.join("victim.c")).unwrap(),
                "KEEP"
            );
        }
    }
}
