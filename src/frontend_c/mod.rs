//! The C frontend (`docs/convert-c.md`, stage 3 decision 1).
//!
//! - Types and structure come from clang's syntax tree
//!   (`clang -Xclang -ast-dump=json -fsyntax-only`), one run per `.c` file
//!   with the flags of the sample's `[original] build` command (`-std`,
//!   `-D`, `-U`, `-I` inside `src`). [`build`] turns the trees into the
//!   intermediate representation.
//! - c2rust (`c2rust-transpile`) translates the same files with the same
//!   flags; its unsafe output is cut per function and attached as
//!   [`ir::Function::machine_translation`], a reference for the model only
//!   (decision 2). Without c2rust the frontend goes on and says so in the
//!   notes.
//!
//! Both tools run like the other frontends: through [`exec::run`], with
//! the build resource limits, a clean environment and, where the kernel
//! offers Landlock, confined to reading `src`, the system folders and the
//! tool, and writing one empty temporary folder.

pub mod build;
pub mod clang;
pub mod ctype;

use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::Value;

use crate::error::Error;
use crate::exec::{self, Env, Jail, Spec, Stdin};
use crate::frontend;
use crate::fsutil::{self, temp_dir};
use crate::ir::{self, Program};
use crate::sandbox::{self, Isolation, Limits, Policy, Support};
use crate::text::{show_path, tail_lines};

/// Time one clang or c2rust run may take.
const TOOL_TIMEOUT: Duration = Duration::from_secs(300);
/// Largest syntax tree read for one `.c` file (a small file with the
/// standard headers is a few megabytes; wordstat's largest is under 4 MB).
/// A tree past it, as nested macros make from a few lines, is a usage
/// error: reading it would need many times its size in memory (issue #28).
const AST_CAP: usize = 48 * 1024 * 1024;
/// Largest sum of the syntax trees of all `.c` files of a project.
const AST_TOTAL_CAP: usize = 192 * 1024 * 1024;
/// Largest output of a `--version` run.
const VERSION_CAP: usize = 64 * 1024;
/// Largest source file read.
const MAX_SOURCE_BYTES: u64 = 1024 * 1024;
/// Largest c2rust output read for one file.
const MAX_TRANSLATION_BYTES: u64 = 8 * 1024 * 1024;
/// Largest machine translation kept for one function.
const MAX_FUNCTION_TRANSLATION: usize = 64 * 1024;
/// Lines of tool errors shown.
const LOG_LINES: usize = 40;

/// The clang this frontend runs: `RUSTPORT_CLANG` when set (an absolute
/// path), else `clang-18`, else `clang` on `PATH`.
pub fn clang_program() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("RUSTPORT_CLANG").map(PathBuf::from) {
        return path.is_absolute().then_some(path);
    }
    let path_var = sandbox::host_path();
    ["clang-18", "clang"]
        .iter()
        .find_map(|name| sandbox::find_program(Some(&path_var), OsStr::new(name)))
}

/// The c2rust translator: `RUSTPORT_C2RUST` when set (an absolute path to
/// `c2rust-transpile`), else `c2rust-transpile` on `PATH`, else the one
/// `cargo install c2rust` put in `$CARGO_HOME/bin` (`~/.cargo/bin`).
pub fn c2rust_program() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("RUSTPORT_C2RUST").map(PathBuf::from) {
        return (path.is_absolute() && path.is_file()).then_some(path);
    }
    let path_var = sandbox::host_path();
    if let Some(found) = sandbox::find_program(Some(&path_var), OsStr::new("c2rust-transpile")) {
        return Some(found);
    }
    let cargo_home = std::env::var_os("CARGO_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cargo")))?;
    let path = cargo_home.join("bin/c2rust-transpile");
    path.is_file().then_some(path)
}

/// The flag every C tool rustport runs gets: `char` has a sign, as on
/// x86_64 Linux, which the rules and the prompts follow. There it is the
/// default; on aarch64 `char` has none without it (issue #163).
pub const SIGNED_CHAR: &str = "-fsigned-char";

/// What the build command gives the C tools.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Flags {
    /// [`SIGNED_CHAR`], then `-std=c11`, `-DNAME=1`, `-UNAME`, `-I<folder in
    /// src>` as clang gets them (run in `src`, so `-I` paths are relative to
    /// it). One the command hands on keeps its `-Xpreprocessor` or `-Xclang`.
    pub args: Vec<String>,
    /// The `.c` files, relative to `src`, in build order.
    pub files: Vec<String>,
}

/// GNU's long names of flags [`flags`] looks for, which gcc and clang take
/// with the value after a `=` or in the next word.
const LONG_FLAGS: &[(&str, &str)] = &[
    ("--define-macro", "-D"),
    ("--undefine-macro", "-U"),
    ("--include-directory", "-I"),
    ("--std", "-std="),
    ("--include", "-include"),
    ("--imacros", "-imacros"),
    ("--include-directory-after", "-idirafter"),
];

