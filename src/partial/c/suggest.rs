//! `rustport suggest` for C (docs/partial.md "C"): the same judging as
//! Python and TypeScript, the facts from the C frontend's syntax trees
//! ([`crate::partial::c::facts`]), the profile from a copy of the program
//! built with `-finstrument-functions` and run on the sample's cases
//! (confined as the original's cases are). Candidates rank by the safety
//! score of their bundle first: moving C to Rust is for memory safety, and
//! the time only shows that it does not get slower (a function whose
//! boundary costs half its time or more goes last).

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::path::Path;

use serde_json::Value;

use crate::commands;
use crate::convert::{self, Input};
use crate::error::Error;
use crate::exec;
use crate::frontend;
use crate::fsutil::{self, TREE_LIMITS};
use crate::ir::{self, Item, Program};
use crate::lang::Lang;
use crate::partial::SUGGEST_FILE;
use crate::partial::c::c_file;
use crate::partial::c::facts::{
    CFacts, CFunction, DYNAMIC_FUNCTIONS, ERRNO_READERS, ERRNO_SETTING, IO_FUNCTIONS,
    NONDETERMINISTIC_FUNCTIONS,
};
use crate::partial::c::profile::{self, PROF_FILE};
use crate::partial::c::shape::{self, Boundary, Reader};
use crate::partial::records::Records;
use crate::partial::suggest::{
    self, Analysis, BoundaryCost, Judged, Measured, Profile, Reason, Safety, SuggestOptions,
    finish, progress, record_name,
};
use crate::sample::Sample;
use crate::sandbox::Isolation;
use crate::skeleton::{self, Skeleton, SlotKind};
use crate::text::{escape_controls, show_path};

/// One call from C into the bind library and back: the checks of its
/// pointers and lengths and `catch_unwind` (measured on blockpack: about
/// 0.02µs). C passes pointers, so no value is copied.
pub const C_BOUNDARY_SECONDS: f64 = 0.02e-6;

/// Version of a C `rustport-suggest.json`.
pub const C_SCHEMA_VERSION: u32 = 1;

/// Reads a C project for `suggest` and `convert --partial`: the input, the
/// facts and the skeleton of the whole program.
pub fn read_c(
    project: &Path,
    lang: Option<Lang>,
    stdout_is_json: bool,
) -> Result<(Input, CFacts, Skeleton), Error> {
    let (input, facts) = convert::read_input_c_partial(project, lang, stdout_is_json)?;
    let skeleton = skeleton::generate(&input.program, &input.package);
    Ok((input, facts, skeleton))
}

/// What a function's boundary is: the rules' signature, the core module
/// it is in and the shapes; or why it has none.
pub type Found = Result<(String, String, Boundary), String>;

/// The boundary of each function the rules gave a slot, by id.
pub fn boundaries(
    program: &Program,
    skeleton: &Skeleton,
    facts: &CFacts,
) -> BTreeMap<String, Found> {
    let rendered = skeleton.render_alone().files;
    let structs = shape::core_structs(&rendered);
    let reader = Reader {
        program,
        core_structs: &structs,
    };
    let mut functions: BTreeMap<(&str, &str), &ir::Function> = BTreeMap::new();
    for module in &program.modules {
        for item in &module.items {
            if let Item::Function(f) = item {
                functions.insert((module.file.as_str(), f.name.as_str()), f);
            }
        }
    }
    let by_id: BTreeMap<&str, &CFunction> =
        facts.functions.iter().map(|f| (f.id.as_str(), f)).collect();
    let mut out = BTreeMap::new();
    for slot in &skeleton.slots {
        if slot.kind != SlotKind::Function || slot.owner.is_some() {
            continue;
        }
        let id = format!("{}:{}", slot.ts_file, slot.ts_name);
        let found = match (
            &slot.signature,
            functions.get(&(slot.ts_file.as_str(), slot.ts_name.as_str())),
            by_id.get(id.as_str()),
        ) {
            (None, _, _) => Err(format!(
                "규칙이 시그니처를 정하지 못했습니다: {}",
                slot.unmapped.as_deref().unwrap_or("타입이 없습니다")
            )),
            (Some(_), None, _) | (Some(_), _, None) => {
                Err("프로그램에서 이 함수의 정의를 찾지 못했습니다".to_string())
            }
            (Some(signature), Some(function), Some(facts)) => reader
                .boundary(
                    function,
                    &facts.params,
                    &facts.returns,
                    signature,
                    &slot.module,
                )
                .map(|b| (signature.clone(), slot.module.clone(), b))
                .map_err(|why| format!("경계를 넘을 수 없는 타입입니다: {why}")),
        };
        out.insert(id, found);
    }
    out
}

