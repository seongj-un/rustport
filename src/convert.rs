//! `rustport convert`: TypeScript, Python or C project to Rust crate
//! (`docs/convert.md`, `docs/convert-python.md`, `docs/convert-c.md`; C
//! up to `--skeleton-only` so far).
//!
//! 1. The frontend reads `<project>/src` into the intermediate
//!    representation (decision 8: the language from `sample.toml` and the
//!    `src/` folder are the only inputs; `reference-rust/` is never read).
//! 2. The rules write the skeleton ([`crate::skeleton`]).
//! 3. The model fills the functions ([`crate::fill`]), module by module.
//! 4. The verify loop ([`crate::verify`]) builds the crate confined, sends
//!    compile errors back per function and, for a sample, runs its cases
//!    with the compare engine and sends the differences back.
//! 5. The report: `rustport-report.json` in the output crate and a summary
//!    on stdout.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use crate::commands::{self, BuildOptions, Trust};
use crate::error::Error;
use crate::frontend::{self, Observations};
use crate::frontend_c;
use crate::fsutil;
use crate::ir::{self, Program};
use crate::lang::{self, Lang};
use crate::sample::{self, Sample};
use crate::sandbox::{self, Isolation};
use crate::skeleton::{self, Skeleton, names};
use crate::text::{escape_controls, show_path};

/// The report file in the output crate. Its presence also marks a folder
/// rustport may overwrite.
pub const REPORT_FILE: &str = "rustport-report.json";
/// Largest source file read for prompts.
const MAX_SOURCE_BYTES: u64 = 1024 * 1024;

/// Model used when `--model` is not given (decision 5).
pub const DEFAULT_MODEL: &str = "sonnet";

/// `rustport convert` options.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConvertOptions {
    pub project: PathBuf,
    pub out: PathBuf,
    pub lang: Option<Lang>,
    pub model: String,
    /// `--record-llm`: keep every request and answer here.
    pub record_llm: Option<PathBuf>,
    /// `--replay`: answer from these recordings instead of `claude`.
    pub replay: Option<PathBuf>,
    pub target_dir: Option<PathBuf>,
    /// `--skeleton-only`: write the skeleton and `cargo check` it.
    pub skeleton_only: bool,
}

/// What convert reads: the program, the sources by relative path, the
/// sample when the project is one, the package name, and for a Python
/// sample the types its cases showed.
pub struct Input {
    pub program: Program,
    pub sources: BTreeMap<String, String>,
    pub sample: Option<Sample>,
    pub package: String,
    pub observed: Option<Observations>,
}

/// Reads the project: the language, `<project>/src` through the frontend,
/// and the sample definition (cases) when there is a `sample.toml`. A
/// Python sample's cases run once first with the type observer
/// ([`frontend::observe_py`]), confined.
pub fn read_input(project: &Path, lang: Option<Lang>) -> Result<Input, Error> {
    read_input_with(project, lang, false)
}

/// [`read_input`], with the progress lines on stderr when `stdout_is_json`
/// (a command whose stdout is one JSON document).
pub fn read_input_with(
    project: &Path,
    lang: Option<Lang>,
    stdout_is_json: bool,
) -> Result<Input, Error> {
    read_input_inner(project, lang, stdout_is_json, None, false)
}

/// [`read_input_with`] for a C project's partial conversion: the input
/// (without c2rust's translations) and the facts `suggest` reads, from one
/// clang run per file.
pub fn read_input_c_partial(
    project: &Path,
    lang: Option<Lang>,
    stdout_is_json: bool,
) -> Result<(Input, crate::partial::c::facts::CFacts), Error> {
    let mut facts = None;
    let input = read_input_inner(project, lang, stdout_is_json, Some(&mut facts), false)?;
    match facts {
        Some(facts) => Ok((input, facts)),
        None => Err(Error::usage(format!(
            "C 프로젝트가 아닙니다: {}",
            input.program.lang
        ))),
    }
}