/// A flag or a file of a build command.
struct Word {
    /// By its short name, with its value: `-DNAME=1`.
    flag: String,
    /// As the command has it, for a message.
    written: String,
    /// `-Xpreprocessor` or `-Xclang` for one handed on to the compiler
    /// proper. The compiler puts it in an order of its own (`-Wp,-DN=2 -UN`
    /// defines `N`, `-std=c11 -Wp,-std=c89` is C11), so the tools get it the
    /// same way.
    through: Option<&'static str>,
}

/// The words of a build command after the compiler, without `-o` and its
/// file.
fn words(build: &[String]) -> Result<Vec<Word>, Error> {
    let no_value = |word: &str| Error::usage(format!("build 명령의 {word} 뒤에 값이 없습니다"));
    let (mut own, mut preprocessor, mut clang) = (Vec::new(), Vec::new(), Vec::new());
    let mut rest = build.iter().skip(1);
    while let Some(word) = rest.next() {
        if let Some(handed_on) = word.strip_prefix("-Wp,") {
            let list: Vec<&str> = handed_on.split(',').collect();
            // clang makes `-MD -MF FILE` of it and leaves the rest out.
            let read = |w: &&str| {
                ["-D", "-U", "-I", "-std", "--"]
                    .iter()
                    .any(|f| w.starts_with(f))
            };
            if matches!(list[0], "-MD" | "-MMD") && list.iter().skip(2).any(read) {
                return Err(Error::usage(format!(
                    "build 명령의 {word} 플래그는 gcc와 clang이 다르게 읽습니다. {} 뒤의 플래그를 따로 적으세요(docs/convert-c.md)",
                    list[0]
                )));
            }
            preprocessor.extend(list.into_iter().map(|w| (w, word.clone())));
        } else if word == "-Xpreprocessor" || word == "-Xclang" {
            let next = rest.next().ok_or_else(|| no_value(word))?;
            let list = match word.as_str() {
                "-Xclang" => &mut clang,
                _ => &mut preprocessor,
            };
            list.push((next.as_str(), format!("{word} {next}")));
        } else {
            own.push((word.as_str(), word.clone()));
        }
    }
    let mut out = Vec::new();
    for (through, list) in [
        (None, own),
        (Some("-Xpreprocessor"), preprocessor),
        (Some("-Xclang"), clang),
    ] {
        let mut list = list.into_iter();
        while let Some((word, mut written)) = list.next() {
            if word == "-o" {
                list.next();
                continue;
            }
            let long = LONG_FLAGS.iter().find_map(|(long, short)| {
                let value = word.strip_prefix(long)?;
                (value.is_empty() || value.starts_with('='))
                    .then(|| (*short, value.strip_prefix('=')))
            });
            let two_words = matches!(word, "-D" | "-U" | "-I").then_some((word, None));
            let flag = match long.or(two_words) {
                None => word.to_string(),
                Some((flag, Some(value))) => format!("{flag}{value}"),
                Some((flag, None)) => {
                    let (value, next) = list.next().ok_or_else(|| no_value(&written))?;
                    // Both are in one `-Wp,-D,NAME`.
                    if next != written {
                        written = format!("{written} {next}");
                    }
                    format!("{flag}{value}")
                }
            };
            out.push(Word {
                flag,
                written,
                through,
            });
        }
    }
    Ok(out)
}

