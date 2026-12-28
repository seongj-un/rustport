//! The `record`, `compare` and `convert` commands.

use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::fs::{self, File};
use std::io::Write;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use serde::Serialize;
use tempfile::TempDir;

use crate::crate_check::{self, CoreRuntime, Origin};
use crate::error::Error;
use crate::exec::{self, CaseError, Env, Jail, RunError, Spec, Stdin};
use crate::frontend_c::SIGNED_CHAR;
use crate::fsutil::{self, TREE_LIMITS};
use crate::lang::Lang;
use crate::outcome::{self, ExpectedError, Field, FileProblem, Mismatch};
use crate::partial::c::suggest::compiler;
use crate::sample::{self, Case, Sample};
use crate::sandbox::{self, Confinement, Isolation, Limits, Policy, Support};
use crate::text::{escape_controls, format_millis, millis, show_path, tail_lines};

/// Time limit of an original's `[original] build` command.
const ORIGINAL_BUILD_TIMEOUT: Duration = Duration::from_secs(300);
/// Time limit of `cargo build --release` for the Rust crate.
const RUST_BUILD_TIMEOUT: Duration = Duration::from_secs(900);
/// Build output kept for error messages.
const BUILD_OUTPUT_CAP: usize = 8 * 1024 * 1024;
/// Lines of build output shown when a build fails.
const BUILD_LOG_LINES: usize = 60;
/// Version of the `compare --json` report (`docs/samples.md`).
pub const SCHEMA_VERSION: u32 = 2;

/// Whether C's `char` has no sign on this machine unless the compiler is
/// told (aarch64).
const CHAR_HAS_NO_SIGN: bool = std::ffi::c_char::MIN == 0;

/// The original program, ready to run: `[original] run` with `{src}` and
/// `{bin}` filled in, how its cases run, and the temporary folder holding
/// the built binary.
pub struct Original {
    pub argv: Vec<OsString>,
    pub jail: Jail,
    _build: Option<TempDir>,
}

fn temp_dir(prefix: &str) -> Result<TempDir, Error> {
    fsutil::temp_dir(prefix)
        .map_err(|e| Error::failed(format!("임시 폴더를 만들지 못했습니다: {e}")))
}

/// Who wrote the code a command builds and runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trust {
    /// The sample and its own `reference-rust`: running a sample already
    /// means running its `sample.toml` commands.
    Sample,
    /// Any other crate (converter output, a user's project).
    Untrusted,
}

/// How a command runs programs (`docs/sandbox.md`): confined whenever the
/// kernel offers Landlock; unconfined only with `--no-sandbox`, or for the
/// sample's own code when Landlock is missing. Untrusted code without
/// Landlock is refused. Returns the isolation and a warning to show.
pub fn choose_isolation(
    support: &Support,
    no_sandbox: bool,
    trust: Trust,
) -> Result<(Isolation, Option<String>), Error> {
    if no_sandbox {
        return Ok((
            Isolation::Off,
            Some("경고: --no-sandbox: 격리 없이 실행합니다(자원 상한만 적용)".to_string()),
        ));
    }
    match (support, trust) {
        (Support::Landlock { abi }, _) => Ok((Isolation::Confined { abi: *abi }, None)),
        (Support::Missing(why), Trust::Sample) => Ok((
            Isolation::Off,
            Some(format!(
                "경고: 격리를 쓸 수 없어 샘플과 그 reference-rust를 격리 없이 실행합니다: {why}"
            )),
        )),
        (Support::Missing(why), Trust::Untrusted) => Err(Error::usage(format!(
            "격리를 쓸 수 없어 신뢰하지 않는 크레이트를 빌드하거나 실행하지 않습니다: {why}. 격리 없이 실행하려면 --no-sandbox를 주세요"
        ))),
    }
}

/// Whether `krate` is the sample's own `reference-rust` folder.
fn is_own_reference(sample_dir: &Path, krate: &Path) -> bool {
    match (sample_dir.canonicalize(), krate.canonicalize()) {
        (Ok(sample), Ok(krate)) => krate == sample.join("reference-rust"),
        _ => false,
    }
}

/// The options of `node` whose next word is a file that is not the script.
const NODE_FILE_OPTIONS: [&str; 7] = [
    "-r",
    "--require",
    "--import",
    "--loader",
    "--experimental-loader",
    "--env-file",
    "--env-file-if-exists",
];

/// The script `[original] run` hands its interpreter, with `{src}` at
/// `src`: the first word below `{src}/` that is not the file of an option
/// (`node --import {src}/hook.mjs {src}/main.ts`). `None` when `run` starts
/// what the build made: a source file it is given then is an argument.
pub(crate) fn run_script(run: &[String], src: &Path) -> Option<PathBuf> {
    let program = run.first()?;
    if program == "{bin}" {
        return None;
    }
    let node = Path::new(program).file_name() == Some(OsStr::new("node"));
    let mut words = run.iter();
    while let Some(word) = words.next() {
        if node && NODE_FILE_OPTIONS.contains(&word.as_str()) {
            words.next();
        } else if let Some(script) = word.strip_prefix("{src}/") {
            return Some(src.join(script));
        }
    }
    None
}

/// How the original's cases run: the system folders, its program and
/// installation, the sample `src/`, and the built binary's folder. The
/// Python type observer runs the same way and also reads its own folder
/// (`extra_read`).
pub(crate) fn original_jail(
    isolation: Isolation,
    argv: &[OsString],
    src: &Path,
    bin_dir: Option<&Path>,
    extra_read: Option<&Path>,
) -> Jail {
    let mut policy = original_policy(&sandbox::host_path(), argv, src);
    if let Some(dir) = bin_dir {
        policy.read_exec(dir);
    }
    if let Some(dir) = extra_read {
        policy.read(dir);
    }
    Jail::new(isolation, policy)
}

/// What every command of an original may read: the system folders, the
/// folders of `path` (its `PATH`), the sample's `src`, and the installation
/// of the program the command starts with.
fn original_policy(path: &OsStr, argv: &[OsString], src: &Path) -> Policy {
    let mut policy = Policy::base(Some(path));
    policy.read(src);
    if let Some(program) = argv.first() {
        policy.program(Some(path), program);
    }
    policy
}

/// What an original's build command may read. A Kotlin build may also read
/// and run the installation of the `java` on `path`: `kotlinc` is a script
/// that starts it, and only the first word's installation is open otherwise
/// (docs/sandbox.md "JVM"). No other build and no case gets it.
fn build_policy(lang: Lang, path: &OsStr, argv: &[OsString], src: &Path) -> Policy {
    let mut policy = original_policy(path, argv, src);
    if lang == Lang::Kotlin {
        policy.program(Some(path), OsStr::new("java"));
    }
    policy
}

/// The words of a build command as rustport runs it: a C compiler gets
/// [`SIGNED_CHAR`] in front of the command's own flags, which so keep the
/// last word (`-funsigned-char`). None when the command is C's and has no
/// place for it (`make`, a script) nor names the flag itself.
fn with_signed_char(lang: Lang, build: &[String]) -> Option<Vec<String>> {
    let mut words = build.to_vec();
    if lang == Lang::C && !build.iter().any(|word| word == SIGNED_CHAR) {
        compiler(build)?;
        words.insert(1, SIGNED_CHAR.to_string());
    }
    Some(words)
}

/// Builds the original once (when the sample has a build command) into a
/// temporary folder, with the same clean environment cases get, the build
/// resource limits and write access to that folder only.
pub fn prepare_original(sample: &Sample, isolation: Isolation) -> Result<Original, Error> {
    build_original(sample, isolation, &sample.src_dir(), &[])
}