/// Names of `list` among `used`, shown.
fn named(list: &[&str], used: &BTreeSet<String>) -> Vec<String> {
    used.iter()
        .filter(|u| list.contains(&u.as_str()))
        .map(|u| escape_controls(u))
        .collect()
}

/// The reasons of one function that are its own. `reads_errno`: a
/// function of the project that reads `errno`, if any.
fn own_reasons(
    f: &CFunction,
    entry: bool,
    unsupported: &[(u32, String)],
    boundary: Option<&Found>,
    reads_errno: Option<&str>,
) -> Vec<Reason> {
    let mut reasons = Vec::new();
    if entry {
        reasons.push(Reason::new(
            "io",
            "프로그램의 진입점(main)입니다. 인자와 종료 코드를 다루는 바깥층이라 옮기지 않습니다",
        ));
    }
    let io = named(IO_FUNCTIONS, &f.std_calls);
    if f.file_type || !io.is_empty() {
        let mut what = io;
        if f.file_type {
            what.insert(0, "FILE".to_string());
        }
        reasons.push(Reason::new(
            "io",
            format!(
                "입출력, 프로세스, errno를 다룹니다({}). core는 원본 프로세스 안에서 돌므로 파일·표준 스트림·종료를 쓰지 않습니다",
                what.join(", ")
            ),
        ));
    }
    let sets_errno = named(ERRNO_SETTING, &f.std_calls);
    if let Some(reader) = reads_errno
        && !sets_errno.is_empty()
    {
        reasons.push(Reason::new(
            "io",
            format!(
                "errno를 바꾸는 C 라이브러리 함수를 부릅니다({}). 프로그램이 errno를 읽으므로({}) 원본과 같아야 하는데, core는 C 프로그램의 errno를 바꿀 수 없습니다",
                sets_errno.join(", "),
                escape_controls(reader)
            ),
        ));
    }
    let inout: Vec<String> = f
        .params
        .iter()
        .filter(|p| p.writable && p.reads_through)
        .map(|p| escape_controls(&p.name))
        .collect();
    if !inout.is_empty() {
        reasons.push(Reason::new(
            "inout",
            format!(
                "쓰는 포인터를 통해 읽습니다({}: 값 읽기, 복합 대입, ++·--, 쓰기만 한다고 알려지지 않은 라이브러리 함수에 넘기기). core는 쓰는 버퍼를 MaybeUninit으로 받아 호출한 쪽이 넣어 둔 값을 읽을 수 없습니다",
                inout.join(", ")
            ),
        ));
    }
    let nondet = named(NONDETERMINISTIC_FUNCTIONS, &f.std_calls);
    if !nondet.is_empty() {
        reasons.push(Reason::new(
            "nondeterministic",
            format!(
                "실행마다 결과가 달라지는 함수를 부릅니다(시각, 난수, 로캘): {}",
                nondet.join(", ")
            ),
        ));
    }
    let dynamic = named(DYNAMIC_FUNCTIONS, &f.std_calls);
    if !dynamic.is_empty() {
        reasons.push(Reason::new(
            "dynamic",
            format!(
                "비지역 점프, 시그널, 동적 로딩을 씁니다: {}",
                dynamic.join(", ")
            ),
        ));
    }
    let mut state: Vec<String> = f
        .globals
        .iter()
        .filter(|(name, _)| !matches!(name.as_str(), "stdin" | "stdout" | "stderr"))
        .map(|(name, kind)| {
            if kind == "system" {
                format!("{} (시스템)", escape_controls(name))
            } else {
                escape_controls(name)
            }
        })
        .collect();
    state.extend(
        f.statics
            .iter()
            .map(|s| format!("{} (static 지역)", escape_controls(s))),
    );
    if !state.is_empty() {
        reasons.push(Reason::new(
            "state",
            format!(
                "바뀔 수 있는 전역·static 상태를 읽거나 씁니다: {}. Rust 쪽 사본과 원본의 상태가 갈라집니다",
                state.join(", ")
            ),
        ));
    }
    if f.variadic {
        reasons.push(Reason::new(
            "variadic",
            "가변 인자 함수입니다(경계를 넘을 수 없습니다)",
        ));
    }
    if f.is_inline && f.storage.as_deref() != Some("static") {
        reasons.push(Reason::new(
            "inline",
            "static이 아닌 inline 정의입니다(다른 번역 단위의 외부 정의와 함께 바꿀 수 없습니다)",
        ));
    }
    if f.span.is_none() || f.name_at.is_none() {
        reasons.push(Reason::new(
            "macro",
            "매크로가 쓴 정의입니다(연결 코드가 원본 정의를 고칠 수 없습니다)",
        ));
    }
    // A header without a `.c` beside it is its own module, and still not
    // a file the linking code can rewrite.
    if f.file != f.module || !c_file(&f.file) {
        reasons.push(Reason::new(
            "header",
            format!(
                "헤더({})에 있는 정의입니다. 그 헤더를 포함하는 번역 단위마다 정의가 생겨 연결 코드가 하나로 바꿀 수 없습니다",
                escape_controls(&f.file)
            ),
        ));
    }
    let inside: Vec<String> = unsupported
        .iter()
        .filter(|(line, _)| (f.line..=f.end_line).contains(line))
        .map(|(line, what)| format!("{}행 {}", line, escape_controls(what)))
        .collect();
    if !inside.is_empty() {
        reasons.push(Reason::new(
            "unsupported",
            format!("변환 범위 밖의 구문이 있습니다: {}", inside.join(", ")),
        ));
    }
    match boundary {
        Some(Ok(_)) => {}
        Some(Err(why)) => reasons.push(Reason::new("boundary", escape_controls(why))),
        None => reasons.push(Reason::new(
            "boundary",
            "규칙이 이 함수의 자리를 만들지 않았습니다",
        )),
    }
    reasons
}