/// The flags and files of a `[original] build` command (`cc -std=c11 -O2
/// -o {bin} {src}/main.c ...`): language and macro flags and include
/// folders inside `src` are kept, the `.c` files under `{src}/` are the
/// files; warnings, optimization, `-o` and link flags do not change the
/// syntax tree and are left out, and a flag that takes the sign of `char`
/// away is refused, as is a response file (`@flags.txt`) or a configuration
/// file (`--config=flags.cfg`), whose flags are not in the command. All that
/// holds for a flag by its long name ([`LONG_FLAGS`]) and for one handed on
/// (`-Wp,-DNAME`, `-Xclang -DNAME`) too. Without a build command every `.c`
/// file in `src` is read with `-std=c11`.
pub fn flags(build: Option<&[String]>, src: &Path) -> Result<Flags, Error> {
    let Some(build) = build else {
        let mut files = Vec::new();
        list_c_files(src, src, &mut files)?;
        files.sort();
        if files.is_empty() {
            return Err(Error::usage(format!(
                "src에 .c 파일이 없습니다: {}",
                show_path(src)
            )));
        }
        return Ok(Flags {
            args: vec![SIGNED_CHAR.into(), "-std=c11".into()],
            files,
        });
    };
    // The compiler puts the words of a response file in its place wherever it
    // stands, after `-o` too.
    let unseen = |word: &str| match word {
        _ if word.starts_with('@') => Some("응답 파일"),
        _ if word == "--config" || word.starts_with("--config=") => Some("설정 파일"),
        _ => None,
    };
    let file = build.iter().skip(1).find_map(|w| Some((w, unseen(w)?)));
    if let Some((word, what)) = file {
        return Err(Error::usage(format!(
            "build 명령의 {what}은 v1에서 받지 않습니다. 그 안의 플래그와 파일을 볼 수 없기 때문입니다. 내용을 build 명령에 직접 적으세요(docs/convert-c.md): {word}"
        )));
    }
    let mut args = vec![SIGNED_CHAR.to_string()];
    let mut files = Vec::new();
    for Word {
        flag,
        written,
        through,
    } in words(build)?
    {
        let mut keep = |flag: String| {
            args.extend(through.map(str::to_string));
            args.push(flag);
        };
        let word = flag.as_str();
        if word.starts_with("-std=") || word.starts_with("-D") || word.starts_with("-U") {
            keep(flag);
        } else if let Some(dir) = word.strip_prefix("-I") {
            let rel = if dir == "{src}" {
                "."
            } else if let Some(rel) = dir.strip_prefix("{src}/") {
                rel
            } else {
                return Err(Error::usage(format!(
                    "build 명령의 include 경로는 {{src}} 안만 받습니다: {written}"
                )));
            };
            if rel.split('/').any(|part| part == "..") {
                return Err(Error::usage(format!(
                    "build 명령의 include 경로는 {{src}} 안만 받습니다: {written}"
                )));
            }
            keep(format!("-I{rel}"));
        } else if word == "-x"
            || ["-include", "-imacros", "-isystem", "-iquote", "-idirafter"]
                .iter()
                .any(|flag| word.starts_with(flag))
        {
            return Err(Error::usage(format!(
                "build 명령의 {written} 플래그는 v1에서 받지 않습니다(docs/convert-c.md)"
            )));
        } else if matches!(
            word,
            "-funsigned-char" | "-fno-signed-char" | "--unsigned-char" | "--no-signed-char"
        ) {
            return Err(Error::usage(format!(
                "build 명령의 {written} 플래그는 받지 않습니다. char에 부호가 있는 것으로 보고 옮기기 때문입니다(docs/convert-c.md)"
            )));
        } else if through.is_none() && word.ends_with(".c") {
            let Some(rel) = word.strip_prefix("{src}/") else {
                return Err(Error::usage(format!(
                    "build 명령의 C 파일은 {{src}}/ 아래여야 합니다: {word}"
                )));
            };
            if rel.split('/').any(|part| part == ".." || part.is_empty()) {
                return Err(Error::usage(format!(
                    "build 명령의 C 파일은 {{src}}/ 아래여야 합니다: {word}"
                )));
            }
            if !files.iter().any(|f| f == rel) {
                files.push(rel.to_string());
            }
        }
    }
    if files.is_empty() {
        return Err(Error::usage(
            "build 명령에서 {src}/ 아래의 .c 파일을 찾지 못했습니다",
        ));
    }
    Ok(Flags { args, files })
}

/// The note for a build command that turns OpenMP on (`-fopenmp`,
/// `-fopenmp=libomp`, `-fopenmp-simd`): the tools read the program without
/// it, so `#pragma omp` says nothing and `_OPENMP` is not defined (issue
/// #316). `-fno-openmp` and `-fno-openmp-simd` each turn off their own flag
/// before them only.
fn openmp_note(build: &[String]) -> Option<String> {
    let last = |on: &dyn Fn(&str) -> bool, off: &str| {
        let flag = build.iter().rfind(|word| on(word) || *word == off);
        flag.filter(|word| on(word))
    };
    let whole = |word: &str| word == "-fopenmp" || word.starts_with("-fopenmp=");
    let flag = last(&whole, "-fno-openmp")
        .or_else(|| last(&|word| word == "-fopenmp-simd", "-fno-openmp-simd"))?;
    Some(format!(
        "build 명령의 {flag}를 빼고 읽습니다: 변환한 코드는 #pragma omp를 따르지 않고 스레드 하나로 계산하며, _OPENMP가 있을 때만 쓰는 코드는 옮기지 않습니다. 결과가 스레드 수나 계산하는 순서에 따라 달라지는 프로그램은 원본과 다를 수 있습니다(docs/convert-c.md)"
    ))
}

/// A source file as a tool argument: `./` in front, so a file named
/// `@args.c` or `-fplugin.c` is a file, not a response file or an option
/// (issue #28).
fn file_arg(file: &str) -> OsString {
    format!("./{file}").into()
}

/// `.c` files under `dir`, relative to `root`, not through links.
fn list_c_files(root: &Path, dir: &Path, out: &mut Vec<String>) -> Result<(), Error> {
    let entries = fs::read_dir(dir)
        .map_err(|e| Error::failed(format!("폴더를 읽지 못했습니다: {}: {e}", show_path(dir))))?;
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if kind.is_dir() {
            list_c_files(root, &path, out)?;
        } else if kind.is_file()
            && path.extension().is_some_and(|e| e == "c")
            && let Ok(rel) = path.strip_prefix(root)
        {
            out.push(rel.to_string_lossy().into_owned());
        }
    }
    Ok(())
}