/// [`prepare_original`] from the source folder `src` (`{src}` in the
/// commands), with `extra` after the build command's arguments: the C
/// partial conversion builds a rewritten copy so (docs/partial.md "C").
/// A file `extra` names must be in `src` (the build reads only it).
pub fn build_original(
    sample: &Sample,
    isolation: Isolation,
    src: &Path,
    extra: &[OsString],
) -> Result<Original, Error> {
    let src = src.to_path_buf();
    let Some(build) = &sample.build else {
        let argv = sample::expand(&sample.run, &src, None);
        return Ok(Original {
            jail: original_jail(isolation, &argv, &src, None, None)
                .script(run_script(&sample.run, &src)),
            argv,
            _build: None,
        });
    };
    let dir = temp_dir("rustport-original-")?;
    let bin_dir = dir.path().join("bin");
    let home = dir.path().join("home");
    let tmp = dir.path().join("tmp");
    for folder in [&bin_dir, &home, &tmp] {
        fs::create_dir(folder)
            .map_err(|e| Error::failed(format!("임시 폴더를 만들지 못했습니다: {e}")))?;
    }
    let bin = bin_dir.join(&sample.name);
    let words = with_signed_char(sample.lang, build);
    if words.is_none() && CHAR_HAS_NO_SIGN {
        note!(
            "경고: [original] build가 cc, gcc, clang을 바로 부르지 않아 {SIGNED_CHAR}를 더하지 못했습니다. 이 컴퓨터의 C는 char에 부호가 없어 x86_64와 결과가 다를 수 있습니다. 빌드가 이 플래그를 쓰게 해 주세요(docs/convert-c.md)"
        );
    }
    let mut argv = sample::expand(words.as_deref().unwrap_or(build), &src, Some(&bin));
    argv.extend(extra.iter().cloned());
    let policy = build_policy(sample.lang, &sandbox::host_path(), &argv, &src);
    let confine = Jail::new(isolation, policy)
        .confine(&[dir.path()])
        .map_err(|e| Error::failed(e.to_string()))?;
    // A Go build gets the Go settings of every Go toolchain run, its caches
    // in the build's own temporary folder.
    let extra = match sample.lang {
        Lang::Go => exec::go_env(&tmp),
        _ => BTreeMap::new(),
    };
    let spec = Spec {
        argv,
        cwd: dir.path().to_path_buf(),
        env: Env::Clean(exec::case_env(&home, &tmp, &extra)),
        stdin: Stdin::Null,
        timeout: ORIGINAL_BUILD_TIMEOUT,
        output_cap: BUILD_OUTPUT_CAP,
        limits: Some(Limits::BUILD),
        confine,
    };
    let output = exec::run(&spec)
        .map_err(|e| Error::failed(format!("원본 빌드 명령이 끝나지 않았습니다: {e}")))?;
    if !output.status.success() {
        let mut log = output.stderr;
        log.extend_from_slice(&output.stdout);
        return Err(Error::failed(format!(
            "원본 빌드에 실패했습니다(종료 코드 {})",
            exec::describe_status(&output.status)
        ))
        .with_log(tail_lines(&log, BUILD_LOG_LINES)));
    }
    let argv = sample::expand(&sample.run, &src, Some(&bin));
    let mut jail = original_jail(isolation, &argv, &src, Some(&bin_dir), None)
        .script(run_script(&sample.run, &src));
    // An interpreter or another tool that `run` starts keeps its own name.
    if sample.run.first().is_some_and(|word| word == "{bin}") {
        jail = jail.named(&sample.name);
    }
    Ok(Original {
        jail,
        argv,
        _build: Some(dir),
    })
}

/// A built Rust binary, how its cases run (the system folders and the
/// binary itself), and the folders and lock it depends on.
pub struct RustBinary {
    pub path: PathBuf,
    pub jail: Jail,
    _copy: TempDir,
    _target: Option<TempDir>,
    _lock: Option<File>,
}

impl RustBinary {
    /// Its cases run with `name` as `argv[0]`, as the original's do
    /// ([`Jail::named`]).
    pub fn named(mut self, name: &str) -> RustBinary {
        self.jail = self.jail.named(name);
        self
    }
}

fn check_crate_dir(dir: &Path) -> Result<(), Error> {
    if !dir.is_dir() {
        return Err(Error::usage(format!(
            "Rust 크레이트 폴더가 없습니다: {}",
            show_path(dir)
        )));
    }
    if !dir.join("Cargo.toml").is_file() {
        return Err(Error::usage(format!(
            "Rust 크레이트 폴더에 Cargo.toml 파일이 없습니다: {}",
            show_path(dir)
        )));
    }
    Ok(())
}

/// The cache directory tag cargo puts in a target folder it creates. Since
/// rustport creates and locks the folder first, it writes the tag itself;
/// cargo refuses `cargo clean` in a folder without it.
const CACHEDIR_TAG: &str = "Signature: 8a477f597d28d172789f06886806bc55\n\
# This file is a cache directory tag created by rustport for cargo builds.\n\
# For information about cache directory tags see https://bford.info/cachedir/\n";

/// Makes `--target-dir` usable: an absolute path (cargo and the cases run in
/// other folders) to a folder marked with `CACHEDIR.TAG`. A new or empty folder
/// gets the tag, as does one cargo already built in (`.rustc_info.json`); any
/// other non-empty folder is refused, so a wrong path never gets cleaned.
/// A `release` in it that is not a real folder is refused too: cargo would
/// write, and rustport would delete and run, wherever a link there points.
pub fn prepare_target_dir(dir: &Path) -> Result<PathBuf, Error> {
    let fail = |e: std::io::Error| {
        Error::failed(format!(
            "--target-dir 폴더를 준비하지 못했습니다: {}: {e}",
            show_path(dir)
        ))
    };
    let dir = std::path::absolute(dir).map_err(fail)?;
    if fs::symlink_metadata(dir.join("release")).is_ok_and(|meta| !meta.is_dir()) {
        return Err(Error::usage(format!(
            "--target-dir 폴더의 release가 폴더가 아닙니다(링크 불가). 새 경로나 빈 폴더를 주세요: {}",
            show_path(&dir)
        )));
    }
    let tag = dir.join("CACHEDIR.TAG");
    let tag_refused = || {
        Error::usage(format!(
            "--target-dir 폴더의 CACHEDIR.TAG가 일반 파일이 아닙니다(링크 불가). 새 경로나 빈 폴더를 주세요: {}",
            show_path(&dir)
        ))
    };
    match fs::symlink_metadata(&tag) {
        Ok(meta) if meta.is_file() => return Ok(dir),
        Ok(_) => return Err(tag_refused()),
        Err(e)
            if matches!(
                e.kind(),
                std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
            ) => {}
        Err(e) => return Err(fail(e)),
    }
    match fs::symlink_metadata(&dir) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            fs::create_dir_all(&dir).map_err(fail)?;
        }
        Err(e) => return Err(fail(e)),
        Ok(meta) if !meta.is_dir() => {
            return Err(Error::usage(format!(
                "--target-dir 경로가 폴더가 아닙니다: {}",
                show_path(&dir)
            )));
        }
        Ok(_) => {
            let names: Vec<OsString> = fs::read_dir(&dir)
                .map_err(fail)?
                .filter_map(|entry| entry.ok().map(|e| e.file_name()))
                .filter(|name| name != ".rustport.lock")
                .collect();
            if !may_become_target_dir(&names, &tag) {
                return Err(Error::usage(format!(
                    "--target-dir 폴더가 비어 있지 않은데 cargo 빌드 폴더도 아닙니다(CACHEDIR.TAG 없음). 새 경로나 빈 폴더를 주세요: {}",
                    show_path(&dir)
                )));
            }
        }
    }
    // `create_new` never writes through a link put there meanwhile; a tag
    // another rustport wrote at the same moment is as good as ours.
    match File::options().write(true).create_new(true).open(&tag) {
        Ok(mut file) => file.write_all(CACHEDIR_TAG.as_bytes()).map_err(fail)?,
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
            if !fs::symlink_metadata(&tag).is_ok_and(|m| m.is_file()) {
                return Err(tag_refused());
            }
        }
        Err(e) => return Err(fail(e)),
    }
    Ok(dir)
}

/// Whether a folder with these entries (the lock file left out) may become
/// a build folder: it is empty, it is a cargo build folder already, or it
/// has been tagged since the caller looked for the tag. The last is another
/// rustport given the same new folder at the same moment: the folder is
/// then what that first look accepts.
fn may_become_target_dir(names: &[OsString], tag: &Path) -> bool {
    names.is_empty()
        || names.iter().any(|name| name == ".rustc_info.json")
        || fs::symlink_metadata(tag).is_ok_and(|m| m.is_file())
}

/// Host variables cargo gets: only those that locate the Rust installation
/// and the job count. Every other host value stays out, because
/// `env!`/`option_env!` (and build scripts) would bake it into the binary.
const CARGO_ENV_PASS: &[&str] = &[
    "HOME",
    "CARGO_HOME",
    "RUSTUP_HOME",
    "RUSTUP_TOOLCHAIN",
    "CARGO_BUILD_JOBS",
];

/// The clean environment of every cargo run (`docs/sandbox.md`).
fn cargo_env(tmp: &Path) -> Vec<(OsString, OsString)> {
    let mut env: Vec<(OsString, OsString)> = vec![
        ("PATH".into(), sandbox::host_path()),
        ("LC_ALL".into(), "C.UTF-8".into()),
        ("TMPDIR".into(), tmp.into()),
        // An empty value turns off a compiler wrapper (sccache) from the
        // user's cargo settings: it would talk to a server outside the sandbox.
        ("RUSTC_WRAPPER".into(), OsString::new()),
    ];
    for name in CARGO_ENV_PASS {
        if let Some(value) = std::env::var_os(name) {
            env.push(((*name).into(), value));
        }
    }
    env
}

/// `cargo <args>` run in `cwd` with the clean cargo environment, the build
/// resource limits and `confine`.
pub(crate) fn cargo_spec(
    args: Vec<OsString>,
    cwd: &Path,
    tmp: &Path,
    confine: Option<Arc<Confinement>>,
) -> Spec {
    let mut argv: Vec<OsString> = vec!["cargo".into()];
    argv.extend(args);
    Spec {
        argv,
        cwd: cwd.to_path_buf(),
        env: Env::Clean(cargo_env(tmp)),
        stdin: Stdin::Null,
        timeout: RUST_BUILD_TIMEOUT,
        output_cap: BUILD_OUTPUT_CAP,
        limits: Some(Limits::BUILD),
        confine,
    }
}