/// The profile's key of a function: its id.
fn key(f: &CFunction) -> (String, u32) {
    (f.id.clone(), 0)
}

/// Judges every function definition of the project.
pub fn analyze(
    program: &Program,
    facts: &CFacts,
    skeleton: &Skeleton,
    measured: Option<Measured>,
) -> Analysis {
    let boundaries = boundaries(program, skeleton, facts);
    let mut unsupported: BTreeMap<&str, Vec<(u32, String)>> = BTreeMap::new();
    for u in &program.unsupported {
        unsupported
            .entry(u.file.as_str())
            .or_default()
            .push((u.line, u.construct.clone()));
    }
    let index: BTreeMap<&str, usize> = facts
        .functions
        .iter()
        .enumerate()
        .map(|(i, f)| (f.id.as_str(), i))
        .collect();
    let callees: Vec<Vec<usize>> = facts
        .functions
        .iter()
        .map(|f| {
            f.calls
                .iter()
                .filter_map(|c| index.get(c.as_str()).copied())
                .collect()
        })
        .collect();
    // What reads `errno`, for the reason's text: a function naming it or
    // one that prints it, else a `%m` format (in a function, then outside).
    let reads_errno: Option<String> = facts
        .functions
        .iter()
        .find(|f| {
            f.std_calls
                .iter()
                .any(|c| ERRNO_READERS.contains(&c.as_str()))
        })
        .map(|f| f.id.clone())
        .or_else(|| {
            let function = facts.functions.iter().find(|f| f.errno_format);
            let place = function
                .map(|f| &f.id)
                .or_else(|| facts.errno_formats.iter().next())?;
            Some(format!("{place}의 문자열 리터럴에 있는 %m"))
        });
    let mut judged = Vec::with_capacity(facts.functions.len());
    for f in &facts.functions {
        let entry = f.name == "main" && program.entry.as_deref() == Some(f.module.as_str());
        let reasons = own_reasons(
            f,
            entry,
            unsupported.get(f.file.as_str()).map_or(&[], Vec::as_slice),
            boundaries.get(&f.id),
            reads_errno.as_deref(),
        );
        judged.push(Judged {
            id: f.id.clone(),
            file: f.file.clone(),
            name: f.name.clone(),
            line: f.line,
            lines: f.lines,
            reasons,
            bundle: Vec::new(),
            bundle_size: 0,
            bundle_complete: true,
            bundle_lines: u64::from(f.lines),
            signature: boundaries
                .get(&f.id)
                .and_then(|b| b.as_ref().ok())
                .map(|(s, _, _)| s.clone()),
            profile: None,
            score_s: None,
            cpu_share: None,
            per_call_us: None,
            boundary_s: None,
            costly: false,
            rank: None,
            loop_depth: f.loop_depth,
            safety: Some(Safety {
                points: f.safety.points(),
                counts: f.safety,
                own: f.safety,
            }),
        });
    }
    let keys: Vec<(String, u32)> = facts.functions.iter().map(key).collect();
    finish(
        judged,
        &callees,
        &keys,
        measured,
        BoundaryCost {
            call_seconds: C_BOUNDARY_SECONDS,
            value_seconds: 0.0,
            field_seconds: 0.0,
            unit_seconds: 0.0,
        },
        Records::default(),
    )
}