/// Every `.c` and `.h` file under `src` (not through links), relative
/// path to text.
fn read_sources(src: &Path) -> Result<BTreeMap<String, String>, Error> {
    fn walk(root: &Path, dir: &Path, out: &mut Vec<String>) {
        let Ok(entries) = fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_dir() {
                walk(root, &path, out);
            } else if kind.is_file()
                && path.extension().is_some_and(|e| e == "c" || e == "h")
                && let Ok(rel) = path.strip_prefix(root)
            {
                out.push(rel.to_string_lossy().into_owned());
            }
        }
    }
    let mut files = Vec::new();
    walk(src, src, &mut files);
    let mut sources = BTreeMap::new();
    for rel in files {
        let bytes = fsutil::read_capped_below(src, &rel, MAX_SOURCE_BYTES).map_err(|e| {
            Error::failed(format!(
                "소스 파일을 읽지 못했습니다: {}: {e}",
                show_path(&src.join(&rel))
            ))
        })?;
        sources.insert(rel, String::from_utf8_lossy(&bytes).into_owned());
    }
    Ok(sources)
}

/// One confined tool run.
struct Runner {
    isolation: Isolation,
    work: tempfile::TempDir,
    home: PathBuf,
    tmp: PathBuf,
    path_var: OsString,
}

/// What a tool run gave.
struct Ran {
    ok: bool,
    status: String,
    stdout: Vec<u8>,
    stderr_tail: String,
}

impl Runner {
    fn new() -> Result<Runner, Error> {
        let isolation = match sandbox::support() {
            Support::Landlock { abi } => Isolation::Confined { abi: *abi },
            // Like the other frontends: the tools only read the sources.
            Support::Missing(_) => Isolation::Off,
        };
        let work = temp_dir("rustport-frontend-c-")
            .map_err(|e| Error::failed(format!("임시 폴더를 만들지 못했습니다: {e}")))?;
        let home = work.path().join("home");
        let tmp = work.path().join("tmp");
        for dir in [&home, &tmp] {
            fs::create_dir(dir)
                .map_err(|e| Error::failed(format!("임시 폴더를 만들지 못했습니다: {e}")))?;
        }
        Ok(Runner {
            isolation,
            work,
            home,
            tmp,
            path_var: sandbox::host_path(),
        })
    }

    /// Runs `argv` (its first word the tool's absolute path) in `cwd`,
    /// allowed to read `src` and run the tool.
    fn run(&self, argv: Vec<OsString>, cwd: &Path, src: &Path, cap: usize) -> Result<Ran, Error> {
        let tool = PathBuf::from(&argv[0]);
        let mut policy = Policy::base(Some(&self.path_var));
        if tool.starts_with("/usr") || tool.starts_with("/bin") {
            policy.program(Some(&self.path_var), tool.as_os_str());
        } else {
            // A tool outside the system folders (`~/.cargo/bin`): the file
            // alone, not the folder above it.
            policy.read_exec(&tool);
            if let Ok(real) = tool.canonicalize() {
                policy.read_exec(&real);
            }
        }
        policy.read(src);
        let confine = Jail::new(self.isolation, policy)
            .confine(&[self.work.path()])
            .map_err(|e| Error::failed(e.to_string()))?;
        let spec = Spec {
            argv,
            cwd: cwd.to_path_buf(),
            env: Env::Clean(exec::case_env(&self.home, &self.tmp, &BTreeMap::new())),
            stdin: Stdin::Null,
            timeout: TOOL_TIMEOUT,
            output_cap: cap,
            // clang's AST dump and c2rust: 1 GiB of data as for the other
            // frontends (issue #60).
            limits: Some(Limits::FRONTEND),
            confine,
        };
        let name = tool
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let output = exec::run(&spec).map_err(|e| match e {
            // Too much output is the input's doing, not a failure.
            exec::RunError::OutputTooLarge { cap, .. } => Error::usage(format!(
                "{name}의 출력이 너무 큽니다(최대 {} MB)",
                cap / (1024 * 1024)
            )),
            e => Error::failed(format!("{name}이 끝나지 않았습니다: {e}")),
        })?;
        Ok(Ran {
            ok: output.status.success(),
            status: exec::describe_status(&output.status),
            stdout: output.stdout,
            stderr_tail: tail_lines(&output.stderr, LOG_LINES),
        })
    }

