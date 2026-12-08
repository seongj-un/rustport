//! Running a program with a chosen environment, a time limit and capped
//! output, and running one case of a sample in a fresh work folder.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::fmt;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread;
use std::time::{Duration, Instant};

use crate::fsutil::{self, TREE_LIMITS, WalkError};
use crate::outcome::Observed;
use crate::sample::Case;
use crate::text::escape_controls;

/// Largest stdout or stderr kept from one run (16 MiB).
pub const MAX_OUTPUT_BYTES: usize = 16 * 1024 * 1024;
/// How long the output pipes may stay open after the process ended or was killed.
const GRACE: Duration = Duration::from_secs(3);

/// The environment of a child process.
#[derive(Debug, Clone)]
pub enum Env {
    /// Exactly these variables and nothing else.
    Clean(Vec<(OsString, OsString)>),
    /// This process's environment minus the named variables and every
    /// variable starting with one of the prefixes.
    Inherit {
        remove: Vec<&'static str>,
        remove_prefixes: Vec<&'static str>,
    },
}

/// What a child process reads on stdin.
#[derive(Debug, Clone)]
pub enum Stdin {
    /// Nothing: reading gives end of file at once.
    Null,
    /// The content of a file.
    File(PathBuf),
    /// These bytes, written from a separate thread, then end of file.
    Bytes(Vec<u8>),
}

/// One program run.
#[derive(Debug, Clone)]
pub struct Spec {
    /// Program and arguments; the program is looked up in the child's `PATH`.
    pub argv: Vec<OsString>,
    pub cwd: PathBuf,
    pub env: Env,
    pub stdin: Stdin,
    pub timeout: Duration,
    /// Largest stdout and largest stderr kept; a run that writes more is stopped.
    pub output_cap: usize,
}

/// What a finished run produced.
#[derive(Debug)]
pub struct Output {
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    pub status: ExitStatus,
    /// From spawn to exit.
    pub elapsed: Duration,
}

/// Why a run did not produce an [`Output`].
#[derive(Debug)]
pub enum RunError {
    Spawn { program: String, source: io::Error },
    Stdin(io::Error),
    Timeout(Duration),
    OutputTooLarge { stream: &'static str, cap: usize },
    Wait(io::Error),
    Stuck,
}

impl fmt::Display for RunError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RunError::Spawn { program, source } => {
                write!(f, "실행하지 못했습니다: {}: {source}", escape_controls(program))
            }
            RunError::Stdin(err) => write!(f, "stdin 파일을 열지 못했습니다: {err}"),
            RunError::Timeout(limit) => {
                write!(f, "시간 초과: 제한 {}를 넘겨 중단했습니다", seconds(*limit))
            }
            RunError::OutputTooLarge { stream, cap } => {
                write!(f, "{stream} 출력이 너무 커서 중단했습니다(최대 {cap}바이트)")
            }
            RunError::Wait(err) => write!(f, "프로세스 종료를 기다리지 못했습니다: {err}"),
            RunError::Stuck => f.write_str(
                "프로세스가 끝난 뒤에도 출력이 닫히지 않았습니다(프로세스 그룹을 벗어난 자식 프로세스가 남아 있을 수 있습니다)",
            ),
        }
    }
}

impl std::error::Error for RunError {}

fn seconds(duration: Duration) -> String {
    if duration.subsec_nanos() == 0 {
        format!("{}초", duration.as_secs())
    } else {
        format!("{}ms", duration.as_millis())
    }
}

#[derive(Debug, Clone, Copy)]
enum Stream {
    Stdout,
    Stderr,
}

impl Stream {
    fn name(self) -> &'static str {
        match self {
            Stream::Stdout => "stdout",
            Stream::Stderr => "stderr",
        }
    }
}

enum Event {
    Exited(io::Result<ExitStatus>),
    Output(Stream, Vec<u8>),
    Overflow(Stream),
}