/// The C compiler a build command runs: `cc`, `gcc`, `clang`, or one of
/// them with a version (`clang-18`), by path or name; None for anything
/// else (`make`, a script).
pub fn compiler(build: &[String]) -> Option<&str> {
    let first = build.first()?;
    let name = Path::new(first).file_name()?.to_str()?;
    let base = name
        .rsplit_once('-')
        .filter(|(_, v)| !v.is_empty() && v.chars().all(|c| c.is_ascii_digit() || c == '.'))
        .map_or(name, |(b, _)| b);
    let compiles_only = build
        .iter()
        .any(|a| matches!(a.as_str(), "-c" | "-E" | "-S" | "-M" | "-MM"));
    (matches!(base, "cc" | "gcc" | "clang") && !compiles_only).then_some(name)
}

/// Why a C sample cannot be built with rustport's files added.
pub fn build_refused(sample: &Sample) -> Option<String> {
    match &sample.build {
        None => Some("[original] build가 없습니다".to_string()),
        Some(build) if compiler(build).is_none() => Some(
            "[original] build가 C 컴파일러(cc, gcc, clang) 한 번이 아닙니다. 부분 변환은 그 명령 뒤에 파일과 옵션을 더해 빌드합니다".to_string(),
        ),
        Some(build) if !build.iter().any(|a| a.contains("{bin}")) => Some(
            "[original] build가 {bin}에 실행 파일을 만들지 않습니다".to_string(),
        ),
        Some(_) => None,
    }
}

/// A copy of the sample's `src/` in a new temporary folder, `files`
/// written over it (relative paths the facts gave).
pub fn source_copy(
    sample: &Sample,
    files: &BTreeMap<String, String>,
    prefix: &str,
) -> Result<(tempfile::TempDir, std::path::PathBuf), Error> {
    let src = frontend::source_folder(&sample.src_dir())?;
    let dir = fsutil::temp_dir(prefix)
        .map_err(|e| Error::failed(format!("임시 폴더를 만들지 못했습니다: {e}")))?;
    let copy = dir.path().join("src");
    fsutil::copy_tree(&src, &copy, TREE_LIMITS, &[])
        .map_err(|e| Error::failed(format!("원본 소스를 복사하지 못했습니다: {e}")))?;
    for (rel, text) in files {
        let safe = !rel.is_empty()
            && !rel.starts_with('/')
            && rel
                .split('/')
                .all(|p| !p.is_empty() && p != "." && p != "..");
        if !safe {
            return Err(Error::failed(format!(
                "복사본에 쓸 수 없는 경로입니다: {}",
                escape_controls(rel)
            )));
        }
        std::fs::write(copy.join(rel), text).map_err(|e| {
            Error::failed(format!(
                "복사본에 쓰지 못했습니다: {}: {e}",
                escape_controls(rel)
            ))
        })?;
    }
    let copy = copy
        .canonicalize()
        .map_err(|e| Error::failed(format!("복사본을 열지 못했습니다: {e}")))?;
    Ok((dir, copy))
}

/// The largest source file the linking code and the profile rewrite.
const MAX_SOURCE_BYTES: u64 = 16 * 1024 * 1024;

