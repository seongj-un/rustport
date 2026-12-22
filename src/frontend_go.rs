//! The Go frontend (stage 4 decision 2, `docs/convert-go.md`): a Go
//! program in `frontends/go` that reads a module with `go/parser`,
//! `go/types` and the standard library sources of the installed Go, and
//! writes the intermediate representation.
//!
//! - The frontend is built with the `go` found on `PATH` the first time it
//!   is needed, and kept in rustport's cache under a key made of its source
//!   files and the Go version (`go-frontend/<key>/extract`): a changed
//!   frontend or another Go builds a new one.
//! - The build and every run go through [`exec::run`] with the clean
//!   environment, the Go settings of [`exec::go_env`] and the build
//!   resource limits, confined when the kernel offers Landlock: the build
//!   reads the frontend sources and the Go installation and writes only its
//!   temporary folder; a run reads the source folder and the Go root's
//!   sources (`GOROOT`) and writes only its temporary folder.
//! - A source folder that is a link is refused here, a link or other
//!   non-regular file inside it by the frontend.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs;
use std::io::Write as _;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use sha2::{Digest, Sha256};

use crate::error::Error;
use crate::exec::{self, Env, Jail, Spec, Stdin};
use crate::frontend::source_folder;
use crate::fsutil::{self, temp_dir};
use crate::ir::Program;
use crate::sandbox::{self, Isolation, Limits, Policy, Support};
use crate::text::{show_path, tail_lines};

/// Time the frontend's build or one run may take.
const GO_TIMEOUT: Duration = Duration::from_secs(300);
/// Largest intermediate representation read.
const OUTPUT_CAP: usize = 64 * 1024 * 1024;
/// Lines of build or frontend errors shown.
const LOG_LINES: usize = 40;
/// Largest frontend source file hashed for the cache key.
const MAX_FRONTEND_FILE: u64 = 1024 * 1024;

/// Where the Go frontend's sources live: `RUSTPORT_GO_FRONTEND` when set
/// (an absolute path), else `frontends/go` of this source tree.
pub fn go_frontend_dir() -> PathBuf {
    std::env::var_os("RUSTPORT_GO_FRONTEND")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("frontends/go"))
}

/// The installed Go: the `go` program on `PATH`, its root (the folder
/// above its `bin/`, links resolved) and the root's `VERSION` line.
#[derive(Debug, Clone)]
pub struct GoInstall {
    pub program: PathBuf,
    pub root: PathBuf,
    pub version: String,
}

/// Finds the Go installation on `PATH`.
pub fn find_go() -> Result<GoInstall, Error> {
    let path_var = sandbox::host_path();
    let missing = || {
        Error::failed(
            "Go가 PATH에 없습니다. Go 1.27 이상을 설치하고 go가 PATH에 있게 하세요".to_string(),
        )
    };
    let found = sandbox::find_program(Some(&path_var), "go".as_ref()).ok_or_else(missing)?;
    let program = found.canonicalize().map_err(|_| missing())?;
    let root = program
        .parent()
        .and_then(Path::parent)
        .map(Path::to_path_buf)
        .ok_or_else(missing)?;
    if !root.join("src/fmt").is_dir() {
        return Err(Error::failed(format!(
            "Go 설치에서 표준 라이브러리 소스를 찾지 못했습니다: {}",
            show_path(&root.join("src"))
        )));
    }
    let version = fs::read_to_string(root.join("VERSION"))
        .ok()
        .and_then(|text| text.lines().next().map(|l| l.trim().to_string()))
        .unwrap_or_else(|| "unknown".into());
    Ok(GoInstall {
        program,
        root,
        version,
    })
}

/// The cache key of the frontend: its `.go` files and `go.mod` by name
/// and content, and the Go version.
fn frontend_key(dir: &Path, go: &GoInstall) -> Result<String, Error> {
    let entries = fs::read_dir(dir).map_err(|e| {
        Error::failed(format!(
            "Go 프런트엔드 폴더를 읽지 못했습니다: {}: {e}",
            show_path(dir)
        ))
    })?;
    let mut names = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.ends_with(".go") || name == "go.mod" {
            names.push(name);
        }
    }
    names.sort();
    if !names.iter().any(|n| n == "main.go") {
        return Err(Error::failed(format!(
            "Go 프런트엔드가 없습니다: {}",
            show_path(&dir.join("main.go"))
        )));
    }
    let mut hasher = Sha256::new();
    hasher.update(go.version.as_bytes());
    hasher.update([0]);
    for name in &names {
        let bytes = fsutil::read_capped(&dir.join(name), MAX_FRONTEND_FILE).map_err(|e| {
            Error::failed(format!("Go 프런트엔드 파일을 읽지 못했습니다: {name}: {e}"))
        })?;
        hasher.update(name.as_bytes());
        hasher.update([0]);
        hasher.update((bytes.len() as u64).to_le_bytes());
        hasher.update(&bytes);
    }
    let digest = hasher.finalize();
    Ok(digest.iter().take(12).map(|b| format!("{b:02x}")).collect())
}