/// Runs a cargo step and turns a failure into an error with cargo's output.
pub(crate) fn cargo_step(spec: &Spec, what: &str) -> Result<(), Error> {
    cargo_step_stdout(spec, what)?.map_err(|(error, _)| error)
}

/// [`cargo_step`] for a caller that reads what cargo printed
/// (`--message-format=json`): a step that ran and failed gives its error
/// together with cargo's stdout. A step that did not end (a time limit, a
/// spawn failure) is the outer error, as in [`cargo_step`].
pub(crate) fn cargo_step_stdout(
    spec: &Spec,
    what: &str,
) -> Result<Result<(), (Error, Vec<u8>)>, Error> {
    let output = exec::run(spec)
        .map_err(|e| Error::failed(format!("{what}이(가) 끝나지 않았습니다: {e}")))?;
    if output.status.success() {
        return Ok(Ok(()));
    }
    let error = Error::failed(format!(
        "{what}에 실패했습니다(cargo 종료 코드 {})",
        exec::describe_status(&output.status)
    ))
    .with_log(tail_lines(&output.stderr, BUILD_LOG_LINES));
    Ok(Err((error, output.stdout)))
}

/// Adds an empty `[workspace]` table to the copied manifest when it has
/// none, so cargo treats the copy as its own workspace root instead of
/// looking for a workspace `Cargo.toml` in the folders above it.
pub(crate) fn make_workspace_root(manifest: &Path) -> Result<(), Error> {
    let text = sample::read_toml(manifest, "Cargo.toml").map_err(|e| Error::failed(e.message()))?;
    let table: toml::Table = sample::parse_toml(manifest, &text, "Cargo.toml")
        .map_err(|e| Error::failed(e.message()))?;
    if table.contains_key("workspace") {
        return Ok(());
    }
    let mut text = text;
    if !text.ends_with('\n') {
        text.push('\n');
    }
    text.push_str("\n[workspace]\n");
    fs::write(manifest, text).map_err(|e| {
        Error::failed(format!(
            "Cargo.toml 사본을 고치지 못했습니다: {}: {e}",
            show_path(manifest)
        ))
    })
}

/// The `[package] name` of a crate manifest.
fn package_name(manifest: &Path) -> Result<String, Error> {
    #[derive(serde::Deserialize)]
    struct Manifest {
        package: Option<Package>,
    }
    #[derive(serde::Deserialize)]
    struct Package {
        name: String,
    }
    let text = sample::read_toml(manifest, "Cargo.toml").map_err(|e| Error::failed(e.message()))?;
    let parsed: Manifest = sample::parse_toml(manifest, &text, "Cargo.toml")
        .map_err(|e| Error::failed(e.message()))?;
    parsed.package.map(|p| p.name).ok_or_else(|| {
        Error::failed(format!(
            "Cargo.toml에 [package] name 값이 없습니다: {}",
            show_path(manifest)
        ))
    })
}

/// Builds the crate with `cargo build --release` from a temporary copy (so no
/// `Cargo.lock` or `target/` lands in the crate folder) into `target_dir`, or
/// into a fresh temporary folder when none is given.
///
/// Outside the sandbox cargo only writes `Cargo.lock` when the crate has none
/// and downloads dependencies (`cargo fetch`); no crate code runs then. The
/// build itself runs confined, offline and locked (`--frozen`), with read
/// access to the copy and the Rust installation and write access to the
/// target folder and a temporary folder only.
///
/// A given target folder is reused for dependency builds and locked for the
/// whole compare, so two compares never share it at once. Every copy of a
/// package with the same name builds to the same place there, and cargo judges
/// freshness by file times, so the package's own outputs are cleaned first:
/// the binary that runs is always built from this crate.
fn build_rust(
    crate_dir: &Path,
    target_dir: Option<&Path>,
    bin: &str,
    isolation: Isolation,
) -> Result<RustBinary, BuildFailure> {
    let prepared = prepare_build(crate_dir, target_dir, isolation, Origin::Given)?;
    prepared.build(crate_dir, bin, BuildOptions::default())
}

/// How [`PreparedBuild::build`] runs cargo.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BuildOptions {
    /// `cargo check` instead of `cargo build --release`; there is no binary.
    pub check: bool,
    /// `--message-format json`: a failure keeps cargo's messages in
    /// [`BuildFailure::messages`].
    pub json_messages: bool,
}

/// A crate copied, checked and with its dependencies downloaded, ready for
/// the confined cargo run.
pub struct PreparedBuild {
    work: TempDir,
    copy: PathBuf,
    tmp: PathBuf,
    target: PathBuf,
    target_tmp: Option<TempDir>,
    lock: Option<File>,
    manifest: PathBuf,
    confine: Option<Arc<Confinement>>,
    isolation: Isolation,
    /// `unsafe` keywords the pre-build check counted.
    pub unsafe_count: usize,
}

/// [`prepare_build`] for a crate `convert` wrote from a program whose
/// language has `runtime` ([`crate::skeleton::Skeleton::runtime`]): every
/// build of a conversion goes through here, so the crate check applies the
/// rules for converted crates (no `fs` outside the runtime files, which are
/// that language's only and as rustport writes them, issue #101).
pub fn prepare_converted_build(
    crate_dir: &Path,
    target_dir: Option<&Path>,
    isolation: Isolation,
    runtime: CoreRuntime,
) -> Result<PreparedBuild, BuildFailure> {
    prepare_build(crate_dir, target_dir, isolation, Origin::Converted(runtime))
}

/// Removes `release/<name>` of an earlier build from the build folder,
/// through no link: a `release` put there as a link is an error, and
/// nothing is removed where it points.
pub(crate) fn remove_built(target: &Path, name: &str) -> Result<(), Error> {
    match fsutil::remove_file_below(target, &format!("release/{name}")) {
        Ok(_) => Ok(()),
        Err(e) => Err(Error::failed(format!(
            "이전 빌드 결과를 지우지 못했습니다: {}: {e}",
            show_path(&target.join("release").join(name))
        ))),
    }
}

/// Takes the lock of a `--target-dir` folder: one build at a time in it.
/// Every command that builds in such a folder locks it through here.
pub(crate) fn lock_target_dir(dir: &Path) -> Result<File, Error> {
    let fail = |e: std::io::Error| {
        Error::failed(format!(
            "--target-dir 폴더를 잠그지 못했습니다: {}: {e}",
            show_path(dir)
        ))
    };
    // `O_NOFOLLOW`: a lock name that is a link is an error, not a file
    // made or locked wherever it points.
    let lock = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(dir.join(".rustport.lock"))
        .map_err(fail)?;
    lock.lock().map_err(fail)?;
    Ok(lock)
}