/// The texts of `files` (relative to the sample's `src/`).
pub fn read_sources(sample: &Sample, files: &[&str]) -> Result<BTreeMap<String, String>, Error> {
    let src = frontend::source_folder(&sample.src_dir())?;
    let mut out = BTreeMap::new();
    for file in files {
        let bytes = fsutil::read_capped_below(&src, file, MAX_SOURCE_BYTES).map_err(|e| {
            Error::failed(format!(
                "소스 파일을 읽지 못했습니다: {}: {e}",
                escape_controls(file)
            ))
        })?;
        let text = String::from_utf8(bytes).map_err(|_| {
            Error::failed(format!(
                "소스 파일이 UTF-8이 아닙니다: {}",
                escape_controls(file)
            ))
        })?;
        out.insert((*file).to_string(), text);
    }
    Ok(out)
}

/// Adds one case's profile record to `measured`.
fn add_profile(measured: &mut Measured, value: &Value, known: &BTreeSet<&str>) -> Option<()> {
    let wall = value["wall_ns"].as_u64()?;
    let mut by_id: BTreeMap<String, (u64, u64)> = BTreeMap::new();
    for f in value["functions"].as_array()? {
        let id = f["id"].as_str()?;
        if !known.contains(id) {
            continue;
        }
        let entry = by_id.entry(id.to_string()).or_default();
        entry.0 = entry.0.saturating_add(f["calls"].as_u64()?);
        entry.1 = entry.1.saturating_add(f["total_ns"].as_u64()?);
    }
    for (id, (calls, ns)) in by_id {
        let p: &mut Profile = measured.profile.entry((id, 0)).or_default();
        p.calls = p.calls.saturating_add(calls);
        // Only the time with callees is measured; a function's own time
        // is shown as that total.
        p.total_s += ns as f64 / 1e9;
        p.own_s = p.total_s;
    }
    measured.wall_s += wall as f64 / 1e9;
    Some(())
}

/// Builds the profile copy (`-finstrument-functions`, a registration per
/// unit) confined as the original's build, and runs every case on it.
pub fn measure(sample: &Sample, facts: &CFacts, isolation: Isolation) -> Result<Measured, Error> {
    let mut measured = Measured::default();
    if let Some(why) = build_refused(sample) {
        measured.missing.push(format!("프로파일 빌드: {why}"));
        return Ok(measured);
    }
    let files: Vec<&str> = facts.units.iter().map(|u| u.file.as_str()).collect();
    let sources = read_sources(sample, &files)?;
    let record = record_name("cprof");
    let mut files = profile::profile_sources(facts, &sources);
    files.insert(
        PROF_FILE.to_string(),
        profile::prof_runtime(&record).map_err(Error::failed)?,
    );
    let (_dir, copy) = source_copy(sample, &files, "rustport-cprof-")?;
    let extra: Vec<OsString> = vec![copy.join(PROF_FILE).into(), "-finstrument-functions".into()];
    let built = match commands::build_original(sample, isolation, &copy, &extra) {
        Ok(built) => built,
        Err(e) => {
            measured
                .missing
                .push(format!("프로파일 빌드에 실패했습니다: {e}"));
            return Ok(measured);
        }
    };
    let known: BTreeSet<&str> = facts.functions.iter().map(|f| f.id.as_str()).collect();
    for case in &sample.cases {
        match exec::run_case(&built.argv, case, &built.jail) {
            Ok((observed, _)) => {
                let added = observed
                    .files
                    .get(&record)
                    .and_then(|bytes| serde_json::from_slice::<Value>(bytes).ok())
                    .and_then(|v| add_profile(&mut measured, &v, &known));
                if added.is_some() {
                    measured.cases += 1;
                } else {
                    measured
                        .missing
                        .push(format!("{} (profile): 기록이 없습니다", case.name));
                }
            }
            Err(e) => measured
                .missing
                .push(format!("{} (profile): {e}", case.name)),
        }
    }
    Ok(measured)
}