    /// The version a tool prints (`clang version 18.1.3 (...)` gives
    /// `18.1.3`, `transpile 0.22.1` gives `0.22.1`).
    fn version(&self, tool: &Path, src: &Path) -> Option<String> {
        let ran = self
            .run(
                vec![tool.into(), "--version".into()],
                self.work.path(),
                src,
                VERSION_CAP,
            )
            .ok()?;
        let text = String::from_utf8_lossy(&ran.stdout);
        let first = text.lines().next()?;
        first
            .split_whitespace()
            .find(|w| w.chars().next().is_some_and(|c| c.is_ascii_digit()) && w.contains('.'))
            .map(str::to_string)
    }
}

/// Reads the C project in `src` into the intermediate representation.
/// `build` is the sample's `[original] build` command, when it has one.
pub fn extract_c(src: &Path, build: Option<&[String]>) -> Result<Program, Error> {
    extract(src, build, true).map(|(program, _)| program)
}

/// [`extract_c`] for the partial conversion: the program, without c2rust's
/// translations (they are for the prompts of a whole conversion; a partial
/// fill, stage 5B, shows the C source alone), and the facts `suggest`
/// reads, from the same syntax trees.
pub fn extract_c_partial(
    src: &Path,
    build: Option<&[String]>,
) -> Result<(Program, crate::partial::c::facts::CFacts), Error> {
    extract(src, build, false).map(|(program, facts)| (program, facts.unwrap_or_default()))
}

fn extract(
    src: &Path,
    build: Option<&[String]>,
    translate: bool,
) -> Result<(Program, Option<crate::partial::c::facts::CFacts>), Error> {
    let src = frontend::source_folder(src)?;
    let flags = flags(build, &src)?;
    let clang = clang_program().ok_or_else(|| {
        Error::failed(
            "clang을 찾지 못했습니다(clang-18 또는 clang, RUSTPORT_CLANG). C 프런트엔드에 필요합니다",
        )
    })?;
    let runner = Runner::new()?;
    let sources = read_sources(&src)?;
    let too_large = |file: &str, cap: usize| {
        Error::usage(format!(
            "clang이 만든 {file}의 구문 트리가 너무 큽니다(최대 {} MB). 매크로가 크게 펼쳐지는 코드는 v1 범위 밖입니다(docs/convert-c.md)",
            cap / (1024 * 1024)
        ))
    };
    let mut units = Vec::new();
    // The first declaration of each file the program includes and that is
    // not in `sources`.
    let mut unread: BTreeMap<String, ir::Unsupported> = BTreeMap::new();
    let mut total = 0usize;
    for file in &flags.files {
        let mut argv: Vec<OsString> = vec![
            clang.clone().into(),
            "-Xclang".into(),
            "-ast-dump=json".into(),
            "-fsyntax-only".into(),
            "-fno-color-diagnostics".into(),
        ];
        argv.extend(flags.args.iter().map(OsString::from));
        argv.push(file_arg(file));
        let ran = match runner.run(argv, &src, &src, AST_CAP) {
            Err(e) if e.kind() == crate::error::ErrorKind::Usage => {
                return Err(too_large(file, AST_CAP));
            }
            other => other?,
        };
        if !ran.ok {
            return Err(Error::failed(format!(
                "clang이 {file}을 읽지 못했습니다(종료 코드 {})",
                ran.status
            ))
            .with_log(ran.stderr_tail));
        }
        total += ran.stdout.len();
        if total > AST_TOTAL_CAP {
            return Err(too_large(file, AST_TOTAL_CAP));
        }
        // Only the project's declarations are kept, each as it is read.
        let kept = clang::top_level_decls(&ran.stdout, &|raw| build::file_of(raw, &sources))
            .map_err(|e| {
                Error::failed(format!("clang의 구문 트리를 읽지 못했습니다({file}): {e}"))
            })?;
        let (decls, others): (Vec<_>, Vec<_>) = kept
            .into_iter()
            .partition(|(file, _)| sources.contains_key(file));
        let mut texts: BTreeMap<String, String> = BTreeMap::new();
        for (file, node) in others {
            if unread.contains_key(&file) {
                continue;
            }
            let text = texts.entry(file.clone()).or_insert_with(|| {
                fsutil::read_capped_below(&src, &file, MAX_SOURCE_BYTES)
                    .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
                    .unwrap_or_default()
            });
            if let Some(entry) = build::unread(&file, &node, text) {
                unread.insert(file, entry);
            }
        }
        units.push(build::Unit {
            file: file.clone(),
            decls,
        });
    }
    let clang_version = runner.version(&clang, &src).unwrap_or_else(|| "?".into());
    let mut program = build::program(&units, &sources, &flags.files);
    program.unsupported.extend(unread.into_values());
    program.notes.extend(build.and_then(openmp_note));
    if !translate {
        let facts = crate::partial::c::facts::facts(&units, &sources, &flags.files);
        drop(units);
        program.frontend = format!("clang {clang_version}");
        return Ok((program, Some(facts)));
    }
    drop(units);
    let c2rust = match c2rust_program() {
        Some(tool) => {
            let version = runner.version(&tool, &src).unwrap_or_else(|| "?".into());
            match machine_translations(&runner, &tool, &src, &flags) {
                Ok(found) => {
                    attach(&mut program, &found);
                    format!("c2rust {version}")
                }
                Err(why) => {
                    program.notes.push(format!(
                        "c2rust가 실패해 기계 번역 참고 없이 진행합니다: {why}"
                    ));
                    format!("c2rust {version} (실패)")
                }
            }
        }
        None => {
            program.notes.push(
                "c2rust-transpile을 찾지 못해 기계 번역 참고 없이 진행합니다(RUSTPORT_C2RUST로 지정할 수 있습니다)"
                    .into(),
            );
            "c2rust 없음".into()
        }
    };
    program.frontend = format!("clang {clang_version}, {c2rust}");
    Ok((program, None))
}