/// Runs one program to completion.
///
/// The child leads its own process group. When it exits, times out or writes
/// more than `output_cap`, the whole group is killed, so processes it left in
/// the background cannot keep the output pipes open or outlive the run.
pub fn run(spec: &Spec) -> Result<Output, RunError> {
    let Some((program, args)) = spec.argv.split_first() else {
        return Err(RunError::Spawn {
            program: String::new(),
            source: io::Error::new(io::ErrorKind::InvalidInput, "empty command"),
        });
    };
    let mut command = Command::new(program);
    command
        .args(args)
        .current_dir(&spec.cwd)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0);
    match &spec.env {
        Env::Clean(vars) => {
            command.env_clear().envs(vars.iter().cloned());
        }
        Env::Inherit {
            remove,
            remove_prefixes,
        } => {
            for (key, _) in std::env::vars_os() {
                let name = key.to_string_lossy();
                if remove.iter().any(|r| *r == name)
                    || remove_prefixes.iter().any(|p| name.starts_with(p))
                {
                    command.env_remove(&key);
                }
            }
        }
    }
    let mut feed = None;
    match &spec.stdin {
        Stdin::Null => {
            command.stdin(Stdio::null());
        }
        Stdin::File(path) => {
            let file = File::open(path).map_err(RunError::Stdin)?;
            command.stdin(Stdio::from(file));
        }
        Stdin::Bytes(bytes) => {
            command.stdin(Stdio::piped());
            feed = Some(bytes.clone());
        }
    }

    let start = Instant::now();
    let mut child = command.spawn().map_err(|source| RunError::Spawn {
        program: program.to_string_lossy().into_owned(),
        source,
    })?;
    let pid = child.id();
    let (tx, rx) = mpsc::channel();
    if let (Some(mut pipe), Some(bytes)) = (child.stdin.take(), feed) {
        // A program that stops reading early closes its end; the failed write
        // is expected then. Dropping the pipe sends end of file.
        thread::spawn(move || {
            let _ = pipe.write_all(&bytes);
        });
    }
    spawn_reader(
        child.stdout.take(),
        Stream::Stdout,
        spec.output_cap,
        tx.clone(),
    );
    spawn_reader(
        child.stderr.take(),
        Stream::Stderr,
        spec.output_cap,
        tx.clone(),
    );
    thread::spawn(move || {
        let status = child.wait();
        let _ = tx.send(Event::Exited(status));
    });
    collect(&rx, pid, start, spec)
}

fn collect(
    rx: &Receiver<Event>,
    pid: u32,
    start: Instant,
    spec: &Spec,
) -> Result<Output, RunError> {
    let mut deadline = start + spec.timeout;
    let mut grace = false;
    let mut status = None;
    let mut elapsed = Duration::ZERO;
    let mut stdout = None;
    let mut stderr = None;
    let mut failure = None;
    let enter_grace = |grace: &mut bool, deadline: &mut Instant| {
        if !*grace {
            *grace = true;
            *deadline = Instant::now() + GRACE;
        }
    };
    while status.is_none() || stdout.is_none() || stderr.is_none() {
        let left = deadline.saturating_duration_since(Instant::now());
        let event = match rx.recv_timeout(left) {
            Ok(event) => event,
            Err(RecvTimeoutError::Timeout) if !grace => {
                failure = Some(RunError::Timeout(spec.timeout));
                kill_group(pid);
                enter_grace(&mut grace, &mut deadline);
                continue;
            }
            Err(_) => return Err(failure.unwrap_or(RunError::Stuck)),
        };
        match event {
            Event::Exited(result) => {
                elapsed = start.elapsed();
                // The run is over; end whatever the program left running in
                // its group, which may still hold the output pipes.
                kill_group(pid);
                status = Some(result.map_err(RunError::Wait)?);
                enter_grace(&mut grace, &mut deadline);
            }
            Event::Output(Stream::Stdout, bytes) => stdout = Some(bytes),
            Event::Output(Stream::Stderr, bytes) => stderr = Some(bytes),
            Event::Overflow(stream) => {
                failure.get_or_insert(RunError::OutputTooLarge {
                    stream: stream.name(),
                    cap: spec.output_cap,
                });
                kill_group(pid);
                match stream {
                    Stream::Stdout => stdout = Some(Vec::new()),
                    Stream::Stderr => stderr = Some(Vec::new()),
                }
                enter_grace(&mut grace, &mut deadline);
            }
        }
    }
    if let Some(failure) = failure {
        return Err(failure);
    }
    match (status, stdout, stderr) {
        (Some(status), Some(stdout), Some(stderr)) => Ok(Output {
            stdout,
            stderr,
            status,
            elapsed,
        }),
        _ => Err(RunError::Stuck),
    }
}