fn isolation() -> Isolation {
    match sandbox::support() {
        Support::Landlock { abi } => Isolation::Confined { abi: *abi },
        // rustport's own code reading sources: without Landlock it runs
        // with the limits and the clean environment only.
        Support::Missing(_) => Isolation::Off,
    }
}

/// The work folder of one Go run and its environment.
struct GoRun {
    work: tempfile::TempDir,
    env: Vec<(OsString, OsString)>,
}

fn go_run(prefix: &str, extra: &[(&str, &Path)]) -> Result<GoRun, Error> {
    let work = temp_dir(prefix)
        .map_err(|e| Error::failed(format!("임시 폴더를 만들지 못했습니다: {e}")))?;
    let home = work.path().join("home");
    let tmp = work.path().join("tmp");
    for dir in [&home, &tmp] {
        fs::create_dir(dir)
            .map_err(|e| Error::failed(format!("임시 폴더를 만들지 못했습니다: {e}")))?;
    }
    let mut vars: BTreeMap<String, String> = exec::go_env(&tmp);
    for (key, value) in extra {
        vars.insert((*key).to_string(), value.to_string_lossy().into_owned());
    }
    let env = exec::case_env(&home, &tmp, &vars);
    Ok(GoRun { work, env })
}

/// The frontend binary, built into the cache when it is not there yet.
pub fn frontend_binary(go: &GoInstall) -> Result<PathBuf, Error> {
    let dir = go_frontend_dir();
    let key = frontend_key(&dir, go)?;
    let cache = fsutil::cache_dir("go-frontend")
        .map_err(|e| Error::failed(format!("캐시 폴더를 만들지 못했습니다: {e}")))?;
    let slot = cache.join(&key);
    let binary = slot.join("extract");
    if in_cache(&binary)? {
        return Ok(binary);
    }
    let run = go_run("rustport-go-frontend-", &[])?;
    let out = run.work.path().join("extract");
    let path_var = sandbox::host_path();
    let mut policy = Policy::base(Some(&path_var));
    policy.program(Some(&path_var), "go".as_ref());
    policy.read(&go.root);
    policy.read(&dir);
    let confine = Jail::new(isolation(), policy)
        .confine(&[run.work.path()])
        .map_err(|e| Error::failed(e.to_string()))?;
    let spec = Spec {
        argv: vec![
            go.program.clone().into(),
            "-C".into(),
            dir.clone().into(),
            "build".into(),
            "-trimpath".into(),
            "-o".into(),
            out.clone().into(),
            ".".into(),
        ],
        cwd: run.work.path().to_path_buf(),
        env: Env::Clean(run.env.clone()),
        stdin: Stdin::Null,
        timeout: GO_TIMEOUT,
        output_cap: OUTPUT_CAP,
        limits: Some(Limits::BUILD),
        confine,
    };
    let output = exec::run(&spec)
        .map_err(|e| Error::failed(format!("Go 프런트엔드 빌드가 끝나지 않았습니다: {e}")))?;
    if !output.status.success() || !out.is_file() {
        let mut log = output.stderr;
        log.extend_from_slice(&output.stdout);
        return Err(Error::failed(format!(
            "Go 프런트엔드를 빌드하지 못했습니다(종료 코드 {}): {}",
            exec::describe_status(&output.status),
            show_path(&dir)
        ))
        .with_log(tail_lines(&log, LOG_LINES)));
    }
    // Into the cache under a temporary name, then given its own: a reader
    // never sees half a binary, and two builds at once both end in the
    // one that was there first.
    let failed = |e| not_cached(&slot, &e);
    match fs::create_dir(&slot) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(e) => return Err(failed(e)),
    }
    fs::set_permissions(&slot, fs::Permissions::from_mode(0o700)).map_err(failed)?;
    let partial = slot.join(partial_name());
    let bytes = fs::read(&out).map_err(failed)?;
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&partial)
        .map_err(failed)?;
    file.write_all(&bytes).map_err(failed)?;
    file.sync_all().map_err(failed)?;
    drop(file);
    fs::set_permissions(&partial, fs::Permissions::from_mode(0o700)).map_err(failed)?;
    publish(&partial, &binary)?;
    Ok(binary)
}