/// `rustport suggest` on a C project.
pub fn suggest(options: &SuggestOptions) -> Result<bool, Error> {
    let isolation = convert::isolation()?;
    let (input, facts, skeleton) = read_c(&options.project, options.lang, options.json)?;
    let measured = match &input.sample {
        Some(sample) => {
            let measured = measure(sample, &facts, isolation)?;
            for why in &measured.missing {
                progress(
                    options.json,
                    &format!("  프로파일 없음  {}", escape_controls(why)),
                );
            }
            Some(measured)
        }
        None => None,
    };
    let analysis = analyze(&input.program, &facts, &skeleton, measured);
    let json = report_json(&analysis);
    let text = serde_json::to_string_pretty(&json)
        .map_err(|e| Error::failed(format!("JSON을 만들지 못했습니다: {e}")))?;
    let out = options
        .out
        .clone()
        .unwrap_or_else(|| std::path::PathBuf::from(SUGGEST_FILE));
    std::fs::write(&out, format!("{text}\n"))
        .map_err(|e| Error::failed(format!("파일을 쓰지 못했습니다: {}: {e}", show_path(&out))))?;
    if options.json {
        say!("{text}");
    } else {
        say!(
            "C 후보는 안전 점수(포인터 산술, 포인터 경유 읽기·쓰기, 버퍼 복사, 메모리 관리) 순입니다. 시간은 느려지지 않는지만 봅니다"
        );
        suggest::print_table(&analysis, C_BOUNDARY_SECONDS * 1e6);
        for j in analysis.judged.iter().filter(|j| j.reasons.is_empty()) {
            if let Some(s) = j.safety {
                say!(
                    "  안전 점수 {}  {}: 포인터 산술 {}, 포인터 경유 {}, 버퍼 복사 {}, 메모리 관리 {}",
                    s.points,
                    escape_controls(&j.id),
                    s.counts.pointer_arith,
                    s.counts.pointer_access,
                    s.counts.buffer_copies,
                    s.counts.memory
                );
            }
        }
        say!("결과 파일: {}", show_path(&out));
    }
    Ok(true)
}

/// `rustport-suggest.json` for C.
pub fn report_json(analysis: &Analysis) -> Value {
    let (candidates, excluded): (Vec<&Judged>, Vec<&Judged>) =
        analysis.judged.iter().partition(|j| j.reasons.is_empty());
    serde_json::json!({
        "schema_version": C_SCHEMA_VERSION,
        "lang": "c",
        "order": "safety",
        "boundary_cost_us": C_BOUNDARY_SECONDS * 1e6,
        "profiled_cases": analysis.measured.as_ref().map(|m| m.cases),
        "unprofiled": analysis.measured.as_ref().map(|m| &m.missing),
        "wall_s": analysis.measured.as_ref().map(|m| m.wall_s),
        "candidates": candidates,
        "excluded": excluded,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compilers_are_cc_gcc_clang_with_a_version() {
        let s = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(compiler(&s(&["cc", "-o", "{bin}", "a.c"])), Some("cc"));
        assert_eq!(
            compiler(&s(&["/usr/bin/clang-18", "a.c"])),
            Some("clang-18")
        );
        assert_eq!(compiler(&s(&["gcc-13", "a.c"])), Some("gcc-13"));
        assert_eq!(compiler(&s(&["make"])), None);
        assert_eq!(compiler(&s(&["cc", "-c", "a.c"])), None);
        assert_eq!(compiler(&s(&["sh", "build.sh"])), None);
        assert_eq!(compiler(&s(&["clang-format"])), None);
    }

    #[test]
    fn profiles_sum_by_id_and_skip_unknown_ids() {
        let mut m = Measured::default();
        let known = BTreeSet::from(["a.c:f"]);
        let v = serde_json::json!({
            "wall_ns": 2_000_000_000u64,
            "functions": [
                {"id": "a.c:f", "calls": 3, "total_ns": 500_000_000u64},
                {"id": "a.c:f", "calls": 1, "total_ns": 250_000_000u64},
                {"id": "x.c:g", "calls": 9, "total_ns": 1},
            ]
        });
        add_profile(&mut m, &v, &known).unwrap();
        let p = m.profile[&("a.c:f".to_string(), 0)];
        assert_eq!(p.calls, 4);
        assert!((p.total_s - 0.75).abs() < 1e-9);
        assert!((m.wall_s - 2.0).abs() < 1e-9);
        assert_eq!(m.profile.len(), 1);
    }
}