/// `for_bodies`: the model is to write the bodies, which it cannot for every
/// language yet.
fn read_input_inner(
    project: &Path,
    lang: Option<Lang>,
    stdout_is_json: bool,
    c_facts: Option<&mut Option<crate::partial::c::facts::CFacts>>,
    for_bodies: bool,
) -> Result<Input, Error> {
    let progress = |line: String| {
        if stdout_is_json {
            note!("{line}");
        } else {
            say!("{line}");
        }
    };
    if !project.is_dir() {
        return Err(Error::usage(format!(
            "변환할 프로젝트 폴더가 없습니다: {}",
            show_path(project)
        )));
    }
    let sample = if project.join("sample.toml").is_file() {
        Some(sample::load(project)?)
    } else {
        None
    };
    let lang = match (lang, &sample) {
        (Some(lang), _) => lang,
        (None, Some(sample)) => sample.lang,
        (None, None) => lang::detect(project)?,
    };
    let src = project.join("src");
    // `src` itself must be a real folder: a link would make the frontends
    // read (and the confined run be allowed to read) the folder it names,
    // and the sources go into prompts and recordings.
    frontend::source_folder(&src)?;
    /// The entry file of `[original] run` (`python3 -B {src}/main.py` gives
    /// `main.py`): the first argument under `{src}/` ending in `.py`.
    fn python_entry(run: &[String]) -> Option<String> {
        script(run).filter(|f| f.ends_with(".py"))
    }
    /// The first argument under `{src}/`.
    fn script(run: &[String]) -> Option<String> {
        run.iter()
            .find_map(|a| a.strip_prefix("{src}/"))
            .map(str::to_string)
    }
    let mut observed = None;
    let program = match lang {
        Lang::Python => {
            if let Some(sample) = &sample {
                let found = frontend::observe_py(sample, isolation()?)?;
                progress(format!(
                    "타입 관찰: 케이스 {}개 중 {}개 기록(python {})",
                    sample.cases.len(),
                    found.cases,
                    found.python.as_deref().unwrap_or("?")
                ));
                for why in &found.missing {
                    progress(format!("  기록 없음  {why}"));
                }
                observed = Some(found);
            }
            let entry = sample.as_ref().and_then(|s| python_entry(&s.run));
            let mut program = frontend::extract_py_from(&src, observed.as_ref(), entry.as_deref())?;
            modules_beside_src(project, &mut program);
            program.entry = entry;
            program.python = observed.as_ref().and_then(|o| o.python.clone());
            program
        }
        Lang::C => {
            let build = sample.as_ref().and_then(|s| s.build.as_deref());
            match c_facts {
                Some(slot) => {
                    let (program, facts) = frontend_c::extract_c_partial(&src, build)?;
                    *slot = Some(facts);
                    program
                }
                None => {
                    let program = frontend_c::extract_c(&src, build)?;
                    unread_declarations(&program)?;
                    program
                }
            }
        }
        Lang::Ts => {
            let mut program = frontend::extract_ts(&src)?;
            unresolved_imports(&program)?;
            program.entry = sample.as_ref().and_then(|s| script(&s.run));
            program
        }
        Lang::Go => crate::frontend_go::extract_go(&src)?,
        // Issue #344: the rules are here, the model's part is not yet.
        Lang::Java if for_bodies => {
            return Err(Error::usage(format!(
                "Java는 아직 뼈대까지만 변환합니다. 함수의 본문을 모델이 채우는 변환은 준비 중이니 --skeleton-only를 주세요(docs/convert-java.md): {}",
                show_path(project)
            )));
        }
        Lang::Java => crate::frontend_jvm::extract_java(&src)?,
        // Issue #345: the same for Kotlin.
        Lang::Kotlin => {
            return Err(Error::usage(format!(
                "Kotlin 변환은 아직 지원하지 않습니다. Kotlin 샘플은 record와 compare만 됩니다: {}",
                show_path(project)
            )));
        }
    };
    // An empty crate would build and be called done (issue #145).
    if program.modules.is_empty() {
        return Err(Error::usage(no_modules(&src, lang, &program)));
    }
    let mut sources = BTreeMap::new();
    for module in &program.modules {
        let path = src.join(&module.file);
        // Not through links: the frontend refuses them, and a source read
        // here goes into prompts and recordings.
        let bytes =
            fsutil::read_capped_below(&src, &module.file, MAX_SOURCE_BYTES).map_err(|e| {
                Error::failed(format!(
                    "소스 파일을 읽지 못했습니다: {}: {e}",
                    show_path(&path)
                ))
            })?;
        sources.insert(
            module.file.clone(),
            String::from_utf8_lossy(&bytes).into_owned(),
        );
        // C: the module's own header (`table.h` of `table.c`), where its
        // structs' fields and its prototypes are, for the prompt.
        if lang == Lang::C
            && let Some(stem) = module.file.strip_suffix(".c")
        {
            let header = format!("{stem}.h");
            let regular =
                std::fs::symlink_metadata(src.join(&header)).is_ok_and(|m| m.file_type().is_file());
            if regular && !sources.contains_key(&header) {
                let bytes =
                    fsutil::read_capped_below(&src, &header, MAX_SOURCE_BYTES).map_err(|e| {
                        Error::failed(format!(
                            "소스 파일을 읽지 못했습니다: {}: {e}",
                            show_path(&src.join(&header))
                        ))
                    })?;
                sources.insert(header, String::from_utf8_lossy(&bytes).into_owned());
            }
        }
        // C: every project file the module includes, directly or not, as
        // the frontend resolved it inside `src` (issue #37: `common.h` of
        // `#define`s and prototypes is no module, so nothing above reads
        // it).
        for file in &module.includes {
            if sources.contains_key(file) {
                continue;
            }
            let bytes = fsutil::read_capped_below(&src, file, MAX_SOURCE_BYTES).map_err(|e| {
                Error::failed(format!(
                    "소스 파일을 읽지 못했습니다: {}: {e}",
                    show_path(&src.join(file))
                ))
            })?;
            sources.insert(file.clone(), String::from_utf8_lossy(&bytes).into_owned());
        }
    }
    let package = match &sample {
        Some(sample) => sample.rust_bin.clone(),
        None => {
            let name = project
                .canonicalize()
                .ok()
                .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
                .unwrap_or_default();
            let name = names::snake_plain(&name);
            if names::is_plain_ident(&name) {
                name
            } else {
                "converted".to_string()
            }
        }
    };
    Ok(Input {
        program,
        sources,
        sample,
        package,
        observed,
    })
}

/// Makes `out` ready: a new or empty folder, or an earlier output of
/// `convert` (it has [`REPORT_FILE`]), whose `Cargo.toml`, `src/` and report
/// are removed. Any other folder is refused.
pub fn prepare_out(out: &Path) -> Result<(), Error> {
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
    let empty = fs::read_dir(out).map_err(fail)?.next().is_none();
    if empty {
        return Ok(());
    }
    if !out.join(REPORT_FILE).is_file() {
        return Err(Error::usage(format!(
            "--out 폴더가 비어 있지 않고 이전 변환 결과({REPORT_FILE})도 아닙니다. 새 경로나 빈 폴더를 주세요: {}",
            show_path(out)
        )));
    }
    for name in [
        "Cargo.toml",
        "Cargo.lock",
        REPORT_FILE,
        "rustport-report.txt",
    ] {
        match fs::remove_file(out.join(name)) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(fail(e)),
        }
    }
    match fs::remove_dir_all(out.join("src")) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(fail(e)),
    }
}

/// What the frontend took for a package and lies beside `src` is a module
/// of the project (issue #271): `from src.shop import total`, or `utils/`
/// next to `src/`. The reason to stop names the folder then.
fn modules_beside_src(project: &Path, program: &mut ir::Program) {
    for used in &mut program.outside_uses {
        let top = used.name.split('.').next().unwrap_or_default();
        if used.kind == ir::OutsideKind::Package
            && (project.join(top).is_dir() || project.join(format!("{top}.py")).is_file())
        {
            used.kind = ir::OutsideKind::ProjectModule;
        }
    }
}

/// The construct the TypeScript frontend marks a relative import with when
/// no source file answers it (`./lib/math` with neither `lib/math.ts`,
/// `lib/math/index.ts` nor, for `.js`, the `.ts` beside it).
const UNRESOLVED_IMPORT: &str = "import of a file that is not a .ts source";