fn not_cached(slot: &Path, e: &std::io::Error) -> Error {
    Error::failed(format!(
        "Go 프런트엔드를 캐시에 넣지 못했습니다: {}: {e}",
        show_path(slot)
    ))
}

/// Whether the cache holds the frontend binary. Something else under its
/// name (a link, another user's file, one others may write) is an error.
fn in_cache(binary: &Path) -> Result<bool, Error> {
    let Ok(meta) = fs::symlink_metadata(binary) else {
        return Ok(false);
    };
    let mine = meta.uid() == rustix::process::geteuid().as_raw();
    if meta.is_file() && mine && meta.mode() & 0o022 == 0 {
        return Ok(true);
    }
    Err(Error::failed(format!(
        "캐시의 Go 프런트엔드가 이 사용자의 일반 파일이 아닙니다: {}",
        show_path(binary)
    )))
}

/// Puts the finished file `partial` into the cache as `binary`, unless
/// another build got there first ([`name_once`]). What is under the name
/// then may be another's, so it is checked as before a build.
fn publish(partial: &Path, binary: &Path) -> Result<(), Error> {
    let slot = binary.parent().unwrap_or(binary);
    name_once(partial, binary).map_err(|e| not_cached(slot, &e))?;
    if in_cache(binary)? {
        return Ok(());
    }
    Err(not_cached(slot, &std::io::ErrorKind::NotFound.into()))
}

/// Gives the finished file `partial` the name `binary`, unless another
/// build got there first: then that one stays and `partial` is removed.
///
/// A rename would put a new file in the place of the old one. A run that
/// found the old one builds its Landlock rules on that file, not on its
/// name, so with the file replaced before the run starts, the kernel
/// refuses to execute what is now under the name ("Permission denied",
/// issue #123: parallel tests on a runner whose cache is empty). On a
/// file system without hard links a name already there stays as well (that
/// is reported first); only a name still free is given by a rename, so
/// there two builds ending at the same moment may still replace a file.
fn name_once(partial: &Path, binary: &Path) -> std::io::Result<()> {
    match fs::hard_link(partial, binary) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(_) => return fs::rename(partial, binary),
    }
    fs::remove_file(partial)
}

/// The name of the frontend binary on its way into the cache, new on every
/// call: two builds at once, in two processes or in two threads of one
/// (parallel tests), never write the same file. With the process id
/// alone, the second thread's `create_new` failed with "File exists".
fn partial_name() -> String {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    format!(
        "extract.{}.{}.partial",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    )
}

/// Reads the Go module in `src` into the intermediate representation.
pub fn extract_go(src: &Path) -> Result<Program, Error> {
    extract_go_within(src, Limits::FRONTEND.data)
}