fn spawn_reader<R: Read + Send + 'static>(
    pipe: Option<R>,
    stream: Stream,
    cap: usize,
    tx: Sender<Event>,
) {
    thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(mut pipe) = pipe {
            let mut chunk = vec![0u8; 64 * 1024];
            loop {
                match pipe.read(&mut chunk) {
                    Ok(0) => break,
                    Ok(n) => {
                        if buf.len() + n > cap {
                            let _ = tx.send(Event::Overflow(stream));
                            return;
                        }
                        buf.extend_from_slice(&chunk[..n]);
                    }
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                    Err(_) => break,
                }
            }
        }
        let _ = tx.send(Event::Output(stream, buf));
    });
}

/// Kills the process group led by `pid`. The group id may be gone already
/// (ESRCH), which is fine.
fn kill_group(pid: u32) {
    if let Some(pid) = i32::try_from(pid)
        .ok()
        .and_then(rustix::process::Pid::from_raw)
    {
        let _ = rustix::process::kill_process_group(pid, rustix::process::Signal::KILL);
    }
}

/// An exit status as stored in `expected/exit_code`: the code (`0`, `2`), or
/// `signal N` when a signal ended the program.
pub fn describe_status(status: &ExitStatus) -> String {
    match (status.code(), status.signal()) {
        (Some(code), _) => code.to_string(),
        (None, Some(signal)) => format!("signal {signal}"),
        _ => "unknown".to_string(),
    }
}

/// The environment of every case and of an original's build: nothing from the
/// host except `PATH`, plus the fixed values below. A case's `env` comes last
/// and may override them.
pub fn case_env(home: &Path, extra: &BTreeMap<String, String>) -> Vec<(OsString, OsString)> {
    let mut env: BTreeMap<OsString, OsString> = BTreeMap::new();
    let path = std::env::var_os("PATH").unwrap_or_else(|| "/usr/local/bin:/usr/bin:/bin".into());
    env.insert("PATH".into(), path);
    env.insert("HOME".into(), home.into());
    env.insert("LC_ALL".into(), "C.UTF-8".into());
    env.insert("TZ".into(), "UTC".into());
    env.insert("PYTHONHASHSEED".into(), "0".into());
    env.insert("NO_COLOR".into(), "1".into());
    for (key, value) in extra {
        env.insert(key.into(), value.into());
    }
    env.into_iter().collect()
}

/// Why a case run produced no result.
#[derive(Debug)]
pub enum CaseError {
    Setup(String),
    Run(RunError),
    Workdir(WalkError),
}

impl fmt::Display for CaseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CaseError::Setup(message) => f.write_str(message),
            CaseError::Run(err) => err.fmt(f),
            CaseError::Workdir(err) => write!(f, "실행 뒤 작업 폴더를 읽지 못했습니다: {err}"),
        }
    }
}

impl std::error::Error for CaseError {}

/// Runs `argv` followed by the case's arguments once, by the case rules in
/// `docs/samples.md`: a fresh work folder holding a copy of `input/` as the
/// working directory, a separate empty `HOME`, the clean environment, the
/// case's stdin and time limit. Returns what the run produced and how long it
/// took. The temporary folders are removed before returning.
pub fn run_case(argv: &[OsString], case: &Case) -> Result<(Observed, Duration), CaseError> {
    let root = tempfile::Builder::new()
        .prefix("rustport-case-")
        .tempdir()
        .map_err(|e| CaseError::Setup(format!("임시 폴더를 만들지 못했습니다: {e}")))?;
    let result = run_case_in(root.path(), argv, case);
    fsutil::remove_temp(root);
    result
}