/// The same for a relative import that leaves the source folder.
const IMPORT_FROM_OUTSIDE: &str = "import from outside the source folder";

/// One line for a construct outside the range, whatever the file name and
/// the source line in it hold (issue #136).
pub(crate) fn listed_line(u: &ir::Unsupported) -> String {
    escape_controls(&format!(
        "{}:{}: {}: {}",
        u.file, u.line, u.construct, u.excerpt
    ))
}

/// Why a source folder gives no program: it has no file of the language,
/// and what the frontend found and does not read instead (`a.tsx`).
fn no_modules(src: &Path, lang: Lang, program: &ir::Program) -> String {
    let files = match lang {
        Lang::Python => ".py",
        Lang::Ts => ".ts",
        Lang::C => ".c",
        Lang::Go => ".go",
        Lang::Java => ".java",
        Lang::Kotlin => ".kt",
    };
    let mut text = format!(
        "변환할 소스가 없습니다: {}에서 읽은 {files} 파일이 0개입니다",
        show_path(src)
    );
    if let Some(first) = program.unsupported.first() {
        text.push_str(&format!(
            "(읽지 않은 것 {}개, 처음은 {})",
            program.unsupported.len(),
            escape_controls(&first.file)
        ));
    }
    text
}

/// A usage error when a project import names no source file (issue #24):
/// the skeleton could not say which module the names come from, so the
/// conversion stops before writing anything, naming each import.
fn unresolved_imports(program: &ir::Program) -> Result<(), Error> {
    let mut found: Vec<String> = program
        .unsupported
        .iter()
        .filter(|u| [UNRESOLVED_IMPORT, IMPORT_FROM_OUTSIDE].contains(&u.construct.as_str()))
        .map(|u| escape_controls(&format!("{}:{}: {}", u.file, u.line, u.excerpt.trim())))
        .collect();
    for module in &program.modules {
        for import in &module.imports {
            if let Some(file) = &import.file
                && program.module(file).is_none()
            {
                found.push(escape_controls(&format!(
                    "{}: '{}' ({file})",
                    module.file, import.from
                )));
            }
        }
    }
    if found.is_empty() {
        return Ok(());
    }
    Err(Error::usage(format!(
        "import한 파일을 소스 폴더에서 찾지 못했습니다(쓴 경로, .ts, /index.ts, .js 자리의 .ts 순으로 찾습니다): {}",
        found.join("; ")
    )))
}

/// A usage error when a C program includes a file the frontend does not read
/// and that declares something (issue #195): the skeleton would not have it,
/// and a table only its functions change would be a constant.
fn unread_declarations(program: &ir::Program) -> Result<(), Error> {
    let found: Vec<String> = program
        .unsupported
        .iter()
        .filter(|u| u.construct == ir::DECLARATION_NOT_READ)
        .map(|u| escape_controls(&format!("{}:{}: {}", u.file, u.line, u.excerpt)))
        .collect();
    if found.is_empty() {
        return Ok(());
    }
    Err(Error::usage(format!(
        "#include한 파일에 함수, 변수, 타입이 있지만 읽지 못합니다. src 안의 .c와 .h만 읽고 링크는 따라가지 않습니다. 이름을 .h로 바꾸거나 내용을 .c나 .h로 옮겨 주세요: {}",
        found.join("; ")
    )))
}

/// Writes the rendered crate into `out`.
pub fn write_crate(out: &Path, files: &BTreeMap<String, String>) -> Result<(), Error> {
    for (rel, text) in files {
        let path = out.join(rel);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| {
                Error::failed(format!(
                    "폴더를 만들지 못했습니다: {}: {e}",
                    show_path(parent)
                ))
            })?;
        }
        fs::write(&path, text).map_err(|e| {
            Error::failed(format!("파일을 쓰지 못했습니다: {}: {e}", show_path(&path)))
        })?;
    }
    Ok(())
}

/// The isolation for building and running converted code: always confined
/// (decision 12, no `--no-sandbox`).
pub fn isolation() -> Result<Isolation, Error> {
    let (isolation, _) = commands::choose_isolation(sandbox::support(), false, Trust::Untrusted)?;
    Ok(isolation)
}

/// `--record-llm` takes a new or empty folder only: a recording folder
/// with answers from another run would answer this run's repeated
/// requests with that run's text. For a whole conversion and for the
/// fill of a partial one.
pub(crate) fn check_record_dir(options: &ConvertOptions) -> Result<(), Error> {
    if let Some(dir) = &options.record_llm
        && fs::read_dir(dir).is_ok_and(|mut entries| entries.next().is_some())
    {
        return Err(Error::usage(format!(
            "--record-llm 폴더가 비어 있지 않습니다(새 폴더나 빈 폴더만 받습니다): {}",
            show_path(dir)
        )));
    }
    Ok(())
}