/// Copies the crate, checks the copy (by the rules for `origin`), writes
/// `Cargo.lock` and downloads the dependencies outside the sandbox (no
/// crate code runs), and prepares the confinement of the build (see
/// [`build_rust`]).
pub fn prepare_build(
    crate_dir: &Path,
    target_dir: Option<&Path>,
    isolation: Isolation,
    origin: Origin,
) -> Result<PreparedBuild, BuildFailure> {
    let (target, target_tmp, lock) = match target_dir {
        Some(dir) => {
            let lock = lock_target_dir(dir)?;
            (dir.to_path_buf(), None, Some(lock))
        }
        None => {
            let tmp = temp_dir("rustport-target-")?;
            (tmp.path().to_path_buf(), Some(tmp), None)
        }
    };
    // Copy only once the target folder is ours, so no other build lands
    // between the copy and the build.
    let work = temp_dir("rustport-crate-")?;
    let copy = work.path().join("crate");
    let tmp = work.path().join("tmp");
    fs::create_dir(&tmp)
        .map_err(|e| Error::failed(format!("임시 폴더를 만들지 못했습니다: {e}")))?;
    fsutil::copy_tree(crate_dir, &copy, TREE_LIMITS, &["target", ".git"]).map_err(|e| {
        Error::failed(format!(
            "Rust 크레이트를 임시 폴더로 복사하지 못했습니다: {e}"
        ))
    })?;
    // The copy is what gets built, so the copy is what gets checked.
    let checked = crate_check::check(&copy, origin).map_err(|problems| {
        Error::failed(format!(
            "Rust 크레이트를 빌드하지 않았습니다: 빌드 전 검사에서 허용하지 않는 내용이 {}개 나왔습니다(docs/sandbox.md): {}",
            problems.len(),
            show_path(crate_dir)
        ))
        .with_log(problems.join("\n"))
    })
    .map_err(|error| BuildFailure::new(ErrorReason::CrateRefused, error))?;
    let manifest = copy.join("Cargo.toml");
    make_workspace_root(&manifest)?;
    let manifest_args = || -> Vec<OsString> {
        vec![
            "--color".into(),
            "never".into(),
            "--manifest-path".into(),
            manifest.clone().into(),
        ]
    };

    // Unconfined, no crate code: the lock file and the downloads.
    if !copy.join("Cargo.lock").exists() {
        let mut offline: Vec<OsString> = vec!["generate-lockfile".into(), "--offline".into()];
        offline.extend(manifest_args());
        if cargo_step(&cargo_spec(offline, &copy, &tmp, None), "Cargo.lock 만들기").is_err() {
            let mut online: Vec<OsString> = vec!["generate-lockfile".into()];
            online.extend(manifest_args());
            cargo_step(&cargo_spec(online, &copy, &tmp, None), "Cargo.lock 만들기")
                .map_err(BuildFailure::build)?;
        }
    }
    if !checked.dependencies.is_empty() {
        let mut fetch: Vec<OsString> = vec!["fetch".into(), "--locked".into()];
        fetch.extend(manifest_args());
        cargo_step(
            &cargo_spec(fetch, &copy, &tmp, None),
            "의존성 내려받기(cargo fetch)",
        )
        .map_err(BuildFailure::build)?;
    }

    // Confined: cleaning and building.
    let (cargo_home, rustup_home) = sandbox::rust_homes();
    let path_var = sandbox::host_path();
    let mut policy = Policy::base(Some(&path_var));
    policy.read(&copy);
    policy.program(Some(&path_var), "cargo".as_ref());
    if let (Some(cargo_home), Some(rustup_home)) = (&cargo_home, &rustup_home) {
        policy.toolchain(cargo_home, rustup_home);
    }
    let confine = Jail::new(isolation, policy)
        .confine(&[&target, &tmp])
        .map_err(|e| Error::failed(e.to_string()))?;
    Ok(PreparedBuild {
        work,
        copy,
        tmp,
        target,
        target_tmp,
        lock,
        manifest,
        confine,
        isolation,
        unsafe_count: checked.unsafe_count,
    })
}

impl PreparedBuild {
    /// Removes the earlier binary, cleans the package's earlier outputs
    /// (with a given target folder) and runs `cargo build --release` (or
    /// `cargo check`) confined.
    pub fn build(
        self,
        crate_dir: &Path,
        bin: &str,
        options: BuildOptions,
    ) -> Result<RustBinary, BuildFailure> {
        let PreparedBuild {
            work,
            copy,
            tmp,
            target,
            target_tmp,
            lock,
            manifest,
            confine,
            isolation,
            unsafe_count: _,
        } = self;
        // No --quiet: it also hides cargo's own error messages.
        let mut common: Vec<OsString> = vec!["--release".into(), "--frozen".into()];
        common.extend([
            "--color".into(),
            "never".into(),
            "--manifest-path".into(),
            manifest.clone().into(),
        ]);
        common.extend(["--target-dir".into(), target.clone().into()]);
        // A crate whose binary has another name must not find an earlier
        // crate's binary under this name. First of all, before cargo is
        // given the folder: this removal goes through no link, so a
        // `release` that became a link since `prepare_target_dir` looked
        // stops the build here, and `cargo clean` below, which would
        // follow it, does not run. Done again right before `cargo build`,
        // for a `release` that became a link while `cargo clean` ran.
        remove_built(&target, bin)?;
        if target_tmp.is_none() {
            let mut args: Vec<OsString> =
                vec!["clean".into(), "-p".into(), package_name(&manifest)?.into()];
            args.extend(common.iter().cloned());
            let output =
                exec::run(&cargo_spec(args, &copy, &tmp, confine.clone())).map_err(|e| {
                    BuildFailure::build(Error::failed(format!(
                        "cargo clean이 끝나지 않았습니다: {e}"
                    )))
                })?;
            if !output.status.success() {
                return Err(BuildFailure::build(
                    Error::failed(format!(
                        "이전 빌드 결과를 지우지 못했습니다(cargo clean 종료 코드 {}): {}",
                        exec::describe_status(&output.status),
                        show_path(&target)
                    ))
                    .with_log(tail_lines(&output.stderr, BUILD_LOG_LINES)),
                ));
            }
        }
        let mut args: Vec<OsString> = vec![if options.check { "check" } else { "build" }.into()];
        args.extend(common);
        if options.json_messages {
            args.push("--message-format=json".into());
        }
        let spec = cargo_spec(args, &copy, &tmp, confine);
        remove_built(&target, bin)?;
        let path = target.join("release").join(bin);
        let what = if options.check {
            "cargo check"
        } else {
            "cargo build"
        };
        let output = exec::run(&spec).map_err(|e| {
            BuildFailure::build(Error::failed(format!(
                "{what}이(가) 끝나지 않았습니다: {e}"
            )))
        })?;
        if !output.status.success() {
            let mut failure = BuildFailure::build(
                Error::failed(format!(
                    "Rust 크레이트 빌드에 실패했습니다({what} 종료 코드 {}): {}",
                    exec::describe_status(&output.status),
                    show_path(crate_dir)
                ))
                .with_log(tail_lines(&output.stderr, BUILD_LOG_LINES)),
            );
            failure.messages = output.stdout;
            return Err(failure);
        }
        if !options.check && !path.is_file() {
            return Err(BuildFailure::build(Error::failed(format!(
                "빌드 결과에 실행 파일이 없습니다: {} (sample.toml의 [rust] bin 값과 크레이트의 바이너리 이름을 확인하세요)",
                show_path(&path)
            ))));
        }
        let path_var = sandbox::host_path();
        let mut policy = Policy::base(Some(&path_var));
        policy.read_exec(&path);
        Ok(RustBinary {
            jail: Jail::new(isolation, policy),
            path,
            _copy: work,
            _target: target_tmp,
            _lock: lock,
        })
    }
}

/// Labels of the two sides in a list of differences.
struct Sides {
    expected: &'static str,
    actual: &'static str,
}

const VS_EXPECTED: Sides = Sides {
    expected: "기대",
    actual: "실제",
};
const VS_FIRST_RUN: Sides = Sides {
    expected: "첫 실행",
    actual: "두 번째 실행",
};
const VS_STORED: Sides = Sides {
    expected: "저장된 기대",
    actual: "지금 원본",
};

fn print_mismatches(mismatches: &[Mismatch], sides: &Sides) {
    for m in mismatches {
        let name = match &m.path {
            Some(path) => format!("file {}", crate::text::escape_controls(path)),
            None => m.field.as_str().to_string(),
        };
        match (m.field, m.problem) {
            (Field::ExitCode, _) => say!(
                "      exit_code: {} {}, {} {}",
                sides.expected,
                m.expected.as_deref().unwrap_or("?"),
                sides.actual,
                m.actual.as_deref().unwrap_or("?")
            ),
            (_, Some(FileProblem::Missing)) => say!(
                "      {name}: {}에는 있지만 {}에는 생기지 않았습니다",
                sides.expected,
                sides.actual
            ),
            (_, Some(FileProblem::Unexpected)) => {
                say!(
                    "      {name}: {}에서만 생기거나 바뀐 파일입니다",
                    sides.actual
                )
            }
            (_, Some(FileProblem::NotDeleted)) => say!(
                "      {name}: {}에서는 지워졌지만 {}에서는 남아 있습니다",
                sides.expected,
                sides.actual
            ),
            (_, Some(FileProblem::WronglyDeleted)) => {
                say!("      {name}: {}에서만 지워졌습니다", sides.actual)
            }
            (_, Some(FileProblem::Mode)) => say!(
                "      {name}: 권한 비트가 다릅니다. {} {}, {} {}",
                sides.expected,
                m.expected.as_deref().unwrap_or("(바꾸지 않음)"),
                sides.actual,
                m.actual.as_deref().unwrap_or("(바꾸지 않음)")
            ),
            _ => {
                say!(
                    "      {name}: {}번째 줄부터 다릅니다",
                    m.first_diff_line.unwrap_or(0)
                );
                say!(
                    "        {}: {}",
                    sides.expected,
                    m.expected.as_deref().unwrap_or("(줄 없음)")
                );
                say!(
                    "        {}: {}",
                    sides.actual,
                    m.actual.as_deref().unwrap_or("(줄 없음)")
                );
            }
        }
    }
}