fn run_case_in(
    root: &Path,
    argv: &[OsString],
    case: &Case,
) -> Result<(Observed, Duration), CaseError> {
    let work = root.join("work");
    let home = root.join("home");
    for dir in [&work, &home] {
        fs::create_dir(dir)
            .map_err(|e| CaseError::Setup(format!("임시 폴더를 만들지 못했습니다: {e}")))?;
    }
    let input_dir = case.input_dir();
    let inputs = if input_dir.is_dir() {
        fsutil::copy_tree(&input_dir, &work, TREE_LIMITS, &[])
            .map_err(|e| CaseError::Setup(format!("input 폴더를 복사하지 못했습니다: {e}")))?
    } else {
        BTreeMap::new()
    };

    let mut full_argv = argv.to_vec();
    full_argv.extend(case.args.iter().map(OsString::from));
    let spec = Spec {
        argv: full_argv,
        cwd: work.clone(),
        env: Env::Clean(case_env(&home, &case.env)),
        stdin: match &case.stdin {
            Some(path) => Stdin::File(path.clone()),
            None => Stdin::Null,
        },
        timeout: case.timeout,
        output_cap: MAX_OUTPUT_BYTES,
    };
    let output = run(&spec).map_err(CaseError::Run)?;

    let after = fsutil::read_tree(&work, TREE_LIMITS).map_err(CaseError::Workdir)?;
    let deleted: BTreeSet<String> = inputs
        .keys()
        .filter(|path| !after.contains_key(*path))
        .cloned()
        .collect();
    let files = after
        .into_iter()
        .filter(|(path, content)| inputs.get(path) != Some(content))
        .collect();
    let observed = Observed {
        stdout: output.stdout,
        stderr: output.stderr,
        exit: describe_status(&output.status),
        files,
        deleted,
    };
    Ok((observed, output.elapsed))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sample::StderrMode;

    fn sh(script: &str) -> Spec {
        Spec {
            argv: vec!["/bin/sh".into(), "-c".into(), script.into()],
            cwd: std::env::temp_dir(),
            env: Env::Clean(vec![("PATH".into(), "/usr/bin:/bin".into())]),
            stdin: Stdin::Null,
            timeout: Duration::from_secs(10),
            output_cap: 1024,
        }
    }

    fn case(dir: &Path, args: &[&str]) -> Case {
        Case {
            name: "t".into(),
            dir: dir.to_path_buf(),
            args: args.iter().map(|a| a.to_string()).collect(),
            stdin: None,
            env: BTreeMap::new(),
            stderr: StderrMode::Exact,
            timeout: Duration::from_secs(10),
        }
    }

    #[test]
    fn run_captures_output_and_exit_code() {
        let out = run(&sh("printf 'out\\n'; printf 'err\\n' >&2; exit 3")).unwrap();
        assert_eq!(out.stdout, b"out\n");
        assert_eq!(out.stderr, b"err\n");
        assert_eq!(describe_status(&out.status), "3");
    }

    #[test]
    fn run_reports_signals() {
        let out = run(&sh("kill -TERM $$")).unwrap();
        assert_eq!(describe_status(&out.status), "signal 15");
    }

    #[test]
    fn run_feeds_stdin_bytes() {
        let mut spec = sh("cat");
        spec.stdin = Stdin::Bytes("가나다\n".as_bytes().to_vec());
        assert_eq!(run(&spec).unwrap().stdout, "가나다\n".as_bytes());
    }

    #[test]
    fn run_times_out_and_kills_the_group() {
        let mut spec = sh("sleep 30 & sleep 30; echo never");
        spec.timeout = Duration::from_millis(300);
        let started = Instant::now();
        let err = run(&spec).unwrap_err();
        assert!(matches!(err, RunError::Timeout(_)), "{err}");
        assert!(err.to_string().contains("시간 초과"), "{err}");
        assert!(started.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn run_ends_background_children_after_exit() {
        // The background sleep keeps stdout open; without the group kill this
        // run would wait 30 seconds.
        let started = Instant::now();
        let out = run(&sh("sleep 30 & echo done")).unwrap();
        assert_eq!(out.stdout, b"done\n");
        assert!(started.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn run_stops_output_over_the_cap() {
        let err = run(&sh("while :; do echo yyyyyyyyyyyyyyyy; done")).unwrap_err();
        assert!(
            matches!(
                err,
                RunError::OutputTooLarge {
                    stream: "stdout",
                    cap: 1024
                }
            ),
            "{err}"
        );
    }

    #[test]
    fn run_reports_a_missing_program() {
        let mut spec = sh("");
        spec.argv = vec!["/nonexistent/rustport-program".into()];
        let err = run(&spec).unwrap_err();
        assert!(err.to_string().contains("실행하지 못했습니다"), "{err}");
    }

    #[test]
    fn inherit_env_removes_named_variables() {
        let mut spec = sh("echo ${HOME-unset}");
        spec.env = Env::Inherit {
            remove: vec!["HOME"],
            remove_prefixes: vec![],
        };
        assert_eq!(run(&spec).unwrap().stdout, b"unset\n");
        spec.env = Env::Inherit {
            remove: vec![],
            remove_prefixes: vec!["HOM"],
        };
        assert_eq!(run(&spec).unwrap().stdout, b"unset\n");
    }

    #[test]
    fn case_env_is_clean_and_case_values_win() {
        let mut extra = BTreeMap::new();
        extra.insert("TZ".to_string(), "Asia/Seoul".to_string());
        extra.insert("MODE".to_string(), "x".to_string());
        let env = case_env(Path::new("/h"), &extra);
        let names: Vec<String> = env
            .iter()
            .map(|(k, v)| format!("{}={}", k.to_string_lossy(), v.to_string_lossy()))
            .filter(|kv| !kv.starts_with("PATH="))
            .collect();
        assert_eq!(
            names,
            [
                "HOME=/h",
                "LC_ALL=C.UTF-8",
                "MODE=x",
                "NO_COLOR=1",
                "PYTHONHASHSEED=0",
                "TZ=Asia/Seoul"
            ]
        );
    }

    #[test]
    fn run_case_reports_new_changed_and_deleted_files() {
        let dir = tempfile::tempdir().unwrap();
        let input = dir.path().join("input");
        fs::create_dir_all(input.join("sub")).unwrap();
        fs::write(input.join("same.txt"), "same\n").unwrap();
        fs::write(input.join("edit.txt"), "old\n").unwrap();
        fs::write(input.join("sub/gone.txt"), "bye\n").unwrap();
        let script = "echo new > made.txt; echo new > edit.txt; rm sub/gone.txt; env | sort | grep -v '^PATH=' | grep -v '^PWD=' | grep -v '^SHLVL=' | grep -v '^_='; pwd >&2";
        let argv: Vec<OsString> = vec!["/bin/sh".into(), "-c".into(), script.into()];
        let (observed, _) = run_case(&argv, &case(dir.path(), &[])).unwrap();
        assert_eq!(
            observed.files.keys().collect::<Vec<_>>(),
            ["edit.txt", "made.txt"]
        );
        assert_eq!(
            observed.deleted.iter().collect::<Vec<_>>(),
            ["sub/gone.txt"]
        );
        let env = String::from_utf8(observed.stdout).unwrap();
        let names: Vec<&str> = env.lines().map(|l| l.split('=').next().unwrap()).collect();
        assert_eq!(
            names,
            ["HOME", "LC_ALL", "NO_COLOR", "PYTHONHASHSEED", "TZ"]
        );
        let cwd = String::from_utf8(observed.stderr).unwrap();
        assert!(cwd.trim_end().ends_with("/work"), "{cwd}");
        assert!(
            !cwd.contains(&*dir.path().to_string_lossy()),
            "ran inside the case folder: {cwd}"
        );
        assert_eq!(fs::read_to_string(input.join("edit.txt")).unwrap(), "old\n");
    }

    #[test]
    fn run_case_passes_arguments_and_stdin_file() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("in.txt"), "from stdin\n").unwrap();
        let mut c = case(dir.path(), &["a b", "가"]);
        c.stdin = Some(dir.path().join("in.txt"));
        let argv: Vec<OsString> = vec![
            "/bin/sh".into(),
            "-c".into(),
            "printf '%s|' \"$@\"; cat".into(),
            "sh".into(),
        ];
        let (observed, _) = run_case(&argv, &c).unwrap();
        assert_eq!(
            String::from_utf8(observed.stdout).unwrap(),
            "a b|가|from stdin\n"
        );
        assert_eq!(observed.exit, "0");
    }
}