/// `rustport convert`. Returns whether the conversion is complete: the
/// crate builds and, for a sample, every case passes (`--skeleton-only`:
/// the skeleton passes `cargo check`).
pub fn convert(options: &ConvertOptions) -> Result<bool, Error> {
    if fs::symlink_metadata(&options.out).is_ok_and(|m| !m.is_dir()) {
        return Err(Error::usage(format!(
            "--out 경로가 폴더가 아닙니다: {}",
            show_path(&options.out)
        )));
    }
    check_record_dir(options)?;
    let isolation = isolation()?;
    let bodies = !options.skeleton_only;
    let input = read_input_inner(&options.project, options.lang, false, None, bodies)?;
    let mut skeleton = skeleton::generate(&input.program, &input.package);
    // Issue #72: a cap below the bits a recorded case shows the original
    // gives would stop the right conversion at that write; lift it (the
    // report says so) and go on.
    if let Some(sample) = &input.sample {
        skeleton.widen_mode_caps(&recorded_modes(sample));
        for note in &skeleton.mode_caps_widened {
            say!("  권한 상한  {note}");
        }
    }
    // A recording made with c2rust's references (or without) cannot
    // replay the other way: say so before anything is written or asked.
    if let Some(dir) = &options.replay {
        crate::verify::check_recording(dir, &input, &skeleton)?;
    }
    prepare_out(&options.out)?;
    // No runtime function does these, and model code may not use std::fs:
    // every function with one would fail after its calls. Local time is
    // the same for the runtime's UTC-only `Date`, and a standard C function
    // the runtime lacks (`time`) for C.
    let listed = |prefix: &str| -> Vec<String> {
        input
            .program
            .unsupported
            .iter()
            .filter(|u| u.construct.starts_with(prefix))
            .map(listed_line)
            .collect()
    };
    // Go: everything the frontend lists is outside the Go range and stops
    // before the model (`docs/convert-go.md`), the file operations and
    // unknown modes under their own names as for the other languages.
    let go_constructs = if input.program.lang == "go" {
        input
            .program
            .unsupported
            .iter()
            .filter(|u| {
                !u.construct.starts_with(ir::FILE_OPERATION_OUTSIDE_V1)
                    && !u.construct.starts_with(ir::FILE_MODE_UNKNOWN)
            })
            .map(listed_line)
            .collect()
    } else {
        Vec::new()
    };
    // Java: the same, with what the rules cannot write and what the runtime
    // does not have yet (`docs/convert-java.md`).
    let java_constructs = if skeleton.is_java() {
        let own = crate::skeleton::java_outside(&input.program);
        let all = input.program.unsupported.iter().chain(&own);
        all.filter(|u| {
            !u.construct.starts_with(ir::FILE_OPERATION_OUTSIDE_V1)
                && !u.construct.starts_with(ir::FILE_MODE_UNKNOWN)
        })
        .map(listed_line)
        .collect()
    } else {
        Vec::new()
    };
    // The lists with another language's reason (the C runtime's standard
    // functions, TypeScript's UTC-only `Date`) stay empty for Go and Java:
    // their entries of those kinds are in `go` and `java` already, with the
    // reason of the language, and each line is listed once (issue #76).
    let not_go = |prefix: &str| -> Vec<String> {
        if skeleton.is_go() || skeleton.is_java() {
            Vec::new()
        } else {
            listed(prefix)
        }
    };
    let outside = Outside {
        files: listed(ir::FILE_OPERATION_OUTSIDE_V1),
        file_modes: listed(ir::FILE_MODE_UNKNOWN),
        local_time: not_go(ir::LOCAL_TIME_OUTSIDE_V1),
        asynchronous: not_go(ir::ASYNC_OUTSIDE_V1),
        std_functions: not_go(ir::STD_FUNCTION_OUTSIDE_V1),
        run_by_itself: listed(ir::RUN_BY_ITSELF_OUTSIDE_V1),
        regex: not_go(ir::REGEX_OUTSIDE_V1),
        locale: not_go(ir::LOCALE_OUTSIDE_V1),
        node: not_go(ir::NODE_OUTSIDE_V1),
        class_uses: not_go(ir::CLASS_USE_OUTSIDE_V1),
        declared: not_go(ir::DECLARED_WITHOUT_VALUE),
        changed_constants: [
            ir::CLASS_ATTRIBUTE_SET,
            ir::MODULE_USED_AS_VALUE,
            ir::MODULE_GLOBAL_SET,
            ir::MODULE_VARIABLE_COPIED,
        ]
        .into_iter()
        .flat_map(not_go)
        .collect(),
        names_inside: [ir::NAME_INSIDE_STATEMENT, ir::VALUE_BETWEEN_STATEMENTS]
            .into_iter()
            .flat_map(not_go)
            .collect(),
        names_twice: not_go(ir::NAME_DEFINED_TWICE),
        surrogates: not_go(ir::UNPAIRED_SURROGATE),
        callbacks: not_go(ir::CALLBACK_OUTSIDE_V1),
        shared: not_go(ir::SHARED_OUTSIDE_V1),
        half_names: listed(ir::HALF_A_CHARACTER_NAME),
        uses: input.program.outside_names(),
        go: go_constructs,
        java: java_constructs,
    };
    // The frontend's notes (c2rust missing, what `qsort` keeps) on every
    // path, the real conversion too (issue #35).
    for note in &input.program.notes {
        say!("  프런트엔드  {}", escape_controls(note));
    }
    // A value the skeleton itself cannot hold stops `--skeleton-only` too
    // (issue #135). So does all of Java's: a skeleton without the runtime's
    // part would only look as if it could be filled.
    if (!options.skeleton_only && !outside.is_empty())
        || !outside.surrogates.is_empty()
        || skeleton.is_java() && !outside.is_empty()
    {
        return stop_outside_v1(&input, options, &outside);
    }
    if options.skeleton_only {
        skeleton.notes.extend(outside.uses.iter().map(|used| {
            format!("{used}: 변환한 프로그램에 없는 것이라 실제 변환은 모델을 부르지 않고 멈춥니다")
        }));
        return check_skeleton(&skeleton, options, isolation, frontend_report(&input));
    }
    crate::verify::run(&input, &skeleton, options, isolation)
}

/// What the original made in each case of `sample`, from its recorded
/// `expected/requested_modes.json` (else `expected/modes.json`; issue #72,
/// review of PR #74): `(case, path, bits)`, without the
/// case's own input files (their bits are the input's, not a call's). A
/// case without modes, or whose expected files do not read, adds nothing
/// (compare reports the latter).
fn recorded_modes(sample: &Sample) -> Vec<(String, String, u32)> {
    let mut made = Vec::new();
    for case in &sample.cases {
        // The bits the original asked for (review of PR #74: the case
        // umask hides 0o022); a recording from before them has only the
        // bits under the umask.
        let modes = match crate::outcome::read_requested_modes(case) {
            Ok(Some(requested)) => requested,
            Ok(None) => match crate::outcome::read_expected(case) {
                Ok(expected) => expected.modes.unwrap_or_default(),
                Err(_) => continue,
            },
            Err(_) => continue,
        };
        for (path, bits) in modes {
            let input = !path.starts_with('/')
                && fs::symlink_metadata(case.input_dir().join(path.trim_end_matches('/'))).is_ok();
            if !input {
                made.push((case.name.clone(), path, bits));
            }
        }
    }
    made
}