/// `record`: runs the original on every case. Without `check`, runs each case
/// twice and writes `expected/` only when both runs agree. With `check`,
/// writes nothing and compares one run against the stored `expected/`.
/// Returns whether every case succeeded.
pub fn record(sample_dir: &Path, check: bool, no_sandbox: bool) -> Result<bool, Error> {
    let sample = sample::load(sample_dir)?;
    let (isolation, warning) = choose_isolation(sandbox::support(), no_sandbox, Trust::Sample)?;
    if let Some(warning) = warning {
        note!("{warning}");
    }
    let original = prepare_original(&sample, isolation)?;
    say!(
        "샘플: {} ({}), 케이스 {}개, {}",
        sample.name,
        sample.lang,
        sample.cases.len(),
        if check {
            "저장된 기대 결과와 비교합니다"
        } else {
            "기대 결과를 기록합니다"
        }
    );
    say!("격리: {isolation}");
    let src = sample.src_dir();
    let mut good = 0;
    let mut suspects = Vec::new();
    let mut local = Vec::new();
    for case in &sample.cases {
        let ok = if check {
            check_case(case, &original, &mut suspects)
        } else {
            record_case(case, &original, &src, &mut suspects, &mut local)?
        };
        if ok {
            good += 1;
        }
    }
    let total = sample.cases.len();
    if check {
        say!("결과: {good}/{total} 케이스가 저장된 기대 결과와 같습니다");
    } else {
        say!("결과: {good}/{total} 케이스를 기록했습니다");
    }
    if !suspects.is_empty() {
        note!(
            "rustport: 경고: 원본 출력에 권한 거절(Permission denied, Operation not permitted)이나 SIGXFSZ 종료가 있습니다. 격리나 자원 상한 때문일 수 있으니 기대 결과를 확인하세요: {}",
            suspects.join(", ")
        );
    }
    if !local.is_empty() {
        note!(
            "rustport: 경고: 기록한 결과에 이 컴퓨터의 소스 폴더 경로가 있습니다. 다른 컴퓨터에서는 다르게 나오니 기대 결과를 확인하세요: {}",
            local.join(", ")
        );
    }
    Ok(good == total)
}

/// Whether what a case shows has the path of `folder` in it, another one on
/// every machine (issue #225).
fn names_folder(observed: &outcome::Observed, folder: &Path) -> bool {
    let folder = folder.as_os_str().as_bytes();
    [&observed.stdout, &observed.stderr]
        .into_iter()
        .chain(observed.files.values())
        .any(|text| text.windows(folder.len()).any(|part| part == folder))
}

/// Whether a run's result looks like the sandbox or a resource limit got in
/// its way rather than the program's own behavior: a refusal message on
/// either stream, or an end by `SIGXFSZ`. Such a result would become the
/// expected one without anyone noticing.
fn looks_confined(observed: &outcome::Observed) -> bool {
    [&observed.stdout, &observed.stderr]
        .iter()
        .any(|stream| mentions_refusal(stream))
        || observed.exit == format!("signal {}", libc::SIGXFSZ)
}

/// A refusal in any wording: C, Python and Rust write `Permission denied`
/// and `Operation not permitted`, Node (libuv) writes them in lower case
/// after the error code (`EACCES: permission denied, open ...`, `kill
/// EPERM`).
fn mentions_refusal(text: &[u8]) -> bool {
    let has = |needle: &[u8]| text.windows(needle.len()).any(|w| w == needle);
    let has_folded = |needle: &[u8]| {
        text.windows(needle.len())
            .any(|w| w.eq_ignore_ascii_case(needle))
    };
    has_folded(b"permission denied")
        || has_folded(b"operation not permitted")
        || has(b"EACCES")
        || has(b"EPERM")
}

fn check_case(case: &Case, original: &Original, suspects: &mut Vec<String>) -> bool {
    let expected = match outcome::read_expected(case) {
        Ok(expected) => expected,
        Err(e) => {
            say!("오류  {}  {e}", case.name);
            return false;
        }
    };
    match exec::run_case(&original.argv, case, &original.jail) {
        Ok((observed, time)) => {
            if looks_confined(&observed) {
                suspects.push(case.name.clone());
            }
            let mismatches = outcome::compare(&expected, &observed, case.stderr);
            if !mismatches.is_empty() {
                say!("다름  {:<24} 원본 {}", case.name, format_millis(time));
                print_mismatches(&mismatches, &VS_STORED);
                return false;
            }
            if let Some(differs) = requested_modes_differ(case, original) {
                say!("다름  {:<24} 원본 {}", case.name, format_millis(time));
                say!("      {differs}");
                return false;
            }
            say!("일치  {:<24} 원본 {}", case.name, format_millis(time));
            true
        }
        Err(e) => {
            say!("오류  {}  원본을 실행하지 못했습니다: {e}", case.name);
            false
        }
    }
}

/// `record --check` of [`outcome::REQUESTED_MODES_FILE`]: when the case
/// has one, a run with umask 0 must make the same bits. What differs, as a
/// line to show, or `None` when it matches or was not recorded.
fn requested_modes_differ(case: &Case, original: &Original) -> Option<String> {
    let stored = match outcome::read_requested_modes(case) {
        Ok(Some(stored)) => stored,
        Ok(None) => return None,
        Err(e) => return Some(e.to_string()),
    };
    match exec::requested_modes(&original.argv, case, &original.jail) {
        Ok(run) if run == stored => None,
        Ok(run) => {
            let show = |modes: &BTreeMap<String, u32>| -> String {
                modes
                    .iter()
                    .map(|(path, mode)| {
                        format!("{} {}", escape_controls(path), outcome::show_mode(*mode))
                    })
                    .collect::<Vec<_>>()
                    .join(", ")
            };
            Some(format!(
                "umask 0으로 실행해 원본이 요청한 권한이 저장된 기록과 다릅니다: 저장 {{{}}}, 실행 {{{}}}",
                show(&stored),
                show(&run)
            ))
        }
        Err(e) => Some(format!("원본을 umask 0으로 실행하지 못했습니다: {e}")),
    }
}

fn record_case(
    case: &Case,
    original: &Original,
    src: &Path,
    suspects: &mut Vec<String>,
    local: &mut Vec<String>,
) -> Result<bool, Error> {
    let run = || exec::run_case(&original.argv, case, &original.jail);
    let runs = run().and_then(|first| Ok((first, run()?)));
    let ((first, time), (second, _)) = match runs {
        Ok(runs) => runs,
        Err(e) => {
            say!("오류  {}  원본을 실행하지 못했습니다: {e}", case.name);
            return Ok(false);
        }
    };
    if looks_confined(&first) {
        suspects.push(case.name.clone());
    }
    let mismatches = outcome::compare(&first, &second, case.stderr);
    if !mismatches.is_empty() {
        say!(
            "실패  {:<24} 두 번 실행한 결과가 달라 기록하지 않았습니다",
            case.name
        );
        print_mismatches(&mismatches, &VS_FIRST_RUN);
        return Ok(false);
    }
    // Once more with umask 0, for the bits the original asks for (the
    // caps' safety net in `convert`).
    let requested = match exec::requested_modes(&original.argv, case, &original.jail) {
        Ok(requested) => requested,
        Err(e) => {
            say!(
                "오류  {}  원본을 umask 0으로 실행하지 못했습니다: {e}",
                case.name
            );
            return Ok(false);
        }
    };
    outcome::write_expected(case, &first, Some(&requested))?;
    if names_folder(&first, src) {
        local.push(case.name.clone());
    }
    say!("기록  {:<24} 원본 {}", case.name, format_millis(time));
    Ok(true)
}

/// Options of `compare`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompareOptions {
    pub sample: PathBuf,
    pub rust: PathBuf,
    pub json: bool,
    pub target_dir: Option<PathBuf>,
    pub no_sandbox: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Status {
    Pass,
    Fail,
    Error,
}

impl Status {
    fn as_str(self) -> &'static str {
        match self {
            Status::Pass => "pass",
            Status::Fail => "fail",
            Status::Error => "error",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Status::Pass => "통과",
            Status::Fail => "실패",
            Status::Error => "오류",
        }
    }
}

/// Why a case is `error`. The names are the JSON `error_reason` values
/// (`docs/samples.md`); the conversion loop chooses its next step by them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorReason {
    /// The case has no `expected/` (not recorded).
    ExpectedMissing,
    /// `expected/` exists but cannot be read.
    ExpectedInvalid,
    /// rustport could not prepare the build or the run (temporary folders,
    /// locks, sandbox rules).
    SetupFailed,
    /// The pre-build crate check refused the crate.
    CrateRefused,
    /// cargo failed: lock file, download, compile, or no binary of that name.
    BuildFailed,
    /// The program could not be started.
    SpawnFailed,
    Timeout,
    OutputTooLarge,
    /// The run left something in its work folder that cannot be compared
    /// (a link, a special file, too many or too large files).
    WorkdirInvalid,
    /// Anything else that stopped the run (stdin, waiting for the exit).
    RunFailed,
}