/// Runs c2rust on the files with the same flags and cuts its output per
/// function: (file, C function name) to the function's Rust text.
fn machine_translations(
    runner: &Runner,
    tool: &Path,
    src: &Path,
    flags: &Flags,
) -> Result<BTreeMap<(String, String), String>, String> {
    let commands: Vec<Value> = flags
        .files
        .iter()
        .map(|file| {
            let mut arguments = vec!["cc".to_string()];
            arguments.extend(flags.args.iter().cloned());
            arguments.push("-c".into());
            arguments.push(file_arg(file).to_string_lossy().into_owned());
            serde_json::json!({
                "directory": src.to_string_lossy(),
                "file": src.join(file).to_string_lossy(),
                "arguments": arguments,
            })
        })
        .collect();
    let commands_path = runner.work.path().join("compile_commands.json");
    fs::write(
        &commands_path,
        serde_json::to_string(&commands).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    let out = runner.work.path().join("c2rust");
    let argv: Vec<OsString> = vec![
        tool.into(),
        commands_path.into(),
        "-o".into(),
        out.clone().into(),
        "--preserve-unused-functions".into(),
        "--disable-refactoring".into(),
        "--disable-rustfmt".into(),
        "--overwrite-existing".into(),
    ];
    let ran = runner
        .run(argv, runner.work.path(), src, VERSION_CAP * 16)
        .map_err(|e| e.message().to_string())?;
    if !ran.ok {
        return Err(format!(
            "종료 코드 {}: {}",
            ran.status,
            ran.stderr_tail.trim()
        ));
    }
    let mut found = BTreeMap::new();
    for file in &flags.files {
        let stem = file.strip_suffix(".c").unwrap_or(file);
        let rel = format!("src/{stem}.rs");
        let Ok(bytes) = fsutil::read_capped_below(&out, &rel, MAX_TRANSLATION_BYTES) else {
            continue;
        };
        let text = String::from_utf8_lossy(&bytes);
        for (name, code) in split_functions(&text) {
            found.insert((file.clone(), name), code);
        }
    }
    Ok(found)
}

/// The functions of a c2rust file by C name, as written. c2rust renames
/// `main` to `main_0` (its own `main` calls that).
pub fn split_functions(text: &str) -> Vec<(String, String)> {
    let Ok(file) = syn::parse_file(text) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for item in &file.items {
        let syn::Item::Fn(f) = item else { continue };
        let name = f.sig.ident.to_string();
        let span = syn::spanned::Spanned::span(item);
        let (Some(start), Some(end)) = (
            crate::skeleton::offset(text, span.start()),
            crate::skeleton::offset(text, span.end()),
        ) else {
            continue;
        };
        let Some(code) = text.get(start..end) else {
            continue;
        };
        let name = match name.as_str() {
            "main" => continue,
            "main_0" => "main".to_string(),
            _ => name,
        };
        if code.len() <= MAX_FUNCTION_TRANSLATION {
            out.push((name, code.to_string()));
        }
    }
    out
}

/// Puts each machine translation on the function it translates.
fn attach(program: &mut Program, found: &BTreeMap<(String, String), String>) {
    for module in &mut program.modules {
        for item in &mut module.items {
            if let ir::Item::Function(f) = item
                && let Some(code) = found.get(&(module.file.clone(), f.name.clone()))
            {
                f.machine_translation = Some(code.clone());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn build_flags_keep_what_changes_the_syntax_tree() {
        let build: Vec<String> = [
            "cc",
            "-std=c11",
            "-O2",
            "-Wall",
            "-DNDEBUG",
            "-D",
            "N=3",
            "-I{src}/inc",
            "-I",
            "{src}",
            "-o",
            "{bin}",
            "{src}/main.c",
            "{src}/lib/t.c",
            "-lm",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let flags = flags(Some(&build), Path::new("/x")).unwrap();
        assert_eq!(
            flags.args,
            [
                "-fsigned-char",
                "-std=c11",
                "-DNDEBUG",
                "-DN=3",
                "-Iinc",
                "-I."
            ]
        );
        assert_eq!(flags.files, ["main.c", "lib/t.c"]);
        for bad in [
            vec!["cc", "-I/usr/include/x", "{src}/a.c"],
            vec!["cc", "-I{src}/../x", "{src}/a.c"],
            vec!["cc", "/tmp/a.c"],
            vec!["cc", "-include", "x.h", "{src}/a.c"],
            vec!["cc", "-o", "{bin}"],
            vec!["cc", "-funsigned-char", "{src}/a.c"],
            vec!["cc", "{src}/a.c", "-fno-signed-char"],
        ] {
            let bad: Vec<String> = bad.iter().map(|s| s.to_string()).collect();
            assert!(flags_of(&bad).is_err(), "{bad:?}");
        }
    }

    /// Issue #192: gcc and clang read `--unsigned-char` as
    /// `-funsigned-char`, and a response file may hold it.
    #[test]
    fn every_spelling_of_an_unsigned_char_is_refused_with_its_reason() {
        for (flag, reason) in [
            ("--unsigned-char", "char에 부호가 있는 것으로 보고"),
            ("--no-signed-char", "char에 부호가 있는 것으로 보고"),
            ("@{src}/flags.txt", "응답 파일은 v1에서 받지 않습니다"),
            ("@flags", "응답 파일은 v1에서 받지 않습니다"),
        ] {
            for at in 1..=4 {
                let mut build = ["cc", "-o", "{bin}", "{src}/a.c"]
                    .map(String::from)
                    .to_vec();
                build.insert(at, flag.to_string());
                // After `-o` the word is a file name, but a response file is
                // read there too.
                if at == 2 && !flag.starts_with('@') {
                    continue;
                }
                let error = flags_of(&build).unwrap_err();
                assert_eq!(error.kind(), crate::error::ErrorKind::Usage, "{build:?}");
                let text = error.to_string();
                assert!(text.contains(reason) && text.contains(flag), "{text}");
            }
        }
        // The sign rustport gives `char` itself, and a file that only looks
        // like a response file.
        for fine in ["--signed-char", "{src}/@args.c"] {
            let build = ["cc", fine, "{src}/a.c"].map(String::from);
            assert!(flags_of(&build).is_ok(), "{fine}");
        }
    }

    /// Issues #295 and #343: the same flags by another name, with their value
    /// in the same word, or handed on to the compiler proper.
    #[test]
    fn a_refused_flag_is_refused_however_it_is_written() {
        const OUTSIDE: &str = "플래그는 v1에서 받지 않습니다";
        const SIGN: &str = "char에 부호가 있는 것으로 보고";
        const FOLDER: &str = "include 경로는 {src} 안만 받습니다";
        const UNSEEN: &str = "설정 파일은 v1에서 받지 않습니다";
        const NO_VALUE: &str = "뒤에 값이 없습니다";
        const TWO_WAYS: &str = "gcc와 clang이 다르게 읽습니다";
        for (flags, shown, reason) in [
            ("-Wp,-MD,a.d,-DA", "-Wp,-MD,a.d,-DA", TWO_WAYS),
            ("-Wp,-MMD,a.d,-MT,a.o,--std=c89", "-MMD 뒤의", TWO_WAYS),
            ("--include=m.h", "--include=m.h", OUTSIDE),
            ("--include m.h", "--include m.h", OUTSIDE),
            ("-includem.h", "-includem.h", OUTSIDE),
            ("--imacros=m.h", "--imacros=m.h", OUTSIDE),
            ("-imacrosm.h", "-imacrosm.h", OUTSIDE),
            ("-isystem{src}/inc", "-isystem{src}/inc", OUTSIDE),
            ("-iquote{src}/inc", "-iquote{src}/inc", OUTSIDE),
            ("-idirafter{src}/inc", "-idirafter{src}/inc", OUTSIDE),
            (
                "--include-directory-after={src}/inc",
                "after={src}/inc",
                OUTSIDE,
            ),
            ("-Wp,-include,m.h", "-Wp,-include,m.h", OUTSIDE),
            ("-Xclang -include -Xclang m.h", "-Xclang -include", OUTSIDE),
            (
                "-Xpreprocessor -imacros",
                "-Xpreprocessor -imacros",
                OUTSIDE,
            ),
            ("-Wp,-fno-signed-char", "-Wp,-fno-signed-char", SIGN),
            ("-Wp,-DA,-funsigned-char", "-Wp,-DA,-funsigned-char", SIGN),
            ("-Xclang -fno-signed-char", "-Xclang -fno-signed-char", SIGN),
            (
                "--include-directory=/usr/x",
                "--include-directory=/usr/x",
                FOLDER,
            ),
            (
                "--include-directory /usr/x",
                "--include-directory /usr/x",
                FOLDER,
            ),
            ("-I /usr/x", "-I /usr/x", FOLDER),
            ("-Wp,-I,{src}/../x", "-Wp,-I,{src}/../x", FOLDER),
            ("--config=./flags.cfg", "--config=./flags.cfg", UNSEEN),
            ("--config ./flags.cfg", "--config", UNSEEN),
        ] {
            let build: Vec<String> = format!("cc {flags} {{src}}/a.c")
                .split(' ')
                .map(String::from)
                .collect();
            let error = flags_of(&build).unwrap_err();
            assert_eq!(error.kind(), crate::error::ErrorKind::Usage, "{flags}");
            let text = error.to_string();
            assert!(text.contains(reason) && text.contains(shown), "{text}");
        }
        for (flags, shown) in [
            ("-D", "-D"),
            ("--define-macro", "--define-macro"),
            ("-Xclang", "-Xclang"),
            ("-Wp,-U", "-Wp,-U"),
            ("-Xpreprocessor -D", "-Xpreprocessor -D"),
        ] {
            let build: Vec<String> = format!("cc {{src}}/a.c {flags}")
                .split(' ')
                .map(String::from)
                .collect();
            let text = flags_of(&build).unwrap_err().to_string();
            assert!(text.contains(NO_VALUE) && text.contains(shown), "{text}");
        }
    }

    /// What is handed on stays so for the tools: the compiler has its own
    /// order for it. Anything else in it changes nothing the tools read.
    #[test]
    fn handed_on_flags_reach_the_tools_the_same_way() {
        for (flags, args) in [
            (
                "-Wp,-D_FORTIFY_SOURCE=2",
                vec!["-Xpreprocessor", "-D_FORTIFY_SOURCE=2"],
            ),
            ("-Wp,-MMD,{src}/a.d,-MT,b.c -Wp,", vec![]),
            (
                "-Xclang -DA -DB -Wp,-UC,-I,{src} -Xclang -std=c99",
                vec![
                    "-DB",
                    "-Xpreprocessor",
                    "-UC",
                    "-Xpreprocessor",
                    "-I.",
                    "-Xclang",
                    "-DA",
                    "-Xclang",
                    "-std=c99",
                ],
            ),
            ("-Xclang -disable-llvm-passes -Xpreprocessor -P", vec![]),
            (
                "--define-macro=A=--std=c89 --std c17",
                vec!["-DA=--std=c89", "-std=c17"],
            ),
            // Only the names themselves: these are other flags.
            ("--define-macros=A --includes=x --standard c11", vec![]),
        ] {
            let build: Vec<String> = format!("cc {flags} {{src}}/a.c")
                .split(' ')
                .map(String::from)
                .collect();
            let read = flags_of(&build).unwrap();
            assert_eq!(read.args[0], SIGNED_CHAR);
            assert_eq!(read.args[1..], args, "{flags}");
            assert_eq!(read.files, ["a.c"], "{flags}");
        }
    }

    #[test]
    fn openmp_is_noted_unless_its_own_flag_turns_it_off() {
        for (words, noted) in [
            ("-O2", None),
            ("-fopenmp", Some("-fopenmp를")),
            ("-fopenmp=libomp -O2", Some("-fopenmp=libomp를")),
            ("-fopenmp-simd", Some("-fopenmp-simd를")),
            ("-fopenmp -fno-openmp", None),
            ("-fno-openmp -fopenmp", Some("-fopenmp를")),
            ("-fopenmp -fno-openmp-simd", Some("-fopenmp를")),
            ("-fopenmp-simd -fno-openmp-simd", None),
            ("-fopenmp-simd -fno-openmp", Some("-fopenmp-simd를")),
        ] {
            let build: Vec<String> = format!("cc {words} {{src}}/a.c")
                .split(' ')
                .map(String::from)
                .collect();
            let note = openmp_note(&build);
            assert_eq!(note.is_some(), noted.is_some(), "{words}: {note:?}");
            assert!(note.unwrap_or_default().contains(noted.unwrap_or("")));
            // It stays out of what the tools get.
            assert!(!flags_of(&build).unwrap().args.concat().contains("openmp"));
        }
    }

    fn flags_of(build: &[String]) -> Result<Flags, Error> {
        flags(Some(build), Path::new("/x"))
    }

    #[test]
    fn c2rust_output_is_cut_per_function() {
        let text = "#![allow(dead_code)]\nextern \"C\" {\n    fn free(p: *mut u8);\n}\n#[no_mangle]\npub unsafe extern \"C\" fn sb_reset(mut sb: *mut u8) {\n    (*sb) = 0;\n}\nunsafe fn main_0(mut argc: i32) -> i32 {\n    return 0;\n}\npub fn main() {\n    unsafe { ::std::process::exit(main_0(0) as i32) }\n}\n";
        let found = split_functions(text);
        let names: Vec<&str> = found.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(names, ["sb_reset", "main"]);
        assert!(
            found[0]
                .1
                .starts_with("#[no_mangle]\npub unsafe extern \"C\" fn sb_reset")
        );
        assert!(found[0].1.ends_with('}'));
        assert!(found[1].1.contains("fn main_0"));
    }
}