/// What the frontend marked outside v1 that stops a conversion before any
/// model call, each as `file:line: construct: excerpt`.
struct Outside<'a> {
    /// [`ir::FILE_OPERATION_OUTSIDE_V1`].
    files: Vec<String>,
    /// [`ir::FILE_MODE_UNKNOWN`] (TypeScript, issue #45).
    file_modes: Vec<String>,
    /// [`ir::LOCAL_TIME_OUTSIDE_V1`] (TypeScript).
    local_time: Vec<String>,
    /// [`ir::ASYNC_OUTSIDE_V1`] (TypeScript, issue #269).
    asynchronous: Vec<String>,
    /// [`ir::STD_FUNCTION_OUTSIDE_V1`] (C).
    std_functions: Vec<String>,
    /// [`ir::RUN_BY_ITSELF_OUTSIDE_V1`] (C, issue #316).
    run_by_itself: Vec<String>,
    /// [`ir::REGEX_OUTSIDE_V1`] (Python, issue #50).
    regex: Vec<String>,
    /// [`ir::LOCALE_OUTSIDE_V1`] (TypeScript, issue #51).
    locale: Vec<String>,
    /// [`ir::NODE_OUTSIDE_V1`] (TypeScript, issue #267).
    node: Vec<String>,
    /// [`ir::CLASS_USE_OUTSIDE_V1`] (TypeScript, issue #156).
    class_uses: Vec<String>,
    /// [`ir::DECLARED_WITHOUT_VALUE`] (TypeScript, issue #265).
    declared: Vec<String>,
    /// What the rules write as a constant and the program changes, or may
    /// change where the frontend cannot see it:
    /// [`ir::CLASS_ATTRIBUTE_SET`], [`ir::MODULE_USED_AS_VALUE`],
    /// [`ir::MODULE_GLOBAL_SET`], [`ir::MODULE_VARIABLE_COPIED`] (Python,
    /// issues #120 and #182).
    changed_constants: Vec<String>,
    /// [`ir::NAME_INSIDE_STATEMENT`], [`ir::VALUE_BETWEEN_STATEMENTS`]
    /// (Python, issues #294 and #315).
    names_inside: Vec<String>,
    /// [`ir::NAME_DEFINED_TWICE`] (Python, issue #315).
    names_twice: Vec<String>,
    /// [`ir::UNPAIRED_SURROGATE`] (Python, issue #135).
    surrogates: Vec<String>,
    /// [`ir::CALLBACK_OUTSIDE_V1`] (TypeScript and Python, issue #158).
    callbacks: Vec<String>,
    /// [`ir::SHARED_OUTSIDE_V1`] (TypeScript, issue #272).
    shared: Vec<String>,
    /// [`ir::HALF_A_CHARACTER_NAME`] (TypeScript).
    half_names: Vec<String>,
    /// Python: [`ir::Program::outside_uses`] (issue #271).
    uses: Vec<ir::OutsideName<'a>>,
    /// Go: every other construct the frontend lists (goroutines, packages
    /// the runtime lacks, package variables the rules cannot keep).
    go: Vec<String>,
    /// Java: every other construct of the frontend's list, with those of
    /// [`crate::skeleton::java_outside`] (issue #344).
    java: Vec<String>,
}

impl Outside<'_> {
    fn is_empty(&self) -> bool {
        self.files.is_empty()
            && self.file_modes.is_empty()
            && self.local_time.is_empty()
            && self.asynchronous.is_empty()
            && self.std_functions.is_empty()
            && self.run_by_itself.is_empty()
            && self.regex.is_empty()
            && self.locale.is_empty()
            && self.node.is_empty()
            && self.class_uses.is_empty()
            && self.declared.is_empty()
            && self.changed_constants.is_empty()
            && self.names_inside.is_empty()
            && self.names_twice.is_empty()
            && self.surrogates.is_empty()
            && self.callbacks.is_empty()
            && self.shared.is_empty()
            && self.half_names.is_empty()
            && self.uses.is_empty()
            && self.go.is_empty()
            && self.java.is_empty()
    }
}