impl ErrorReason {
    pub fn as_str(self) -> &'static str {
        match self {
            ErrorReason::ExpectedMissing => "expected_missing",
            ErrorReason::ExpectedInvalid => "expected_invalid",
            ErrorReason::SetupFailed => "setup_failed",
            ErrorReason::CrateRefused => "crate_refused",
            ErrorReason::BuildFailed => "build_failed",
            ErrorReason::SpawnFailed => "spawn_failed",
            ErrorReason::Timeout => "timeout",
            ErrorReason::OutputTooLarge => "output_too_large",
            ErrorReason::WorkdirInvalid => "workdir_invalid",
            ErrorReason::RunFailed => "run_failed",
        }
    }

    fn of_case(error: &CaseError) -> ErrorReason {
        match error {
            CaseError::Setup(_) | CaseError::Run(RunError::Stdin(_)) => ErrorReason::SetupFailed,
            CaseError::Run(RunError::Spawn { .. }) => ErrorReason::SpawnFailed,
            CaseError::Run(RunError::Timeout(_)) => ErrorReason::Timeout,
            CaseError::Run(RunError::OutputTooLarge { .. }) => ErrorReason::OutputTooLarge,
            CaseError::Run(RunError::Wait(_) | RunError::Stuck) => ErrorReason::RunFailed,
            CaseError::Workdir(_) => ErrorReason::WorkdirInvalid,
        }
    }

    fn of_expected(error: &ExpectedError) -> ErrorReason {
        match error {
            ExpectedError::Missing(_) => ErrorReason::ExpectedMissing,
            ExpectedError::Invalid(_) => ErrorReason::ExpectedInvalid,
        }
    }
}

/// Why the Rust crate has no binary to run.
#[derive(Debug)]
pub struct BuildFailure {
    pub reason: ErrorReason,
    pub error: Error,
    /// cargo's stdout: the JSON messages with [`BuildOptions::json_messages`].
    pub messages: Vec<u8>,
}

impl BuildFailure {
    fn new(reason: ErrorReason, error: Error) -> BuildFailure {
        BuildFailure {
            reason,
            error,
            messages: Vec::new(),
        }
    }

    /// cargo itself failed.
    fn build(error: Error) -> BuildFailure {
        BuildFailure::new(ErrorReason::BuildFailed, error)
    }
}

/// Every other failure on the way to a build is rustport's own preparation.
impl From<Error> for BuildFailure {
    fn from(error: Error) -> BuildFailure {
        BuildFailure::new(ErrorReason::SetupFailed, error)
    }
}

struct CaseReport {
    name: String,
    status: Status,
    mismatches: Vec<Mismatch>,
    error: Option<String>,
    error_reason: Option<ErrorReason>,
    original: Option<Duration>,
    rust: Option<Duration>,
}

#[derive(Serialize)]
struct JsonReport<'a> {
    schema_version: u32,
    sample: &'a str,
    cases: Vec<JsonCase<'a>>,
    summary: JsonSummary,
}

#[derive(Serialize)]
struct JsonCase<'a> {
    name: &'a str,
    status: &'static str,
    /// Set exactly when `status` is `error`.
    error_reason: Option<&'static str>,
    mismatches: Vec<JsonMismatch<'a>>,
    original_ms: Option<f64>,
    rust_ms: Option<f64>,
}

#[derive(Serialize)]
struct JsonMismatch<'a> {
    field: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    path: Option<&'a str>,
    /// For `file`: how the file differs.
    #[serde(skip_serializing_if = "Option::is_none")]
    kind: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    first_diff_line: Option<usize>,
}

#[derive(Serialize)]
struct JsonSummary {
    passed: usize,
    total: usize,
}

/// `compare`: builds the Rust crate, runs every case with it and compares the
/// results against `expected/`. The original also runs each case once more,
/// only to report its time next to the Rust time. Returns whether every case
/// passed. A failed Rust build is reported and turns every case into `error`.
pub fn compare(options: &CompareOptions) -> Result<bool, Error> {
    let sample = sample::load(&options.sample)?;
    check_crate_dir(&options.rust)?;
    let trust = if is_own_reference(&options.sample, &options.rust) {
        Trust::Sample
    } else {
        Trust::Untrusted
    };
    let (isolation, warning) = choose_isolation(sandbox::support(), options.no_sandbox, trust)?;
    let target_dir = options
        .target_dir
        .as_deref()
        .map(prepare_target_dir)
        .transpose()?;
    if let Some(warning) = warning {
        note!("{warning}");
    }
    let original = prepare_original(&sample, isolation)?;
    if !options.json {
        say!(
            "샘플: {} ({}), 케이스 {}개",
            sample.name,
            sample.lang,
            sample.cases.len()
        );
        say!("Rust 크레이트: {}", show_path(&options.rust));
        say!("격리: {isolation}");
    }
    let built = build_rust(
        &options.rust,
        target_dir.as_deref(),
        &sample.rust_bin,
        isolation,
    );
    let rust = built
        .map(|binary| binary.named(&sample.name))
        .map_err(|failure| {
            failure.error.print();
            failure.reason
        });
    let mut reports = Vec::with_capacity(sample.cases.len());
    for case in &sample.cases {
        let report = compare_case(case, &original, rust.as_ref().map_err(|r| *r));
        if options.json {
            if let Some(error) = &report.error {
                note!("오류  {}  {error}", report.name);
            }
        } else {
            print_case(&report);
        }
        reports.push(report);
    }
    let passed = reports.iter().filter(|r| r.status == Status::Pass).count();
    if options.json {
        print_json(&sample, &reports, passed)?;
    } else {
        say!(
            "결과: {passed}/{} 통과, 원본 합계 {}, Rust 합계 {}",
            reports.len(),
            total_time(reports.iter().map(|r| r.original)),
            total_time(reports.iter().map(|r| r.rust))
        );
    }
    Ok(passed == reports.len())
}

fn compare_case(
    case: &Case,
    original: &Original,
    rust: Result<&RustBinary, ErrorReason>,
) -> CaseReport {
    let original_time = match exec::run_case(&original.argv, case, &original.jail) {
        Ok((_, time)) => Some(time),
        Err(e) => {
            note!("경고  {}  원본 실행 시간을 재지 못했습니다: {e}", case.name);
            None
        }
    };
    let mut report = CaseReport {
        name: case.name.clone(),
        status: Status::Error,
        mismatches: Vec::new(),
        error: None,
        error_reason: None,
        original: original_time,
        rust: None,
    };
    let expected = match outcome::read_expected(case) {
        Ok(expected) => expected,
        Err(e) => {
            report.error = Some(e.to_string());
            report.error_reason = Some(ErrorReason::of_expected(&e));
            return report;
        }
    };
    let rust = match rust {
        Ok(rust) => rust,
        Err(reason) => {
            report.error = Some("Rust 크레이트를 빌드하지 못해 실행하지 않았습니다".to_string());
            report.error_reason = Some(reason);
            return report;
        }
    };
    match exec::run_case(&[rust.path.clone().into_os_string()], case, &rust.jail) {
        Ok((observed, time)) => {
            report.rust = Some(time);
            report.mismatches = outcome::compare(&expected, &observed, case.stderr);
            report.status = if report.mismatches.is_empty() {
                Status::Pass
            } else {
                Status::Fail
            };
        }
        Err(e) => {
            report.error = Some(e.to_string());
            report.error_reason = Some(ErrorReason::of_case(&e));
        }
    }
    report
}

fn print_case(report: &CaseReport) {
    let time = |t: Option<Duration>| t.map_or_else(|| "-".to_string(), format_millis);
    say!(
        "{}  {:<24} 원본 {}  Rust {}",
        report.status.label(),
        report.name,
        time(report.original),
        time(report.rust)
    );
    if let Some(error) = &report.error {
        say!("      {error}");
    }
    print_mismatches(&report.mismatches, &VS_EXPECTED);
}

fn total_time(times: impl Iterator<Item = Option<Duration>>) -> String {
    let mut sum = Duration::ZERO;
    let mut missing = 0;
    for time in times {
        match time {
            Some(t) => sum += t,
            None => missing += 1,
        }
    }
    if missing == 0 {
        format_millis(sum)
    } else {
        format!(
            "{} (측정 못 한 케이스 {missing}개 제외)",
            format_millis(sum)
        )
    }
}