/// [`extract_go`] with the frontend's data limit (`RLIMIT_DATA`) set to
/// `data` bytes and its `GOMEMLIMIT` to three quarters of that. The tests
/// use a smaller limit to pin how much memory a large file takes.
pub fn extract_go_within(src: &Path, data: u64) -> Result<Program, Error> {
    let src = source_folder(src)?;
    let go = find_go()?;
    let binary = frontend_binary(&go)?;
    let mut run = go_run("rustport-frontend-", &[("GOROOT", &go.root)])?;
    run.env.retain(|(k, _)| k != "GOMEMLIMIT");
    run.env
        .push(("GOMEMLIMIT".into(), (data / 4 * 3).to_string().into()));
    let limits = Limits {
        data,
        ..Limits::FRONTEND
    };
    let path_var = sandbox::host_path();
    let mut policy = Policy::base(Some(&path_var));
    policy.read_exec(&binary);
    policy.read(&go.root);
    policy.read(&src);
    let confine = Jail::new(isolation(), policy)
        .confine(&[run.work.path()])
        .map_err(|e| Error::failed(e.to_string()))?;
    let spec = Spec {
        argv: vec![binary.into(), src.clone().into()],
        cwd: run.work.path().to_path_buf(),
        env: Env::Clean(run.env.clone()),
        stdin: Stdin::Null,
        timeout: GO_TIMEOUT,
        output_cap: OUTPUT_CAP,
        limits: Some(limits),
        confine,
    };
    let output = exec::run(&spec)
        .map_err(|e| Error::failed(format!("Go 프런트엔드가 끝나지 않았습니다: {e}")))?;
    if !output.status.success() {
        return Err(Error::failed(format!(
            "Go 프런트엔드가 소스를 읽지 못했습니다(종료 코드 {}): {}",
            exec::describe_status(&output.status),
            show_path(&src)
        ))
        .with_log(tail_lines(&output.stderr, LOG_LINES)));
    }
    let text = String::from_utf8(output.stdout)
        .map_err(|_| Error::failed("Go 프런트엔드의 출력이 UTF-8이 아닙니다".to_string()))?;
    let mut program = Program::from_json(&text).map_err(|e| Error::failed(e.to_string()))?;
    if program.lang != "go" {
        return Err(Error::failed(format!(
            "Go 프런트엔드가 다른 언어의 중간 표현을 냈습니다: {}",
            program.lang
        )));
    }
    // Which package variables cannot be computed before `main` depends on
    // the rules' type mapping, so the Rust side lists them (issue #55).
    let uncomputed = crate::skeleton::go_uncomputed_package_variables(&program);
    program.unsupported.extend(uncomputed);
    Ok(program)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Issue #123: a build that ends second leaves the binary of the
    /// first in place, the same file (inode), so the rules a run has
    /// built on it still name what it executes.
    #[test]
    fn a_second_build_leaves_the_cached_binary_in_place() {
        let dir = tempfile::tempdir().unwrap();
        let binary = dir.path().join("extract");
        let add = |name: &str, text: &str| {
            let partial = dir.path().join(name);
            fs::write(&partial, text).unwrap();
            fs::set_permissions(&partial, fs::Permissions::from_mode(0o700)).unwrap();
            publish(&partial, &binary).unwrap();
        };
        assert!(!in_cache(&binary).unwrap());
        add("extract.1.0.partial", "first");
        assert!(in_cache(&binary).unwrap());
        let first = fs::symlink_metadata(&binary).unwrap();

        add("extract.1.1.partial", "second");
        assert!(in_cache(&binary).unwrap());
        let second = fs::symlink_metadata(&binary).unwrap();
        assert_eq!(second.ino(), first.ino(), "the cached file was replaced");
        assert_eq!(fs::read_to_string(&binary).unwrap(), "first");
        assert_eq!(second.nlink(), 1);
        let left: Vec<_> = fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(left, ["extract"]);
    }

    /// A cached binary that others may write is refused: what they put in
    /// it would run. One they may read or run is taken.
    #[test]
    fn a_cached_binary_others_may_write_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let binary = dir.path().join("extract");
        fs::write(&binary, "built").unwrap();
        for (mode, taken) in [
            (0o700, true),
            (0o755, true),
            (0o720, false),
            (0o702, false),
            (0o722, false),
        ] {
            fs::set_permissions(&binary, fs::Permissions::from_mode(mode)).unwrap();
            let found = in_cache(&binary);
            assert_eq!(found.is_ok(), taken, "{mode:o}");
        }
    }

    /// What is under the binary's name and is not this user's own regular
    /// file is refused, also when it appears while a build runs.
    #[test]
    fn a_cached_name_that_is_a_link_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let binary = dir.path().join("extract");
        let target = dir.path().join("elsewhere");
        fs::write(&target, "kept").unwrap();
        std::os::unix::fs::symlink(&target, &binary).unwrap();
        let partial = dir.path().join("extract.1.0.partial");
        fs::write(&partial, "built").unwrap();

        let error = publish(&partial, &binary).unwrap_err().to_string();
        assert!(error.contains("일반 파일이 아닙니다"), "{error}");
        assert_eq!(fs::read_to_string(&target).unwrap(), "kept");
    }

    #[test]
    fn partial_names_differ_across_threads_of_one_process() {
        let names: Vec<String> = (0..4)
            .map(|_| std::thread::spawn(partial_name))
            .map(|t| t.join().unwrap())
            .chain([partial_name(), partial_name()])
            .collect();
        let unique: std::collections::BTreeSet<&String> = names.iter().collect();
        assert_eq!(unique.len(), names.len(), "{names:?}");
        let pid = format!("extract.{}.", std::process::id());
        assert!(
            names
                .iter()
                .all(|n| n.starts_with(&pid) && n.ends_with(".partial"))
        );
    }
}