/// Stops before any model call: the program changes files in a way v1
/// cannot convert (`unlinkSync`, `Path.unlink`, `remove`), uses local time
/// where the entry point reaches it (`getFullYear`, `new Date()`), calls
/// a standard C function the runtime does not have (`time`, `system`), or
/// has another kind of [`Outside`].
/// Writes a report with the calls and returns `false` (the conversion is
/// not complete).
fn stop_outside_v1(
    input: &Input,
    options: &ConvertOptions,
    outside: &Outside<'_>,
) -> Result<bool, Error> {
    let files = "v1에서 옮기지 못하는 파일 작업이 있어 모델을 부르지 않고 멈췄습니다(파일 지우기, 이름 바꾸기, 복사 등은 v1 범위 밖)";
    let time = "v1에서 옮기지 못하는 지역 시각·현재 시각이 있어 모델을 부르지 않고 멈췄습니다(런타임의 Date는 UTC만 다룹니다)";
    let asynchronous = "기다리지 않는 비동기 코드(Promise, for await 등)가 있어 모델을 부르지 않고 멈췄습니다(변환한 프로그램은 적힌 순서대로만 실행합니다, docs/convert.md)";
    let std = "C 런타임에 없는 표준 함수가 있어 모델을 부르지 않고 멈췄습니다(time, clock, system 등은 v1 범위 밖, docs/convert-c.md)";
    let run_by_itself = "C가 main의 앞이나 뒤에서 저절로 부르는 함수(constructor, destructor)를 원본과 같은 순서나 인자로 부를 수 없어 모델을 부르지 않고 멈췄습니다(우선순위를 서로 다른 숫자로 적으면 순서가 정해집니다, docs/convert-c.md)";
    let modes = "권한이 어디서 오는지 프런트엔드가 알 수 없는 파일·폴더 생성이 있어 모델을 부르지 않고 멈췄습니다(응답의 권한을 확인할 수 없습니다, docs/convert.md)";
    let regex = "Rust regex로 원본과 같게 맞출 수 없는 정규식이 있어 모델을 부르지 않고 멈췄습니다(실행 중 정해지는 패턴, 앞보기·뒤보기, 역참조, MULTILINE이 아닌 $ 등, docs/convert-python.md)";
    let locale = "로캘·유니코드 데이터에 따라 결과가 달라지는 함수가 있어 모델을 부르지 않고 멈췄습니다(localeCompare, normalize, Intl, toLocale*, docs/convert.md)";
    let node = "변환한 프로그램이 Node와 똑같이 할 수 없는 것이 있어 모델을 부르지 않고 멈췄습니다(난수, 타이머, 다른 프로세스, 네트워크, npm 패키지, 소스 파일의 위치, 오류를 통째로 찍는 출력, 프로그램이 덮어쓴 내장 함수, docs/convert.md)";
    let class_uses = "Rust로 옮기면 원본과 다르게 동작하는 클래스 사용이 있어 모델을 부르지 않고 멈췄습니다(상속한 클래스로 정적 필드에 대입, 오류 클래스의 name·message getter, 클래스의 멤버가 아닌 함수가 쓰는 this, 타입 매개변수가 있는 오류 클래스, docs/convert.md)";
    let declared = "값 없이 선언만 한 이름(declare const, .d.ts의 전역)을 읽는 코드가 있어 모델을 부르지 않고 멈췄습니다(값을 실행 환경이 주므로 소스만으로는 옮길 수 없습니다, docs/convert.md)";
    let changed_constants = "뼈대가 상수로 쓰는 값(클래스 속성, 모듈 상수)을 바꾸거나 규칙이 볼 수 없는 곳에서 바꿀 수 있는 코드가 있어 모델을 부르지 않고 멈췄습니다(변환한 프로그램은 처음 값만 읽습니다, docs/convert-python.md)";
    let names_inside = "모듈의 문장이 안에서 정한 이름이 그 문장을 옮긴 Rust 함수 밖에서도 필요한 코드가 있어 모델을 부르지 않고 멈췄습니다(그 이름은 함수의 지역 변수가 됩니다, docs/convert-python.md)";
    let names_twice = "한 파일이 같은 이름의 함수, 클래스, 값을 두 번 정해 모델을 부르지 않고 멈췄습니다(Rust 모듈에는 하나만 둘 수 있습니다. 하나의 이름을 바꾸거나 지우세요, docs/convert-python.md)";
    let surrogates = "짝 없는 서러게이트(U+D800~U+DFFF)가 든 문자열이나 UTF-8이 아닌 소스 파일 이름이 있어 멈췄습니다(Rust String에 담을 수 없는 값이라 뼈대도 쓰지 않습니다, docs/convert-python.md)";
    let callbacks = "담아 두는 콜백이 바뀌는 객체를 쓰고 있어 모델을 부르지 않고 멈췄습니다(Rust에서는 콜백이 그 객체의 사본만 담을 수 있어 바뀐 것이 서로 보이지 않습니다, docs/convert.md)";
    let shared = "한 객체를 두 곳에 담고 한쪽에서 바꾸는 코드가 있어 모델을 부르지 않고 멈췄습니다(Rust에서는 두 곳이 저마다 사본을 가져 바뀐 것이 다른 쪽에 보이지 않습니다, docs/convert.md)";
    let half_names = "짝 없는 서러게이트가 든 멤버 이름이 있어 모델을 부르지 않고 멈췄습니다(Rust String에 담을 수 없어 JSON의 키로 쓸 수 없습니다, docs/convert.md)";
    let go = "Go 변환 범위 밖 구문이 있어 모델을 부르지 않고 멈췄습니다(고루틴, 채널, 런타임에 없는 패키지와 함수, 뼈대가 둘 수 없는 패키지 변수 등, docs/convert-go.md)";
    let java = "Java 변환 범위 밖 구문이 있어 모델을 부르지 않고 멈췄습니다(스레드, 리플렉션, 런타임에 아직 없는 JDK 멤버, 규칙이 뼈대로 쓰지 못하는 타입 등, docs/convert-java.md)";
    let stopped: Vec<&str> = [
        (files, &outside.files),
        (modes, &outside.file_modes),
        (time, &outside.local_time),
        (asynchronous, &outside.asynchronous),
        (std, &outside.std_functions),
        (run_by_itself, &outside.run_by_itself),
        (regex, &outside.regex),
        (locale, &outside.locale),
        (node, &outside.node),
        (class_uses, &outside.class_uses),
        (declared, &outside.declared),
        (changed_constants, &outside.changed_constants),
        (names_inside, &outside.names_inside),
        (names_twice, &outside.names_twice),
        (surrogates, &outside.surrogates),
        (callbacks, &outside.callbacks),
        (shared, &outside.shared),
        (half_names, &outside.half_names),
        (go, &outside.go),
        (java, &outside.java),
    ]
    .into_iter()
    .filter(|(_, found)| !found.is_empty())
    .map(|(why, _)| why)
    .chain(
        // One reason for each kind; the names come kind after kind.
        outside
            .uses
            .chunk_by(|a, b| a.kind == b.kind)
            .map(|same| why_outside(same[0].kind)),
    )
    .collect();
    let stopped = stopped.join("; ");
    let mut report = serde_json::json!({
        "schema_version": 1,
        "package": input.package,
        "complete": false,
        "stopped": stopped,
        "file_operations_outside_v1": outside.files,
        "local_time_outside_v1": outside.local_time,
        "llm": { "calls": 0 },
    });
    // Only when there are some, as below (issue #269).
    if !outside.asynchronous.is_empty() {
        report["async_outside_v1"] = serde_json::json!(outside.asynchronous);
    }
    // Only C has these; the TypeScript and Python reports stay as they were.
    if !outside.std_functions.is_empty() {
        report["std_functions_outside_v1"] = serde_json::json!(outside.std_functions);
    }
    // Only when there are some, as above (issue #316).
    if !outside.run_by_itself.is_empty() {
        report["run_by_itself_outside_v1"] = serde_json::json!(outside.run_by_itself);
    }
    // Only when there are some, as above (issue #45).
    if !outside.file_modes.is_empty() {
        report["file_modes_unknown"] = serde_json::json!(outside.file_modes);
    }
    // Only when there are some, as above (issues #50, #51).
    if !outside.regex.is_empty() {
        report["regex_outside_v1"] = serde_json::json!(outside.regex);
    }
    if !outside.locale.is_empty() {
        report["locale_outside_v1"] = serde_json::json!(outside.locale);
    }
    // Only when there are some, as above (issue #267).
    if !outside.node.is_empty() {
        report["node_outside_v1"] = serde_json::json!(outside.node);
    }
    // Only when there are some, as above (issue #156).
    if !outside.class_uses.is_empty() {
        report["class_uses_outside_v1"] = serde_json::json!(outside.class_uses);
    }
    // Only when there are some, as above (issue #265).
    if !outside.declared.is_empty() {
        report["declared_without_value"] = serde_json::json!(outside.declared);
    }
    // Only when there are some, as above (issues #120, #135).
    if !outside.changed_constants.is_empty() {
        report["constants_changed"] = serde_json::json!(outside.changed_constants);
    }
    // Only when there are some, as above (issue #294).
    if !outside.names_inside.is_empty() {
        report["names_inside_statements"] = serde_json::json!(outside.names_inside);
    }
    // Only when there are some, as above (issue #315).
    if !outside.names_twice.is_empty() {
        report["names_defined_twice"] = serde_json::json!(outside.names_twice);
    }
    if !outside.surrogates.is_empty() {
        report["unpaired_surrogates"] = serde_json::json!(outside.surrogates);
    }
    if !outside.callbacks.is_empty() {
        report["callbacks_outside_v1"] = serde_json::json!(outside.callbacks);
    }
    // Only when there are some, as above (issue #272).
    if !outside.shared.is_empty() {
        report["shared_outside_v1"] = serde_json::json!(outside.shared);
    }
    if !outside.half_names.is_empty() {
        report["half_a_character_names"] = serde_json::json!(outside.half_names);
    }
    if !outside.uses.is_empty() {
        report["outside_uses"] = serde_json::json!(outside.uses);
    }
    if !outside.go.is_empty() {
        report["go_outside_range"] = serde_json::json!(outside.go);
    }
    if !outside.java.is_empty() {
        report["java_outside_range"] = serde_json::json!(outside.java);
    }
    if let (Some(report), serde_json::Value::Object(extra)) =
        (report.as_object_mut(), frontend_report(input))
    {
        report.extend(extra);
    }
    write_crate(
        &options.out,
        &BTreeMap::from([(
            REPORT_FILE.to_string(),
            format!(
                "{}\n",
                serde_json::to_string_pretty(&report).unwrap_or_default()
            ),
        )]),
    )?;
    for line in outside
        .files
        .iter()
        .chain(&outside.file_modes)
        .chain(&outside.local_time)
        .chain(&outside.asynchronous)
        .chain(&outside.std_functions)
        .chain(&outside.regex)
        .chain(&outside.locale)
        .chain(&outside.node)
        .chain(&outside.class_uses)
        .chain(&outside.declared)
        .chain(&outside.changed_constants)
        .chain(&outside.names_inside)
        .chain(&outside.names_twice)
        .chain(&outside.surrogates)
        .chain(&outside.callbacks)
        .chain(&outside.shared)
        .chain(&outside.half_names)
        .chain(&outside.go)
        .chain(&outside.java)
    {
        say!("  범위 밖  {line}");
    }
    for used in &outside.uses {
        say!("  범위 밖  {used}");
    }
    say!("멈춘 이유: {stopped}");
    Ok(false)
}