fn print_json(sample: &Sample, reports: &[CaseReport], passed: usize) -> Result<(), Error> {
    let report = JsonReport {
        schema_version: SCHEMA_VERSION,
        sample: &sample.name,
        cases: reports
            .iter()
            .map(|r| JsonCase {
                name: &r.name,
                status: r.status.as_str(),
                error_reason: r.error_reason.map(ErrorReason::as_str),
                mismatches: r
                    .mismatches
                    .iter()
                    .map(|m| JsonMismatch {
                        field: m.field.as_str(),
                        path: m.path.as_deref(),
                        kind: m.problem.map(FileProblem::as_str),
                        first_diff_line: m.first_diff_line,
                    })
                    .collect(),
                original_ms: r.original.map(millis),
                rust_ms: r.rust.map(millis),
            })
            .collect(),
        summary: JsonSummary {
            passed,
            total: reports.len(),
        },
    };
    let text = serde_json::to_string(&report)
        .map_err(|e| Error::failed(format!("JSON 보고서를 만들지 못했습니다: {e}")))?;
    say!("{text}");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::ErrorKind;

    /// Issue #225: a module that `node` loads first took the place of the
    /// script, whose path then stayed in what the cases show.
    #[test]
    fn the_script_is_the_file_no_option_takes() {
        for (run, script) in [
            ("python3 -B {src}/main.py", Some("main.py")),
            ("python3 {src}/a/main.py {src}/data.txt", Some("a/main.py")),
            ("node {src}/main.ts", Some("main.ts")),
            (
                "node --import {src}/hook.mjs {src}/main.ts",
                Some("main.ts"),
            ),
            (
                "/usr/bin/node --env-file {src}/dev.env -r {src}/a.cjs --disable-warning=X {src}/main.ts --import {src}/b.mjs",
                Some("main.ts"),
            ),
            (
                "node --import={src}/hook.mjs {src}/main.ts",
                Some("main.ts"),
            ),
            // `-r` of another program is not node's.
            ("bash -r {src}/main.sh", Some("main.sh")),
            ("node --import {src}/hook.mjs", None),
            ("node --import", None),
            ("{bin} {src}/main.c", None),
            ("java -cp {bin} Main", None),
        ] {
            let words: Vec<String> = run.split(' ').map(str::to_string).collect();
            assert_eq!(
                run_script(&words, Path::new("/p/src")),
                script.map(|s| Path::new("/p/src").join(s)),
                "{run}"
            );
        }
        assert_eq!(run_script(&[], Path::new("/p/src")), None);
    }

    #[test]
    fn a_c_compiler_gets_signed_char_before_the_builds_own_flags() {
        let run = |lang, build: &[&str]| {
            let build: Vec<String> = build.iter().map(|s| s.to_string()).collect();
            with_signed_char(lang, &build).map(|words| words.join(" "))
        };
        for (build, want) in [
            (&["cc", "-O2", "a.c"][..], "cc -fsigned-char -O2 a.c"),
            (
                &["/usr/bin/gcc-13", "a.c", "-funsigned-char"],
                "/usr/bin/gcc-13 -fsigned-char a.c -funsigned-char",
            ),
            (&["clang"], "clang -fsigned-char"),
            (&["cc", "a.c", "-fsigned-char"], "cc a.c -fsigned-char"),
            (
                &["make", "CFLAGS=", "-fsigned-char"],
                "make CFLAGS= -fsigned-char",
            ),
        ] {
            assert_eq!(run(Lang::C, build).as_deref(), Some(want), "{build:?}");
        }
        assert_eq!(run(Lang::C, &["make", "all"]), None);
        assert_eq!(run(Lang::C, &["sh", "build.sh"]), None);
        assert_eq!(run(Lang::Python, &["cc", "a.c"]).as_deref(), Some("cc a.c"));
        assert_eq!(run(Lang::Go, &["go", "build"]).as_deref(), Some("go build"));
    }

    /// Issue #345: `kotlinc` starts the `java` on `PATH`, so a Kotlin build,
    /// and no other, may read and run that JDK. Nothing else is opened.
    #[test]
    fn only_a_kotlin_build_opens_the_java_on_path() {
        use std::os::unix::fs::PermissionsExt;
        let tools = tempfile::tempdir().unwrap();
        let root = tools.path().canonicalize().unwrap();
        let mut folders = Vec::new();
        for (home, program) in [
            ("kotlinc", "kotlinc"),
            ("jdk-25", "java"),
            ("jdk-8", "java"),
        ] {
            let bin = root.join(home).join("bin");
            fs::create_dir_all(&bin).unwrap();
            fs::write(bin.join(program), "#!/bin/sh\n").unwrap();
            fs::set_permissions(bin.join(program), fs::Permissions::from_mode(0o755)).unwrap();
            folders.push(bin);
        }
        let path = std::env::join_paths(&folders).unwrap();
        let (src, argv) = (root.join("src"), [OsString::from("kotlinc")]);

        let plain = original_policy(&path, &argv, &src);
        for lang in Lang::ALL {
            let opened = build_policy(lang, &path, &argv, &src);
            if lang != Lang::Kotlin {
                assert_eq!(opened, plain, "{lang}");
                continue;
            }
            // The first `java` of `PATH` and its JDK, read and run only: as
            // found, then with links resolved (the same here).
            let mut want = plain.clone();
            for _ in 0..2 {
                want.read_exec(&root.join("jdk-25/bin/java"));
                want.read_exec(&root.join("jdk-25"));
            }
            assert_eq!(opened, want);
        }

        // Without a `java` on `PATH` there is nothing to open.
        let path = std::env::join_paths(&folders[..1]).unwrap();
        assert_eq!(
            build_policy(Lang::Kotlin, &path, &argv, &src),
            original_policy(&path, &argv, &src)
        );
    }

    /// `--target-dir` may sit in a tree someone else made: a `CACHEDIR.TAG`
    /// or `.rustport.lock` there that is a link must not be written through.
    #[test]
    fn target_dir_writes_through_no_link() {
        let tmp = tempfile::tempdir().unwrap();
        let victim = tmp.path().join("victim");
        fs::write(&victim, "KEEP").unwrap();

        // A cargo build folder whose tag is a link is refused, target kept.
        let linked = tmp.path().join("linked");
        fs::create_dir_all(&linked).unwrap();
        fs::write(linked.join(".rustc_info.json"), "{}").unwrap();
        std::os::unix::fs::symlink(&victim, linked.join("CACHEDIR.TAG")).unwrap();
        let err = prepare_target_dir(&linked).unwrap_err();
        assert_eq!(err.kind(), ErrorKind::Usage, "{}", err.message());
        assert!(err.message().contains("CACHEDIR.TAG"), "{}", err.message());
        assert_eq!(fs::read_to_string(&victim).unwrap(), "KEEP");

        // A link to nothing is not created through either.
        let dangling = tmp.path().join("dangling");
        fs::create_dir_all(&dangling).unwrap();
        std::os::unix::fs::symlink(tmp.path().join("made"), dangling.join("CACHEDIR.TAG")).unwrap();
        assert!(prepare_target_dir(&dangling).is_err());
        assert!(!tmp.path().join("made").exists());

        // New, empty and already tagged folders work as before.
        let fresh = tmp.path().join("fresh");
        let dir = prepare_target_dir(&fresh).unwrap();
        assert_eq!(
            fs::read_to_string(dir.join("CACHEDIR.TAG")).unwrap(),
            CACHEDIR_TAG
        );
        assert_eq!(prepare_target_dir(&fresh).unwrap(), dir);

        // The lock file: a link there is an error, and nothing is made
        // where it points.
        std::os::unix::fs::symlink(tmp.path().join("locked"), dir.join(".rustport.lock")).unwrap();
        assert!(lock_target_dir(&dir).is_err());
        assert!(!tmp.path().join("locked").exists());
        fs::remove_file(dir.join(".rustport.lock")).unwrap();
        assert!(lock_target_dir(&dir).is_ok());
    }

    /// A `release` in `--target-dir` that is a link would send cargo's
    /// output, and what rustport deletes and runs, where it points.
    #[test]
    fn target_dir_refuses_a_linked_release_folder() {
        let tmp = tempfile::tempdir().unwrap();
        let out = tmp.path().join("out");
        fs::create_dir_all(&out).unwrap();
        fs::write(out.join("demo"), "KEEP").unwrap();

        // Tagged like a cargo build folder, as someone else's tree may be.
        let target = tmp.path().join("target");
        fs::create_dir_all(&target).unwrap();
        fs::write(target.join("CACHEDIR.TAG"), CACHEDIR_TAG).unwrap();
        std::os::unix::fs::symlink(&out, target.join("release")).unwrap();
        let err = prepare_target_dir(&target).unwrap_err();
        assert_eq!(err.kind(), ErrorKind::Usage, "{}", err.message());
        assert!(err.message().contains("release"), "{}", err.message());

        // Not tagged yet: the same answer, and no tag is written first.
        let untagged = tmp.path().join("untagged");
        fs::create_dir_all(&untagged).unwrap();
        fs::write(untagged.join(".rustc_info.json"), "{}").unwrap();
        std::os::unix::fs::symlink(&out, untagged.join("release")).unwrap();
        let err = prepare_target_dir(&untagged).unwrap_err();
        assert_eq!(err.kind(), ErrorKind::Usage, "{}", err.message());
        assert!(!untagged.join("CACHEDIR.TAG").exists());

        // The removal itself goes through no link either.
        assert!(remove_built(&target, "demo").is_err());
        assert_eq!(fs::read_to_string(out.join("demo")).unwrap(), "KEEP");

        // A real release folder is used as before.
        fs::remove_file(target.join("release")).unwrap();
        fs::create_dir(target.join("release")).unwrap();
        fs::write(target.join("release/demo"), "old").unwrap();
        prepare_target_dir(&target).unwrap();
        remove_built(&target, "demo").unwrap();
        assert!(!target.join("release/demo").exists());
        remove_built(&target, "demo").unwrap();
    }

    /// Two rustport runs given the same new `--target-dir` at the same
    /// moment both get it: the one that comes second finds the first one's
    /// tag, not a "folder that is not a cargo build folder".
    #[test]
    fn target_dir_prepares_under_concurrent_starts() {
        let tmp = tempfile::tempdir().unwrap();
        for round in 0..300 {
            let dir = tmp.path().join(format!("t{round}"));
            let barrier = std::sync::Barrier::new(8);
            std::thread::scope(|scope| {
                let runs: Vec<_> = (0..8)
                    .map(|_| {
                        scope.spawn(|| {
                            barrier.wait();
                            prepare_target_dir(&dir).map(|_| ())
                        })
                    })
                    .collect();
                for run in runs {
                    if let Err(e) = run.join().unwrap() {
                        panic!("round {round}: {}", e.message());
                    }
                }
            });
        }
    }

    /// The judgement the concurrent starts above depend on, without the
    /// race: a folder that holds only a tag written after the first look
    /// is accepted, and nothing else about the judgement moves.
    #[test]
    fn a_folder_tagged_since_the_first_look_may_become_a_target_dir() {
        let tmp = tempfile::tempdir().unwrap();
        let tag = tmp.path().join("CACHEDIR.TAG");
        let names = |names: &[&str]| -> Vec<OsString> { names.iter().map(Into::into).collect() };
        assert!(may_become_target_dir(&names(&[]), &tag));
        assert!(!may_become_target_dir(&names(&["notes.txt"]), &tag));
        assert!(may_become_target_dir(
            &names(&["notes.txt", ".rustc_info.json"]),
            &tag
        ));

        // What the second of two starts sees: the first one's tag.
        fs::write(&tag, CACHEDIR_TAG).unwrap();
        assert!(may_become_target_dir(&names(&["CACHEDIR.TAG"]), &tag));

        // A tag that is not a regular file is nobody's tag.
        fs::remove_file(&tag).unwrap();
        std::os::unix::fs::symlink(tmp.path().join("elsewhere"), &tag).unwrap();
        assert!(!may_become_target_dir(&names(&["CACHEDIR.TAG"]), &tag));
        fs::write(tmp.path().join("elsewhere"), CACHEDIR_TAG).unwrap();
        assert!(!may_become_target_dir(&names(&["CACHEDIR.TAG"]), &tag));
    }

    /// `release` is looked at once per command (`prepare_target_dir`). When
    /// it becomes a link after that look, the build stops at the removal of
    /// the earlier binary, before any cargo command is given the folder:
    /// nothing where the link points is removed, locked or built.
    #[test]
    fn a_release_folder_swapped_for_a_link_stops_the_build_before_cargo() {
        let tmp = tempfile::tempdir().unwrap();
        let krate = tmp.path().join("crate");
        fs::create_dir_all(krate.join("src")).unwrap();
        fs::write(
            krate.join("Cargo.toml"),
            "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
        )
        .unwrap();
        // With its lock file and no dependency, preparing runs no cargo.
        fs::write(
            krate.join("Cargo.lock"),
            "version = 4\n\n[[package]]\nname = \"demo\"\nversion = \"0.1.0\"\n",
        )
        .unwrap();
        fs::write(krate.join("src/main.rs"), "fn main() {}\n").unwrap();
        let outside = tmp.path().join("outside");
        fs::create_dir(&outside).unwrap();
        fs::write(outside.join("demo"), "KEEP").unwrap();

        let target = prepare_target_dir(&tmp.path().join("target")).unwrap();
        let prepared = match prepare_build(&krate, Some(&target), Isolation::Off, Origin::Given) {
            Ok(prepared) => prepared,
            Err(failure) => panic!("not prepared: {}", failure.error.message()),
        };
        std::os::unix::fs::symlink(&outside, target.join("release")).unwrap();
        let failure = match prepared.build(&krate, "demo", BuildOptions::default()) {
            Err(failure) => failure,
            Ok(_) => panic!("built through a release folder that is a link"),
        };
        // The removal's failure, not a failed `cargo clean`, whose message
        // starts with the same words.
        let message = failure.error.message();
        assert!(
            message.contains("이전 빌드 결과를 지우지 못했습니다") && message.contains("link"),
            "{message}"
        );
        assert!(matches!(failure.reason, ErrorReason::SetupFailed));
        let mut left: Vec<OsString> = fs::read_dir(&outside)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        left.sort();
        assert_eq!(left, [OsString::from("demo")]);
        assert_eq!(fs::read_to_string(outside.join("demo")).unwrap(), "KEEP");
    }

    /// Every build of a conversion goes through `prepare_converted_build`,
    /// which checks by the rules for converted crates: `std::fs` outside
    /// the runtime files is refused before cargo runs. The same crate given
    /// to `compare --rust` passes the check.
    #[test]
    fn converted_builds_refuse_fs_outside_the_runtime() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("src")).unwrap();
        fs::write(
            dir.path().join("Cargo.toml"),
            "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
        )
        .unwrap();
        fs::write(
            dir.path().join("src/main.rs"),
            "fn main() { let _ = std::fs::write(\"x\", \"y\"); }\n",
        )
        .unwrap();
        let failure =
            match prepare_converted_build(dir.path(), None, Isolation::Off, CoreRuntime::Js) {
                Err(failure) => failure,
                Ok(_) => panic!("a converted crate with std::fs was prepared"),
            };
        assert!(matches!(failure.reason, ErrorReason::CrateRefused));
        let log = failure.error.log().unwrap_or_default();
        assert!(
            log.contains(
                "src/main.rs: 변환된 크레이트는 런타임 파일 밖에서 std::fs를 쓸 수 없습니다"
            ),
            "{log}"
        );
        assert!(crate_check::check(dir.path(), Origin::Given).is_ok());
    }

    #[test]
    fn refusals_are_found_in_every_runtime_wording() {
        for text in [
            "cat: /x: Permission denied\n",
            "PermissionError: [Errno 13] Permission denied: '/x'\n",
            "Error: EACCES: permission denied, open '/x'\n",
            "EPERM: operation not permitted, chmod '/x'\n",
            "Error: kill EPERM\n",
            "kill: Operation not permitted\n",
        ] {
            assert!(mentions_refusal(text.as_bytes()), "{text}");
        }
        for text in ["no such file\n", "permitted\n", "denied\n", "eperm\n"] {
            assert!(!mentions_refusal(text.as_bytes()), "{text}");
        }
    }

    #[test]
    fn isolation_follows_support_trust_and_the_flag() {
        let ready = Support::Landlock { abi: 4 };
        let missing = Support::Missing("커널에 Landlock이 없습니다".to_string());
        for trust in [Trust::Sample, Trust::Untrusted] {
            assert_eq!(
                choose_isolation(&ready, false, trust).unwrap(),
                (Isolation::Confined { abi: 4 }, None)
            );
            let (isolation, warning) = choose_isolation(&ready, true, trust).unwrap();
            assert_eq!(isolation, Isolation::Off);
            assert!(warning.unwrap().contains("--no-sandbox"));
            let (isolation, warning) = choose_isolation(&missing, true, trust).unwrap();
            assert_eq!(isolation, Isolation::Off);
            assert!(warning.is_some());
        }
        let (isolation, warning) = choose_isolation(&missing, false, Trust::Sample).unwrap();
        assert_eq!(isolation, Isolation::Off);
        assert!(warning.unwrap().contains("Landlock이 없습니다"));
        let err = choose_isolation(&missing, false, Trust::Untrusted).unwrap_err();
        assert_eq!(err.kind(), ErrorKind::Usage);
        assert!(err.message().contains("--no-sandbox"), "{}", err.message());
    }

    #[test]
    fn only_the_samples_own_reference_crate_is_trusted() {
        let dir = tempfile::tempdir().unwrap();
        let sample = dir.path().join("s");
        fs::create_dir_all(sample.join("reference-rust")).unwrap();
        fs::create_dir_all(dir.path().join("other/reference-rust")).unwrap();
        assert!(is_own_reference(&sample, &sample.join("reference-rust")));
        assert!(is_own_reference(
            &sample.join("."),
            &sample.join("../s/reference-rust")
        ));
        assert!(!is_own_reference(
            &sample,
            &dir.path().join("other/reference-rust")
        ));
        assert!(!is_own_reference(&sample, &sample));
        assert!(!is_own_reference(&sample, &dir.path().join("missing")));
    }

    #[test]
    fn copied_manifests_become_their_own_workspace() {
        let dir = tempfile::tempdir().unwrap();
        let manifest = dir.path().join("Cargo.toml");
        fs::write(&manifest, "[package]\nname = \"x\"\nversion = \"0.1.0\"").unwrap();
        make_workspace_root(&manifest).unwrap();
        let text = fs::read_to_string(&manifest).unwrap();
        let table: toml::Table = toml::from_str(&text).unwrap();
        assert!(table["workspace"].as_table().unwrap().is_empty());
        make_workspace_root(&manifest).unwrap();
        assert_eq!(fs::read_to_string(&manifest).unwrap(), text);
    }
}