/// Why a use of each kind stops, and what the user can do.
fn why_outside(kind: ir::OutsideKind) -> &'static str {
    match kind {
        ir::OutsideKind::Standard => {
            "실행되는 코드가 런타임에 없는 표준 모듈의 이름을 써서 모델을 부르지 않고 멈췄습니다(쓸 수 있는 모듈과 바꾸는 방법은 docs/convert-python.md)"
        }
        ir::OutsideKind::StarImport => {
            "실행되는 코드가 os나 time의 함수를 from .. import *로 받아 써서 모델을 부르지 않고 멈췄습니다(쓰는 파일에서 직접 import os, import time으로 받게 바꿔 주세요)"
        }
        ir::OutsideKind::Package => {
            "실행되는 코드가 외부 패키지를 써서 모델을 부르지 않고 멈췄습니다(변환한 프로그램에는 그 패키지가 없습니다. 프로젝트의 모듈이면 그 파일이 src 폴더에 있어야 합니다, docs/convert-python.md)"
        }
        ir::OutsideKind::ProjectModule => {
            "프로젝트 모듈을 찾지 못해 모델을 부르지 않고 멈췄습니다(src가 프로그램을 실행하는 폴더가 맞는지 확인해 주세요, docs/convert-python.md)"
        }
        ir::OutsideKind::RunTimeCode => {
            "실행 중에 만드는 코드가 있어 모델을 부르지 않고 멈췄습니다(eval, exec, compile, __import__, docs/convert-python.md)"
        }
        ir::OutsideKind::Construct => {
            "빠져도 컴파일 오류로 드러나지 않는 구문이 있어 모델을 부르지 않고 멈췄습니다(프로젝트의 데코레이터, 둘 이상의 기반 클래스, 메타클래스, __getattr__, 표준 모듈의 이름을 바꾸는 대입 등, docs/convert-python.md)"
        }
    }
}

/// The original's Python (path and version, decision 4); `None` for
/// TypeScript. Both reports carry it.
pub fn python_report(input: &Input) -> Option<serde_json::Value> {
    input.observed.as_ref().map(|observed| {
        serde_json::json!({
            "path": observed.python_path.as_deref().map(show_path),
            "version": observed.python,
        })
    })
}

/// What every report says about the frontend (skeleton only, stopped
/// before the model, and the real conversion): its name and tools'
/// versions, its notes, and for Python the interpreter and the observed
/// cases.
pub(crate) fn frontend_report(input: &Input) -> serde_json::Value {
    let mut report = serde_json::json!({ "frontend": input.program.frontend });
    if let Some(observed) = &input.observed {
        report["python"] = python_report(input).unwrap_or_default();
        report["observed_cases"] = serde_json::json!(observed.cases);
        report["observed_missing"] = serde_json::json!(observed.missing);
    }
    if !input.program.notes.is_empty() {
        let notes = input.program.notes.iter().map(|note| escape_controls(note));
        report["frontend_notes"] = notes.collect();
    }
    report
}

/// `--skeleton-only`: writes the skeleton with `todo!()` bodies, a report
/// of the rules' notes (plus the fields in `extra`, [`frontend_report`]),
/// and runs `cargo check` on it (confined).
pub(crate) fn check_skeleton(
    skeleton: &Skeleton,
    options: &ConvertOptions,
    isolation: Isolation,
    extra: serde_json::Value,
) -> Result<bool, Error> {
    let rendered = skeleton.render_alone();
    write_crate(&options.out, &rendered.files)?;
    let slots = skeleton.slots.len();
    let by_rules = skeleton
        .slots
        .iter()
        .filter(|s| s.rule_body.is_some())
        .count();
    let unmapped = skeleton
        .slots
        .iter()
        .filter(|s| s.signature.is_none())
        .count();
    let mut report = serde_json::json!({
        "schema_version": 1,
        "skeleton_only": true,
        "package": skeleton.package,
        "modules": skeleton.modules.iter().map(|m| &m.name).collect::<Vec<_>>(),
        "slots": slots,
        "by_rules": by_rules,
        "signature_by_model": unmapped,
        "notes": skeleton.notes,
    });
    // C: how many functions would show c2rust's translation (issue #35).
    if skeleton.is_c() {
        report["c2rust_references"] = serde_json::json!(skeleton.references.len());
    }
    // Only when a cap was lifted (issue #72).
    if !skeleton.mode_caps_widened.is_empty() {
        report["mode_caps_widened"] = serde_json::json!(skeleton.mode_caps_widened);
    }
    if let (Some(report), serde_json::Value::Object(extra)) = (report.as_object_mut(), extra) {
        report.extend(extra);
    }
    write_crate(
        &options.out,
        &BTreeMap::from([(
            REPORT_FILE.to_string(),
            format!(
                "{}\n",
                serde_json::to_string_pretty(&report).unwrap_or_default()
            ),
        )]),
    )?;
    say!(
        "뼈대: 모듈 {}개, 함수 자리 {slots}개(규칙이 쓴 것 {by_rules}개, 시그니처를 모델이 정할 것 {unmapped}개)",
        skeleton.modules.len()
    );
    show_notes(&skeleton.notes);
    let target_dir = options
        .target_dir
        .as_deref()
        .map(commands::prepare_target_dir)
        .transpose()?;
    let prepared = commands::prepare_converted_build(
        &options.out,
        target_dir.as_deref(),
        isolation,
        skeleton.runtime(),
    )
    .map_err(|f| f.error)?;
    match prepared.build(
        &options.out,
        &skeleton.package,
        BuildOptions {
            check: true,
            json_messages: false,
        },
    ) {
        Ok(_) => {
            say!("cargo check 통과: {}", show_path(&options.out));
            Ok(true)
        }
        Err(failure) => {
            failure.error.print();
            Ok(false)
        }
    }
}

/// The rules' notes on the screen, one per line: after the skeleton of
/// `--skeleton-only`, and in the real conversion before its first model
/// call (issue #271).
pub(crate) fn show_notes(notes: &[String]) {
    for note in notes.iter().take(MAX_SHOWN_NOTES) {
        say!("  참고  {note}");
    }
    if let Some(rest) = notes_not_shown(notes.len()) {
        say!("  참고  이 밖의 {rest}개는 보고서의 notes에 있습니다");
    }
}

/// Most notes of a skeleton on the screen: a program may have one for each
/// function (PR #174 review). The report has them all.
const MAX_SHOWN_NOTES: usize = 100;

/// How many of `notes` notes are not on the screen.
fn notes_not_shown(notes: usize) -> Option<usize> {
    notes.checked_sub(MAX_SHOWN_NOTES).filter(|rest| *rest > 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// PR #174 review: 3,000 functions gave 3,003 lines.
    #[test]
    fn the_screen_counts_the_notes_it_leaves_out() {
        assert_eq!(notes_not_shown(0), None);
        assert_eq!(notes_not_shown(100), None);
        assert_eq!(notes_not_shown(101), Some(1));
        assert_eq!(notes_not_shown(3000), Some(2900));
    }

    /// Issue #136: the imports that name no file and the frontend's notes
    /// in the report show what the source holds on one line each; a plain
    /// name and one in Hangul stay as they are.
    #[test]
    fn imports_and_notes_show_the_source_on_one_line() {
        let program: Program = serde_json::from_value(serde_json::json!({
            "schema_version": 2, "lang": "typescript", "frontend": "typescript",
            "notes": ["a\n  참고  b\u{2028}", "종류 a.ts"],
            "modules": [{"file": "a\r.ts", "items": [], "statements": [], "imports": [
                {"from": "./gone\u{1b}[2K", "file": "gone\u{202e}.ts", "names": []},
                {"from": "./종류", "file": "종류.ts", "names": []}]}],
            "unsupported": [{"file": "b\n.ts", "line": 3, "column": 1,
                "construct": UNRESOLVED_IMPORT, "excerpt": " import \"./x\u{2029}\"; "}]
        }))
        .unwrap();
        let error = unresolved_imports(&program).unwrap_err().to_string();
        let (_, listed) = error.split_once("순으로 찾습니다): ").unwrap();
        assert_eq!(
            listed,
            "b\\n.ts:3: import \"./x\\u{2029}\";; a\\r.ts: './gone\\u{1b}[2K' (gone\\u{202e}.ts); a\\r.ts: './종류' (종류.ts)"
        );
        let report = frontend_report(&Input {
            program,
            sources: BTreeMap::new(),
            sample: None,
            package: "demo".into(),
            observed: None,
        });
        assert_eq!(
            report["frontend_notes"],
            serde_json::json!(["a\\n  참고  b\\u{2028}", "종류 a.ts"])
        );
    }
}
