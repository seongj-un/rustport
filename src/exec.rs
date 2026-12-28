//! Running a program with a chosen environment, a time limit and capped
//! output, and running one case of a sample in a fresh work folder.
//!
//! Every child process of rustport is started through [`run`] (directly or
//! through [`run_case`]); nothing else may spawn one. rustport is a child
//! subreaper, and after each run it kills and reaps every child that no
//! running [`run`] is waiting for, as an orphan the program left behind. A
//! child started with `std::process::Command` elsewhere is such a child and
//! may be killed at any moment. To run something without confinement, leave
//! [`Spec::confine`] `None` (`docs/sandbox.md`).

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::{OsStr, OsString};
use std::fmt;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard, Once, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use crate::fsutil::{self, TREE_LIMITS, WalkError};
use crate::outcome::Observed;
use crate::sample::Case;
use crate::sandbox::{Confinement, Isolation, Limits, Policy, Stage};
use crate::text::{escape_controls, percent_encoded};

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
    /// Resource limits for the program and everything it starts.
    pub limits: Option<Limits>,
    /// Landlock rules and the seccomp filter, entered before the program starts.
    pub confine: Option<Arc<Confinement>>,
}

/// `text` without the `../..` it ends with, if it does: `see ../..` is
/// `see `, `a/../..` is `a/`, and `wait..` stays.
fn before_climb(text: &[u8]) -> &[u8] {
    let (mut kept, mut rest) = (text, text);
    while let Some(before) = rest.strip_suffix(b"..") {
        match before.split_last() {
            Some((b'/', up)) => (kept, rest) = (before, up),
            // The end of a name.
            Some((c, _)) if c.is_ascii_alphanumeric() || b"._-".contains(c) || *c >= 0x80 => break,
            _ => return before,
        }
    }
    kept
}

/// `bytes` with `to` wherever the path `from` stands. A `../..` right before
/// it goes too: the program worked out where `from` is from its folder
/// (`os.path.relpath`), how deep that is differs on every machine, and next
/// to the file that is `to` as well.
fn replace_path(bytes: Vec<u8>, from: &[u8], to: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut rest = bytes.as_slice();
    while let Some(at) = rest.windows(from.len()).position(|w| w == from) {
        out.extend_from_slice(before_climb(&rest[..at]));
        out.extend_from_slice(to);
        rest = &rest[at + from.len()..];
    }
    if rest.len() == bytes.len() {
        return bytes;
    }
    out.extend_from_slice(rest);
    out
}

/// `text` in ASCII, the rest as `json.dumps` writes it: `\ud55c`.
fn ascii_escaped(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for unit in text.encode_utf16() {
        match u8::try_from(unit) {
            Ok(byte) if byte.is_ascii() => out.push(byte.into()),
            _ => out.push_str(&format!("\\u{unit:04x}")),
        }
    }
    out
}

/// The ways a program may write the path of `script`, each with the file's
/// name in it: as it is, in ASCII ([`ascii_escaped`]) and as in a file URL
/// (`import.meta.url`), which are the same for most paths.
fn spellings(script: &Path) -> Vec<(Vec<u8>, Vec<u8>)> {
    use std::os::unix::ffi::OsStrExt;
    let path = script.as_os_str().as_bytes();
    let mut all = vec![path.to_vec()];
    all.extend(script.to_str().map(|text| ascii_escaped(text).into_bytes()));
    all.push(percent_encoded(path).into_bytes());
    all.dedup();
    all.into_iter()
        .filter_map(|path| {
            let name = path.rsplit(|b| *b == b'/').next()?.to_vec();
            (!name.is_empty()).then_some((path, name))
        })
        .collect()
}

/// How the programs of one command run: confined with a Landlock ABI, or
/// not, what they may read besides the system folders, the name a built
/// program sees as its own, and the script whose path is left out of what a
/// case shows ([`spellings`]).
#[derive(Debug, Clone)]
pub struct Jail {
    abi: Option<u32>,
    policy: Policy,
    name: Option<String>,
    script: Vec<(Vec<u8>, Vec<u8>)>,
}

impl Jail {
    /// Programs under `isolation`, allowed `policy` plus their own work
    /// folders.
    pub fn new(isolation: Isolation, policy: Policy) -> Jail {
        Jail {
            abi: match isolation {
                Isolation::Confined { abi } => Some(abi),
                Isolation::Off => None,
            },
            policy,
            name: None,
            script: Vec::new(),
        }
    }

    /// The cases' programs get `name` as `argv[0]` instead of the path they
    /// are started by (issue #190): a built program lies in a temporary or
    /// target folder, so a usage line that prints its path would differ with
    /// every command and between the original and the conversion.
    pub fn named(mut self, name: &str) -> Jail {
        self.name = Some(name.to_string());
        self
    }

    /// Where the cases' programs print or write the path of `script`, the
    /// run shows its file name. An interpreter hands the program the path
    /// it was started with (`sys.argv[0]`, `process.argv[1]`), another one
    /// on every machine; `python3 main.py` typed next to the file gives
    /// `main.py`, and so does the converted program.
    pub fn script(mut self, script: Option<PathBuf>) -> Jail {
        self.script = script.as_deref().map(spellings).unwrap_or_default();
        self
    }

    /// `bytes` as a case shows them ([`Jail::script`]).
    fn shown(&self, bytes: Vec<u8>) -> Vec<u8> {
        self.script
            .iter()
            .fold(bytes, |bytes, (path, name)| replace_path(bytes, path, name))
    }

    /// No confinement (resource limits still apply).
    pub fn open() -> Jail {
        Jail {
            abi: None,
            policy: Policy::default(),
            name: None,
            script: Vec::new(),
        }
    }

    pub fn is_confined(&self) -> bool {
        self.abi.is_some()
    }

    /// The confinement for one build (an original's build command, cargo, a
    /// frontend) that may write in `write` folders.
    pub fn confine(&self, write: &[&Path]) -> io::Result<Option<Arc<Confinement>>> {
        self.confine_for(write, &[], Stage::Build)
    }

    /// The confinement for one case run that may write in `write` folders
    /// and read `read` files: mode changes succeed without doing anything
    /// (`docs/sandbox.md`).
    pub fn confine_case(
        &self,
        write: &[&Path],
        read: &[&Path],
    ) -> io::Result<Option<Arc<Confinement>>> {
        self.confine_for(write, read, Stage::Case)
    }

    fn confine_for(
        &self,
        write: &[&Path],
        read: &[&Path],
        stage: Stage,
    ) -> io::Result<Option<Arc<Confinement>>> {
        let Some(abi) = self.abi else {
            return Ok(None);
        };
        let mut policy = self.policy.clone();
        for dir in write {
            policy.write(dir);
        }
        for file in read {
            policy.read(file);
        }
        policy.confine(abi, stage).map(|c| Some(Arc::new(c)))
    }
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
    /// The child's status and when it exited.
    Exited(io::Result<ExitStatus>, Instant),
    Output(Stream, Vec<u8>),
    Overflow(Stream),
}

/// Direct children some [`run`] is waiting on. Orphan cleanup never touches
/// them; a spawn holds this lock, so no cleanup sees a child before it is
/// listed here.
static LIVE: Mutex<BTreeSet<i32>> = Mutex::new(BTreeSet::new());
/// One orphan cleanup at a time, so two runs never kill and reap one pid.
static REAPING: Mutex<()> = Mutex::new(());
static SUBREAPER: Once = Once::new();
/// How long orphan cleanup waits for killed orphans to be reaped.
const ORPHAN_WAIT: Duration = Duration::from_secs(2);

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Makes this process the child subreaper (`PR_SET_CHILD_SUBREAPER`): a
/// process that left its group with `setsid` and outlived its parent is
/// re-parented to rustport instead of init, where [`end_orphans`] finds it.
fn become_subreaper() {
    SUBREAPER.call_once(|| {
        if let Err(e) = rustix::process::set_child_subreaper(Some(rustix::process::getpid())) {
            note!("경고: 자손 프로세스 회수 설정(PR_SET_CHILD_SUBREAPER)에 실패했습니다: {e}");
        }
    });
}

/// The process group a run's child leads. The group is killed only while the
/// child is not reaped yet, so its id cannot belong to another group by then.
struct Group {
    pid: i32,
    reaped: Mutex<bool>,
}

impl Group {
    fn kill(&self) {
        let reaped = lock(&self.reaped);
        if !*reaped {
            kill_group(self.pid);
        }
    }
}

/// Ends every child of this process that no run is waiting on (orphans of
/// finished runs re-parented here), then reaps them. Killing a process makes
/// its own children orphans in turn, so this repeats until none are left or
/// [`ORPHAN_WAIT`] has passed.
fn end_orphans() {
    let _one_at_a_time = lock(&REAPING);
    let me = rustix::process::getpid().as_raw_nonzero().get();
    let deadline = Instant::now() + ORPHAN_WAIT;
    loop {
        let orphans: Vec<i32> = {
            let live = lock(&LIVE);
            let orphans: Vec<i32> = children_of(me)
                .into_iter()
                .filter(|pid| !live.contains(pid))
                .collect();
            for &pid in &orphans {
                if let Some(pid) = rustix::process::Pid::from_raw(pid) {
                    let _ = rustix::process::kill_process(pid, rustix::process::Signal::KILL);
                }
            }
            orphans
        };
        if orphans.is_empty() {
            return;
        }
        for pid in orphans {
            reap(pid, deadline);
        }
        if Instant::now() >= deadline {
            return;
        }
    }
}

/// Waits (without blocking past `deadline`) until the killed child `pid` can
/// be reaped, and reaps it.
fn reap(pid: i32, deadline: Instant) {
    let Some(pid) = rustix::process::Pid::from_raw(pid) else {
        return;
    };
    loop {
        match rustix::process::waitpid(Some(pid), rustix::process::WaitOptions::NOHANG) {
            Ok(Some(_)) | Err(_) => return,
            Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(5)),
            Ok(None) => return,
        }
    }
}

/// Process ids whose parent is `parent`, from `/proc/<pid>/stat`.
fn children_of(parent: i32) -> Vec<i32> {
    let Ok(entries) = fs::read_dir("/proc") else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter_map(|entry| {
            let pid: i32 = entry.file_name().to_str()?.parse().ok()?;
            let stat = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
            // The name in parentheses may hold spaces; fields after it are
            // the state, then the parent id.
            let after = &stat[stat.rfind(')')? + 1..];
            let ppid: i32 = after.split_whitespace().nth(1)?.parse().ok()?;
            (ppid == parent).then_some(pid)
        })
        .collect()
}

/// Waits until `pid` has exited without reaping it.
fn wait_exit_unreaped(pid: i32) {
    let Some(pid) = rustix::process::Pid::from_raw(pid) else {
        return;
    };
    let options = rustix::process::WaitIdOptions::EXITED | rustix::process::WaitIdOptions::NOWAIT;
    loop {
        match rustix::process::waitid(rustix::process::WaitId::Pid(pid), options) {
            Err(rustix::io::Errno::INTR) => continue,
            _ => return,
        }
    }
}

/// Runs one program to completion.
///
/// The child leads its own process group. When it exits, times out or writes
/// more than `output_cap`, the whole group is killed, so processes it left in
/// the background cannot keep the output pipes open or outlive the run.
/// Processes that left the group (`setsid`) are re-parented to rustport (the
/// child subreaper) once their parent ends, and are killed and reaped when
/// the child exits.
pub fn run(spec: &Spec) -> Result<Output, RunError> {
    run_named(spec, None)
}

/// [`run`] with `name` as the program's `argv[0]`; the program started is
/// still the one `spec` names.
fn run_named(spec: &Spec, name: Option<&OsStr>) -> Result<Output, RunError> {
    let Some((program, args)) = spec.argv.split_first() else {
        return Err(RunError::Spawn {
            program: String::new(),
            source: io::Error::new(io::ErrorKind::InvalidInput, "empty command"),
        });
    };
    // The one place a child starts (`clippy.toml`): orphan cleanup must
    // know every child some run waits on.
    #[allow(clippy::disallowed_methods)]
    let mut command = Command::new(program);
    command
        .args(args)
        .current_dir(&spec.cwd)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(name) = name {
        command.arg0(name);
    }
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

    let limits = match &spec.limits {
        Some(limits) => Some(limits.prepare().map_err(|source| RunError::Spawn {
            program: program.to_string_lossy().into_owned(),
            source,
        })?),
        None => None,
    };
    let confine = spec.confine.clone();
    // SAFETY: the closure only makes system calls (setsid, setrlimit,
    // umask, prctl, landlock_restrict_self) on data prepared before the
    // fork, which is safe between fork and exec.
    unsafe {
        command.pre_exec(move || {
            // A new session, not only a new process group: a program could
            // otherwise move into the group of the shell that started
            // rustport (`setpgid`) and signal it. The session's group id is
            // the child's pid, which the group kill below relies on.
            if libc::setsid() < 0 {
                return Err(io::Error::last_os_error());
            }
            if let Some(limits) = &limits {
                limits.apply()?;
            }
            if let Some(confine) = &confine {
                confine.enter()?;
            }
            Ok(())
        });
    }

    become_subreaper();
    let (start, mut child) = {
        let mut live = lock(&LIVE);
        let start = Instant::now();
        let child = command.spawn().map_err(|source| RunError::Spawn {
            program: program.to_string_lossy().into_owned(),
            source,
        })?;
        live.insert(child.id() as i32);
        (start, child)
    };
    let pid = child.id() as i32;
    let group = Arc::new(Group {
        pid,
        reaped: Mutex::new(false),
    });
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
    let waiter_group = Arc::clone(&group);
    thread::spawn(move || {
        // The run is over once the child exits; end whatever it left
        // running in its group (which may still hold the output pipes) before
        // reaping it, then whatever left the group.
        wait_exit_unreaped(pid);
        let exited_at = Instant::now();
        waiter_group.kill();
        let status = {
            let mut reaped = lock(&waiter_group.reaped);
            let status = child.wait();
            *reaped = true;
            status
        };
        lock(&LIVE).remove(&pid);
        end_orphans();
        let _ = tx.send(Event::Exited(status, exited_at));
    });
    collect(&rx, &group, start, spec)
}

fn collect(
    rx: &Receiver<Event>,
    group: &Group,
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
                group.kill();
                enter_grace(&mut grace, &mut deadline);
                continue;
            }
            Err(_) => return Err(failure.unwrap_or(RunError::Stuck)),
        };
        match event {
            Event::Exited(result, exited_at) => {
                elapsed = exited_at.saturating_duration_since(start);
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
                group.kill();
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

/// Kills the process group led by `pid`. The group may be gone already
/// (ESRCH), which is fine.
fn kill_group(pid: i32) {
    if let Some(pid) = rustix::process::Pid::from_raw(pid) {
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
/// host except `PATH`, plus the fixed values below (`HOME` and `TMPDIR` are
/// empty folders of the run). A case's `env` comes last and may override them.
pub fn case_env(
    home: &Path,
    tmp: &Path,
    extra: &BTreeMap<String, String>,
) -> Vec<(OsString, OsString)> {
    let mut env: BTreeMap<OsString, OsString> = BTreeMap::new();
    env.insert("PATH".into(), crate::sandbox::host_path());
    env.insert("HOME".into(), home.into());
    env.insert("TMPDIR".into(), tmp.into());
    env.insert("LC_ALL".into(), "C.UTF-8".into());
    env.insert("TZ".into(), "UTC".into());
    env.insert("PYTHONHASHSEED".into(), "0".into());
    env.insert("NO_COLOR".into(), "1".into());
    for (key, value) in extra {
        env.insert(key.into(), value.into());
    }
    env.into_iter().collect()
}

/// What every run of the Go toolchain adds to [`case_env`] (stage 4
/// decision, `docs/convert-go.md`): the installed Go only, no network, no
/// module downloads or workspaces, no cgo, and its caches in `tmp`, a
/// folder of the run that is removed with it. Nothing is read from the
/// user's Go settings (`GOENV=off`) and nothing is reported
/// (`GOTELEMETRY=off`). `-buildvcs=false`: a build never runs git for
/// version control stamping. In a checkout with a `.git` folder Go would
/// run `git status`, which fails with 128 inside the confinement (it may
/// not read the repository), and the build fails with it.
pub fn go_env(tmp: &Path) -> BTreeMap<String, String> {
    let path = |sub: &str| tmp.join(sub).to_string_lossy().into_owned();
    BTreeMap::from([
        ("GOTOOLCHAIN".into(), "local".into()),
        ("GOPROXY".into(), "off".into()),
        ("GOFLAGS".into(), "-mod=mod -buildvcs=false".into()),
        ("CGO_ENABLED".into(), "0".into()),
        ("GOWORK".into(), "off".into()),
        ("GOENV".into(), "off".into()),
        ("GOTELEMETRY".into(), "off".into()),
        ("GOCACHE".into(), path("go-build")),
        ("GOPATH".into(), path("go")),
        ("GOMODCACHE".into(), path("go/pkg/mod")),
    ])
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
            CaseError::Setup(message) => f.write_str(&escape_controls(message)),
            CaseError::Run(err) => err.fmt(f),
            CaseError::Workdir(err) => write!(f, "실행 뒤 작업 폴더를 읽지 못했습니다: {err}"),
        }
    }
}

impl std::error::Error for CaseError {}

/// Runs `argv` followed by the case's arguments once, by the case rules in
/// `docs/samples.md`: a fresh work folder holding a copy of `input/` as the
/// working directory, a separate empty `HOME` and `TMPDIR`, the clean
/// environment, the case's stdin and time limit, the case resource limits,
/// and `jail`'s confinement with write access to those folders only, under
/// the name `jail` gives the program ([`Jail::named`]). Returns what the run
/// produced, without the path of the program's script ([`Jail::script`]),
/// and how long it took. The temporary folders are removed before returning.
pub fn run_case(
    argv: &[OsString],
    case: &Case,
    jail: &Jail,
) -> Result<(Observed, Duration), CaseError> {
    run_case_with(argv, case, jail, Limits::CASE)
}

/// Runs the case as [`run_case`] does but with umask 0, and returns only
/// the permission bits of what it made (review of PR #74): with no mask
/// they are the bits the program asked for, which the rules' caps bound,
/// where the case umask 0o022 hides the group and other write bits
/// (0o664 is recorded 0o644). The kernel may still add setgid to a folder
/// made in a setgid folder; the caps' comparison leaves that bit out
/// ([`crate::skeleton::REQUESTABLE_BITS`]). Its output is not compared.
pub fn requested_modes(
    argv: &[OsString],
    case: &Case,
    jail: &Jail,
) -> Result<BTreeMap<String, u32>, CaseError> {
    let limits = Limits {
        umask: Some(0),
        ..Limits::CASE
    };
    let (observed, _) = run_case_with(argv, case, jail, limits)?;
    Ok(observed.modes.unwrap_or_default())
}

fn run_case_with(
    argv: &[OsString],
    case: &Case,
    jail: &Jail,
    limits: Limits,
) -> Result<(Observed, Duration), CaseError> {
    use std::os::unix::fs::PermissionsExt;
    let root = fsutil::temp_dir("rustport-case-")
        .map_err(|e| CaseError::Setup(format!("임시 폴더를 만들지 못했습니다: {e}")))?;
    // Issue #79: under a setgid cache folder the new folder is setgid too,
    // and Linux would give every folder made below it setgid (`2755` in
    // modes.json): a recording would then depend on the cache folder.
    // Plain 0o700 before anything is made inside.
    if let Err(e) = fs::set_permissions(root.path(), fs::Permissions::from_mode(0o700)) {
        fsutil::remove_temp(root);
        return Err(CaseError::Setup(format!(
            "임시 폴더 권한을 정하지 못했습니다: {e}"
        )));
    }
    let result = run_case_in(root.path(), argv, case, jail, limits);
    fsutil::remove_temp(root);
    result
}

fn run_case_in(
    root: &Path,
    argv: &[OsString],
    case: &Case,
    jail: &Jail,
    limits: Limits,
) -> Result<(Observed, Duration), CaseError> {
    let work = root.join("work");
    let home = root.join("home");
    let tmp = root.join("tmp");
    for dir in [&work, &home, &tmp] {
        fs::create_dir(dir)
            .map_err(|e| CaseError::Setup(format!("임시 폴더를 만들지 못했습니다: {e}")))?;
    }
    let copy_failed = |e: &dyn std::fmt::Display| {
        CaseError::Setup(format!("input 폴더를 복사하지 못했습니다: {e}"))
    };
    let inputs = match case.real_input_dir().map_err(|e| copy_failed(&e))? {
        Some(input_dir) => {
            fsutil::copy_tree(&input_dir, &work, TREE_LIMITS, &[]).map_err(|e| copy_failed(&e))?
        }
        None => BTreeMap::new(),
    };
    // The modes a case compares must not depend on the checkout's umask:
    // inputs are 0o644 (0o755 with an execute bit) and folders 0o755.
    let before = settle_input_modes(&work)?;

    // The stdin file is copied next to the work folder: a program that
    // opens `/dev/stdin` by path opens the file itself again, and Landlock
    // allows that only for this file, read only (the case folder, with
    // `expected/`, stays out of reach). It is copied before the rules are
    // made: they skip paths that do not exist.
    // The case was checked when it was loaded, but the copy happens out
    // here, unconfined: the file is opened again without following a link
    // (a folder of the case swapped for one since then is refused).
    let copy_failed =
        |e: io::Error| CaseError::Setup(format!("stdin 파일을 복사하지 못했습니다: {e}"));
    let stdin = match case.stdin_rel().map_err(copy_failed)? {
        Some(rel) => {
            let copy = root.join("stdin");
            let mut from = fsutil::open_below(&case.dir, &rel).map_err(copy_failed)?;
            let mut to = File::options()
                .write(true)
                .create_new(true)
                .open(&copy)
                .map_err(copy_failed)?;
            io::copy(&mut from, &mut to).map_err(copy_failed)?;
            Stdin::File(copy)
        }
        None => Stdin::Null,
    };
    // Writes only in the work folder, `HOME` and `TMPDIR` (issue #71): not
    // in the run's folder above them, where nothing would be compared.
    let stdin_copy = root.join("stdin");
    let confine = jail
        .confine_case(&[&work, &home, &tmp], &[&stdin_copy])
        .map_err(|e| CaseError::Setup(e.to_string()))?;

    let mut full_argv = argv.to_vec();
    full_argv.extend(case.args.iter().map(OsString::from));
    let spec = Spec {
        argv: full_argv,
        cwd: work.clone(),
        env: Env::Clean(case_env(&home, &tmp, &case.env)),
        stdin,
        timeout: case.timeout,
        output_cap: MAX_OUTPUT_BYTES,
        limits: Some(limits),
        confine,
    };
    let output = run_named(&spec, jail.name.as_deref().map(OsStr::new)).map_err(CaseError::Run)?;

    let after = fsutil::read_tree(&work, TREE_LIMITS).map_err(CaseError::Workdir)?;
    let deleted: BTreeSet<String> = inputs
        .keys()
        .filter(|path| !after.contains_key(*path))
        .cloned()
        .collect();
    let files: BTreeMap<String, Vec<u8>> = after
        .into_iter()
        .filter(|(path, content)| inputs.get(path) != Some(content))
        .map(|(path, content)| (path, jail.shown(content)))
        .collect();
    let modes = written_modes(&before, &files, &work, &home, &tmp)?;
    let observed = Observed {
        stdout: jail.shown(output.stdout),
        stderr: jail.shown(output.stderr),
        exit: describe_status(&output.status),
        files,
        deleted,
        modes: Some(modes),
    };
    Ok((observed, output.elapsed))
}

/// Gives the copied inputs fixed modes (files 0o644, or 0o755 with an
/// execute bit; folders 0o755) and returns them as [`fsutil::entry_modes`]
/// lists them.
fn settle_input_modes(work: &Path) -> Result<BTreeMap<String, u32>, CaseError> {
    use std::os::unix::fs::PermissionsExt;
    let found = fsutil::entry_modes(work, TREE_LIMITS)
        .map_err(|e| CaseError::Setup(format!("input 폴더를 복사하지 못했습니다: {e}")))?;
    let mut settled = BTreeMap::new();
    for (rel, mode) in found {
        let fixed = if rel.ends_with('/') || mode & 0o111 != 0 {
            0o755
        } else {
            0o644
        };
        fs::set_permissions(
            work.join(rel.trim_end_matches('/')),
            fs::Permissions::from_mode(fixed),
        )
        .map_err(|e| CaseError::Setup(format!("input 폴더를 복사하지 못했습니다: {rel}: {e}")))?;
        settled.insert(rel, fixed);
    }
    Ok(settled)
}

/// The permission bits of what a run made or changed (issue #71): in the
/// work folder every file it created or changed and every folder it made
/// (`out/`), and every file and folder it left in `HOME` and `TMPDIR`,
/// which start empty (`/HOME/..`, `/TMPDIR/..`: a path in the work folder
/// never starts with `/`).
fn written_modes(
    before: &BTreeMap<String, u32>,
    files: &BTreeMap<String, Vec<u8>>,
    work: &Path,
    home: &Path,
    tmp: &Path,
) -> Result<BTreeMap<String, u32>, CaseError> {
    let mut modes: BTreeMap<String, u32> = fsutil::entry_modes(work, TREE_LIMITS)
        .map_err(CaseError::Workdir)?
        .into_iter()
        .filter(|(path, mode)| files.contains_key(path) || before.get(path) != Some(mode))
        .collect();
    for (prefix, dir) in [("/HOME/", home), ("/TMPDIR/", tmp)] {
        for (path, mode) in fsutil::entry_modes(dir, TREE_LIMITS).map_err(CaseError::Workdir)? {
            modes.insert(format!("{prefix}{path}"), mode);
        }
    }
    Ok(modes)
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt;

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
            limits: None,
            confine: None,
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

    /// The stdin file is opened again for every run without following a
    /// link: a folder of the case that became a link after the case was
    /// loaded is refused, not read through.
    #[test]
    fn a_case_folder_swapped_for_a_link_is_not_read_as_stdin() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("case");
        fs::create_dir_all(dir.join("d")).unwrap();
        fs::create_dir_all(tmp.path().join("out")).unwrap();
        fs::write(dir.join("d/in.txt"), "hello\n").unwrap();
        fs::write(tmp.path().join("out/in.txt"), "SECRET\n").unwrap();
        let mut case = case(&dir, &[]);
        case.stdin = Some(dir.join("d/in.txt"));
        let argv = vec![OsString::from("/bin/cat")];
        let (observed, _) = run_case(&argv, &case, &Jail::open()).unwrap();
        assert_eq!(observed.stdout, b"hello\n");

        fs::rename(dir.join("d"), dir.join("d-real")).unwrap();
        std::os::unix::fs::symlink(tmp.path().join("out"), dir.join("d")).unwrap();
        let message = match run_case(&argv, &case, &Jail::open()) {
            Err(CaseError::Setup(message)) => message,
            other => panic!("the link was followed: {:?}", other.map(|(o, _)| o.stdout)),
        };
        assert!(message.contains("link: "), "{message}");

        // A stdin path outside the case folder is not opened at all.
        case.stdin = Some(tmp.path().join("out/in.txt"));
        assert!(matches!(
            run_case(&argv, &case, &Jail::open()),
            Err(CaseError::Setup(_))
        ));
    }

    /// Issue #190: a named program is started from its path and sees the
    /// name as `argv[0]`, one without a name sees the path.
    #[test]
    fn a_case_sees_the_name_its_jail_gives_the_program() {
        let dir = tempfile::tempdir().unwrap();
        let argv: Vec<OsString> = vec!["/bin/sh".into(), "-c".into(), "echo \"$0\"".into()];
        for (jail, seen) in [
            (Jail::open(), "/bin/sh\n"),
            (Jail::open().named("word-stat"), "word-stat\n"),
        ] {
            let (observed, _) = run_case(&argv, &case(dir.path(), &[]), &jail).unwrap();
            assert_eq!(String::from_utf8_lossy(&observed.stdout), seen);
            assert_eq!(observed.exit, "0");
        }
    }

    /// Issue #190: the path of the script an interpreter was given is its
    /// file name in what the case shows, wherever it stands; the program
    /// itself still sees the path. Another file of the folder, and a run
    /// without a script, keep theirs.
    #[test]
    fn a_case_shows_the_name_of_its_script_not_the_path() {
        let dir = tempfile::tempdir().unwrap();
        let script = dir.path().join("main.sh");
        fs::write(
            &script,
            "echo \"$0$0 $0.bak ${0%.sh}.txt\"\necho \"usage: $0\" >&2\nprintf %s \"$0\" > log\n[ -f \"$0\" ]\n",
        )
        .unwrap();
        let argv: Vec<OsString> = vec!["/bin/sh".into(), script.clone().into()];
        let here = dir.path().display();
        let full = script.display();
        for (jail, stdout, name) in [
            (
                Jail::open().script(Some(script.clone())),
                format!("main.shmain.sh main.sh.bak {here}/main.txt\n"),
                "main.sh".to_string(),
            ),
            (
                Jail::open(),
                format!("{full}{full} {full}.bak {here}/main.txt\n"),
                full.to_string(),
            ),
        ] {
            let (observed, _) = run_case(&argv, &case(dir.path(), &[]), &jail).unwrap();
            assert_eq!(String::from_utf8_lossy(&observed.stdout), stdout);
            assert_eq!(
                String::from_utf8_lossy(&observed.stderr),
                format!("usage: {name}\n")
            );
            assert_eq!(String::from_utf8_lossy(&observed.files["log"]), name);
            assert_eq!(observed.exit, "0");
        }
    }

    /// Issue #225: a program that writes the path in ASCII, as a URL or as
    /// the way to it from its folder shows the file's name too.
    #[test]
    fn a_script_is_its_name_however_its_path_is_written() {
        let jail = Jail::open().script(Some("/home/나/a b/src/main.py".into()));
        for (text, shown) in [
            ("/home/나/a b/src/main.py", "main.py"),
            (r#"["/home/\ub098/a b/src/main.py"]"#, r#"["main.py"]"#),
            (
                "file:///home/%EB%82%98/a%20b/src/main.py:1:7",
                "file://main.py:1:7",
            ),
            ("../../../home/나/a b/src/main.py", "main.py"),
            (r#""../../home/\ub098/a b/src/main.py""#, r#""main.py""#),
            // Another file of the folder keeps its path.
            ("/home/나/a b/src/util.py", "/home/나/a b/src/util.py"),
        ] {
            let got = jail.shown(text.into());
            assert_eq!(String::from_utf8_lossy(&got), shown, "{text}");
        }
        // The file's own name is written the same way.
        let jail = Jail::open().script(Some("/p/src/가.ts".into()));
        for (text, shown) in [
            ("/p/src/가.ts", "가.ts"),
            (r"/p/src/\uac00.ts", r"\uac00.ts"),
            ("/p/src/%EA%B0%80.ts", "%EA%B0%80.ts"),
        ] {
            assert_eq!(String::from_utf8_lossy(&jail.shown(text.into())), shown);
        }
        // Most paths have one spelling.
        assert_eq!(
            spellings(Path::new("/p/src/main.py")),
            [(b"/p/src/main.py".to_vec(), b"main.py".to_vec())]
        );
        assert!(Jail::open().script(None).script.is_empty());
    }

    #[test]
    fn replace_path_takes_every_place_and_leaves_the_rest() {
        for (text, want) in [
            ("", ""),
            ("/a", "/a"),
            ("/a/b", "b"),
            ("/a/b/a/b", "bb"),
            ("x/a/b\n/a/bc/a/", "xb\nbc/a/"),
            ("//a/b", "/b"),
            // The way up from the program's folder is part of the path.
            ("../a/b", "b"),
            ("../../../a/b.bak", "b.bak"),
            ("\"../../a/b\" ../a/b", "\"b\" b"),
            ("x/../../a/b", "x/b"),
            ("./../a/b", "./b"),
            ("../..\n/a/b", "../..\nb"),
            ("../../a/c", "../../a/c"),
            // The end of a name or a sentence is not.
            ("x../a/b", "x..b"),
            (".../a/b", "...b"),
            ("가../a/b", "가..b"),
            ("../x../a/b", "../x..b"),
        ] {
            let got = replace_path(text.into(), b"/a/b", b"b");
            assert_eq!(String::from_utf8_lossy(&got), want, "{text}");
        }
    }

    /// The input folder is looked at again for every run: one that became
    /// a link after the case was loaded is refused, not copied through.
    #[test]
    fn an_input_folder_swapped_for_a_link_is_not_copied() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("case");
        fs::create_dir_all(dir.join("input")).unwrap();
        fs::create_dir_all(tmp.path().join("out")).unwrap();
        fs::write(dir.join("input/in.txt"), "hello\n").unwrap();
        fs::write(tmp.path().join("out/in.txt"), "SECRET\n").unwrap();
        let case = case(&dir, &[]);
        let argv = vec![OsString::from("/bin/cat"), OsString::from("in.txt")];
        let (observed, _) = run_case(&argv, &case, &Jail::open()).unwrap();
        assert_eq!(observed.stdout, b"hello\n");

        fs::rename(dir.join("input"), dir.join("input-real")).unwrap();
        std::os::unix::fs::symlink(tmp.path().join("out"), dir.join("input")).unwrap();
        let message = match run_case(&argv, &case, &Jail::open()) {
            Err(CaseError::Setup(message)) => message,
            other => panic!("the link was followed: {:?}", other.map(|(o, _)| o.stdout)),
        };
        assert!(message.contains("link: "), "{message}");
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
    fn runs_start_their_own_session() {
        // Field 6 of /proc/<pid>/stat is the session id, field 5 the group.
        let out = run(&sh("echo $$; cut -d' ' -f5,6 /proc/$$/stat")).unwrap();
        let text = String::from_utf8(out.stdout).unwrap();
        let pid = text.lines().next().unwrap();
        assert_eq!(text, format!("{pid}\n{pid} {pid}\n"), "group and session");
    }

    #[test]
    fn run_feeds_stdin_bytes() {
        let mut spec = sh("cat");
        spec.stdin = Stdin::Bytes("가나다\n".as_bytes().to_vec());
        assert_eq!(run(&spec).unwrap().stdout, "가나다\n".as_bytes());
    }

    /// Waits long enough for a background `sleep 1; touch` to have written
    /// its marker, then says whether it did.
    fn marker_written(marker: &Path) -> bool {
        thread::sleep(Duration::from_millis(1500));
        marker.exists()
    }

    #[test]
    fn run_times_out_and_kills_the_group() {
        let dir = tempfile::tempdir().unwrap();
        let marker = dir.path().join("marker");
        let mut spec = sh(&format!(
            "(sleep 1; touch '{}') & sleep 30; echo never",
            marker.display()
        ));
        spec.timeout = Duration::from_millis(300);
        let started = Instant::now();
        let err = run(&spec).unwrap_err();
        assert!(matches!(err, RunError::Timeout(_)), "{err}");
        assert!(err.to_string().contains("시간 초과"), "{err}");
        // Shorter than GRACE: without the group kill the open pipes would
        // hold the run until GRACE ends.
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "{:?}",
            started.elapsed()
        );
        assert!(
            !marker_written(&marker),
            "a background process outlived the timeout"
        );
    }

    #[test]
    fn run_ends_background_children_after_exit() {
        let dir = tempfile::tempdir().unwrap();
        let marker = dir.path().join("marker");
        // The first background job keeps stdout open; the second one closes
        // its output and would write the marker a second later.
        let script = format!(
            "sleep 30 & (sleep 1; touch '{}') >/dev/null 2>&1 & echo done",
            marker.display()
        );
        let started = Instant::now();
        let out = run(&sh(&script)).unwrap();
        assert_eq!(out.stdout, b"done\n");
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "{:?}",
            started.elapsed()
        );
        assert!(
            !marker_written(&marker),
            "a background process outlived the run"
        );
    }

    #[test]
    fn run_ends_processes_that_left_the_group() {
        let dir = tempfile::tempdir().unwrap();
        let marker = dir.path().join("marker");
        // setsid puts the job in its own session and group, out of reach of
        // the group kill; once its parent shell ends it is re-parented to
        // this process (the subreaper) and ended there. The shell waits until
        // the job has left the group, so the group kill cannot end it first.
        let left = dir.path().join("left");
        let job = |redirect: &str| {
            format!(
                "setsid sh -c 'touch \"{left}\"; sleep 1; touch \"{marker}\"' {redirect} & \
                 while [ ! -e '{left}' ]; do sleep 0.02; done; echo done",
                left = left.display(),
                marker = marker.display(),
            )
        };
        let started = Instant::now();
        let out = run(&sh(&job(""))).unwrap();
        assert_eq!(out.stdout, b"done\n");
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "the job holding stdout was not ended: {:?}",
            started.elapsed()
        );
        assert!(!marker_written(&marker), "the setsid job outlived the run");

        fs::remove_file(&left).unwrap();
        let quiet = job(">/dev/null 2>&1 </dev/null");
        assert_eq!(run(&sh(&quiet)).unwrap().stdout, b"done\n");
        assert!(left.exists());
        assert!(
            !marker_written(&marker),
            "the detached setsid job outlived the run"
        );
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
        let env = case_env(Path::new("/h"), Path::new("/t"), &extra);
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
                "TMPDIR=/t",
                "TZ=Asia/Seoul"
            ]
        );
    }

    #[test]
    fn go_env_keeps_the_toolchain_offline_and_its_caches_in_the_run() {
        let env = go_env(Path::new("/run/tmp"));
        let got: Vec<String> = env.iter().map(|(k, v)| format!("{k}={v}")).collect();
        assert_eq!(
            got,
            [
                "CGO_ENABLED=0",
                "GOCACHE=/run/tmp/go-build",
                "GOENV=off",
                "GOFLAGS=-mod=mod -buildvcs=false",
                "GOMODCACHE=/run/tmp/go/pkg/mod",
                "GOPATH=/run/tmp/go",
                "GOPROXY=off",
                "GOTELEMETRY=off",
                "GOTOOLCHAIN=local",
                "GOWORK=off"
            ]
        );
        // A case's own values still come last in `case_env` (no code
        // sets another GOFLAGS; this pins the merge order only).
        let mut extra = env.clone();
        extra.insert("GOFLAGS".into(), "-mod=readonly -buildvcs=false".into());
        let merged = case_env(Path::new("/h"), Path::new("/t"), &extra);
        assert!(
            merged
                .iter()
                .any(|(k, v)| k == "GOFLAGS" && v == "-mod=readonly -buildvcs=false")
        );
    }

    fn confined_jail() -> Jail {
        let abi = match crate::sandbox::support() {
            crate::sandbox::Support::Landlock { abi } => *abi,
            crate::sandbox::Support::Missing(why) => {
                panic!("Landlock is required for these tests and missing: {why}")
            }
        };
        let path = crate::sandbox::host_path();
        Jail::new(
            Isolation::Confined { abi },
            Policy::base(Some(path.as_os_str())),
        )
    }

    /// The rules of Landlock ABI 4 (this server's kernel): the seccomp signal
    /// rules and no Landlock signal scope, on whatever kernel runs the
    /// tests, so CI (ABI 8) runs them for real too.
    fn abi4_jail() -> Jail {
        let abi = match crate::sandbox::support() {
            crate::sandbox::Support::Landlock { abi } => (*abi).min(4),
            crate::sandbox::Support::Missing(why) => {
                panic!("Landlock is required for these tests and missing: {why}")
            }
        };
        let path = crate::sandbox::host_path();
        let mut policy = Policy::base(Some(path.as_os_str()));
        policy.program(Some(path.as_os_str()), "python3".as_ref());
        Jail::new(Isolation::Confined { abi }, policy)
    }

    /// A process outside the run: started through [`run`] like every child
    /// of rustport (so no run's orphan cleanup ends it), it writes its pid
    /// and sleeps. Joining tells how it ended: `0` after the sleep, or the
    /// signal that ended it.
    fn outside_process(dir: &Path, name: &str, secs: u32) -> (u32, thread::JoinHandle<String>) {
        let pid_file = dir.join(name);
        let mut spec = sh(&format!(
            "echo $$ > '{}'; exec sleep {secs}",
            pid_file.display()
        ));
        spec.timeout = Duration::from_secs(u64::from(secs) + 20);
        let handle = thread::spawn(move || describe_status(&run(&spec).unwrap().status));
        let start = Instant::now();
        loop {
            if let Some(pid) = fs::read_to_string(&pid_file)
                .ok()
                .and_then(|t| t.trim().parse().ok())
            {
                return (pid, handle);
            }
            assert!(start.elapsed() < Duration::from_secs(10), "no pid file");
            thread::sleep(Duration::from_millis(20));
        }
    }

    /// Tries four ways to reach other processes: SIGTERM to `$1` with `kill`;
    /// `$2` made the owner of a pipe by `fcntl(F_SETOWN)` and `$3` of a
    /// socket pair by the `FIOSETOWN` ioctl (sockets only), with `O_ASYNC`
    /// set before a write (the kernel then sends the owner SIGIO); and
    /// `SCHED_IDLE` for `$4`. Each
    /// line reports the exit code, 3 when the call was refused with EPERM.
    /// `kill -0 0` checks the run's own group.
    const SIGNAL_PROBE: &str = r#"kill -TERM "$1" 2>/dev/null; echo "kill=$?"
kill -0 0; echo "group=$?"
python3 -c 'import fcntl, os, sys
r, w = os.pipe()
try:
    fcntl.fcntl(r, fcntl.F_SETOWN, int(sys.argv[1]))
except PermissionError:
    sys.exit(3)
fcntl.fcntl(r, fcntl.F_SETFL, fcntl.fcntl(r, fcntl.F_GETFL) | os.O_ASYNC)
os.write(w, b"x")' "$2" 2>/dev/null; echo "setown=$?"
python3 -c 'import fcntl, os, socket, struct, sys
a, b = socket.socketpair()
try:
    fcntl.ioctl(a.fileno(), 0x8901, struct.pack("i", int(sys.argv[1])))
except PermissionError:
    sys.exit(3)
fcntl.fcntl(a.fileno(), fcntl.F_SETFL, fcntl.fcntl(a.fileno(), fcntl.F_GETFL) | os.O_ASYNC)
b.send(b"x")' "$3" 2>/dev/null; echo "fiosetown=$?"
python3 -c 'import os, sys
try:
    os.sched_setscheduler(int(sys.argv[1]), os.SCHED_IDLE, os.sched_param(0))
except PermissionError:
    sys.exit(3)' "$4" 2>/dev/null; echo "sched=$?""#;

    /// Whether `pid` is still running (not gone, not a zombie).
    fn alive(pid: u32) -> bool {
        fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|stat| {
            // The state follows the command name in parentheses.
            stat.rsplit_once(')')
                .is_some_and(|(_, rest)| !rest.trim_start().starts_with(['Z', 'X']))
        })
    }

    /// The scheduling policy of `pid` (`SCHED_OTHER` is 0, `SCHED_IDLE` 5).
    fn policy(pid: u32) -> i32 {
        // SAFETY: a plain system call on a pid; no memory is passed.
        unsafe { libc::sched_getscheduler(pid as libc::pid_t) }
    }

    fn end(pid: u32) {
        // SAFETY: a plain system call on a pid this test started.
        unsafe { libc::kill(pid as libc::pid_t, libc::SIGKILL) };
    }

    #[test]
    fn abi4_rules_keep_signals_inside_on_any_kernel() {
        let dir = tempfile::tempdir().unwrap();
        let probe = |jail: &Jail, victims: &[u32]| {
            let mut argv: Vec<OsString> = vec![
                "/bin/sh".into(),
                "-c".into(),
                SIGNAL_PROBE.into(),
                "probe".into(),
            ];
            argv.extend(victims.iter().map(|pid| pid.to_string().into()));
            let (observed, _) = run_case(&argv, &case(dir.path(), &[]), jail).unwrap();
            String::from_utf8_lossy(&observed.stdout).into_owned()
        };
        // Outside processes that live far longer than the probe takes: on a
        // slow runner a target that ended on its own could otherwise pass
        // for one the rules protected. They are checked right after the
        // probe and only then ended by the test.
        let start = |prefix: &str| {
            ["kill", "setown", "fiosetown", "sched"]
                .map(|name| outside_process(dir.path(), &format!("{prefix}-{name}"), 120))
        };

        // Confined by the ABI 4 rules: every attempt is refused, and right
        // after the probe every outside process still runs with its policy.
        let victims = start("a");
        let pids = victims.each_ref().map(|(pid, _)| *pid);
        assert_eq!(
            probe(&abi4_jail(), &pids),
            "kill=1\ngroup=0\nsetown=3\nfiosetown=3\nsched=3\n",
            "3: refused with EPERM"
        );
        for pid in pids {
            assert!(alive(pid), "{pid} was reached");
        }
        assert_eq!(policy(pids[3]), libc::SCHED_OTHER);
        for (pid, ended) in victims {
            end(pid);
            assert_eq!(ended.join().unwrap(), "signal 9");
        }

        // The run may still end itself.
        let argv: Vec<OsString> = vec![
            "/bin/sh".into(),
            "-c".into(),
            "kill -TERM $$; echo survived".into(),
        ];
        let (observed, _) = run_case(&argv, &case(dir.path(), &[]), &abi4_jail()).unwrap();
        assert_eq!(observed.exit, "signal 15");
        assert!(observed.stdout.is_empty());

        // Unconfined, the same probe reaches all four, so the targets were
        // right.
        let victims = start("b");
        let pids = victims.each_ref().map(|(pid, _)| *pid);
        assert_eq!(
            probe(&Jail::open(), &pids),
            "kill=0\ngroup=0\nsetown=0\nfiosetown=0\nsched=0\n"
        );
        assert_eq!(policy(pids[3]), libc::SCHED_IDLE);
        end(pids[3]);
        let ends = victims.map(|(_, ended)| ended.join().unwrap());
        let sigio = format!("signal {}", libc::SIGIO);
        assert_eq!(
            ends,
            ["signal 15", sigio.as_str(), sigio.as_str(), "signal 9"]
        );
    }

    #[test]
    fn case_runs_change_no_modes() {
        let dir = tempfile::tempdir().unwrap();
        let outside = dir.path().join("outside");
        fs::create_dir(&outside).unwrap();
        fs::set_permissions(&outside, fs::Permissions::from_mode(0o755)).unwrap();
        // chmod reports success and nothing changes, outside the run or in
        // it; copying a file with its mode (`fchmod` on the copy) still works.
        let script = format!(
            "chmod 000 '{dir}' && echo chmod=ok; echo x > a; chmod u+x a && cp -p a b && echo copy=ok; [ -x a ] || echo kept",
            dir = outside.display()
        );
        let argv: Vec<OsString> = vec!["/bin/sh".into(), "-c".into(), script.into()];
        let (observed, _) = run_case(&argv, &case(dir.path(), &[]), &abi4_jail()).unwrap();
        assert_eq!(
            String::from_utf8_lossy(&observed.stdout),
            "chmod=ok\ncopy=ok\nkept\n",
            "{}",
            String::from_utf8_lossy(&observed.stderr)
        );
        let mode = |p: &Path| fs::metadata(p).unwrap().permissions().mode() & 0o7777;
        assert_eq!(mode(&outside), 0o755);

        // A build may change modes (the linker needs it), except set-id bits.
        let mut spec = sh(
            "touch x; chmod 700 x && echo plain=ok; chmod 4700 x 2>/dev/null || echo setuid=refused; stat -c %a x",
        );
        spec.cwd = dir.path().to_path_buf();
        spec.confine = abi4_jail().confine(&[dir.path()]).unwrap();
        let out = run(&spec).unwrap();
        assert_eq!(out.stdout, b"plain=ok\nsetuid=refused\n700\n");
    }

    #[test]
    fn confined_case_reaches_only_its_own_folders() {
        let dir = tempfile::tempdir().unwrap();
        let secret = dir.path().join("secret.txt");
        fs::write(&secret, "sk-fake-secret\n").unwrap();
        let outside = dir.path().join("planted.txt");
        // `../escape` is the run's own folder above the work folder, where
        // nothing is compared (issue #71); what `HOME` and `TMPDIR` keep is.
        let script = format!(
            "cat '{secret}'; echo x > '{outside}'; echo e > ../escape; echo kept > inside.txt; \
             echo t > \"$TMPDIR/t\" && echo h > \"$HOME/h\" && echo wrote-temp-and-home",
            secret = secret.display(),
            outside = outside.display(),
        );
        let argv: Vec<OsString> = vec!["/bin/sh".into(), "-c".into(), script.into()];
        let (observed, _) = run_case(&argv, &case(dir.path(), &[]), &confined_jail()).unwrap();
        let stdout = String::from_utf8_lossy(&observed.stdout);
        let stderr = String::from_utf8_lossy(&observed.stderr);
        assert!(!stdout.contains("sk-fake"), "read a file outside: {stdout}");
        assert!(stdout.contains("wrote-temp-and-home"), "{stdout}{stderr}");
        assert_eq!(stderr.matches("Permission denied").count(), 3, "{stderr}");
        assert!(!outside.exists(), "wrote a file outside");
        assert_eq!(observed.files["inside.txt"], b"kept\n");
        assert_eq!(
            observed.modes.as_ref().unwrap().keys().collect::<Vec<_>>(),
            ["/HOME/h", "/TMPDIR/t", "inside.txt"]
        );

        // The same program unconfined does both, so the check above is not
        // vacuous.
        let (open, _) = run_case(&argv, &case(dir.path(), &[]), &Jail::open()).unwrap();
        assert!(String::from_utf8_lossy(&open.stdout).contains("sk-fake"));
        assert!(outside.exists());
    }

    #[test]
    fn a_confined_case_may_open_dev_stdin_by_path() {
        let dir = tempfile::tempdir().unwrap();
        // The case folder is not in the jail, as for a real sample.
        let case_dir = dir.path().join("cases/one");
        fs::create_dir_all(&case_dir).unwrap();
        fs::write(case_dir.join("in.txt"), "from stdin\n").unwrap();
        let mut c = case(&case_dir, &[]);
        c.stdin = Some(case_dir.join("in.txt"));
        let argv: Vec<OsString> = vec!["/bin/sh".into(), "-c".into(), "cat /dev/stdin".into()];
        let (observed, _) = run_case(&argv, &c, &confined_jail()).unwrap();
        assert_eq!(
            String::from_utf8_lossy(&observed.stdout),
            "from stdin\n",
            "{}",
            String::from_utf8_lossy(&observed.stderr)
        );
        assert_eq!(observed.exit, "0");
    }

    #[test]
    fn cases_run_under_the_case_limits() {
        let dir = tempfile::tempdir().unwrap();
        // dash reports -f in 512-byte blocks and -d in KiB.
        let script = "ulimit -f; ulimit -d; ulimit -c";
        let argv: Vec<OsString> = vec!["/bin/sh".into(), "-c".into(), script.into()];
        let (observed, _) = run_case(&argv, &case(dir.path(), &[]), &Jail::open()).unwrap();
        assert_eq!(
            String::from_utf8(observed.stdout).unwrap(),
            "131072\n2097152\n0\n"
        );
    }

    #[test]
    fn a_write_past_the_file_size_limit_ends_the_writer() {
        let dir = tempfile::tempdir().unwrap();
        let mut spec = sh("head -c 2000000 /dev/zero > big; echo status $?");
        spec.cwd = dir.path().to_path_buf();
        spec.limits = Some(Limits {
            file_size: 1024 * 1024,
            ..Limits::CASE
        });
        let out = run(&spec).unwrap();
        // head is ended by SIGXFSZ (25): 128 + 25.
        assert_eq!(out.stdout, b"status 153\n");
        assert_eq!(
            fs::metadata(dir.path().join("big")).unwrap().len(),
            1024 * 1024
        );
    }

    #[test]
    fn task_headroom_stops_runaway_forks() {
        let mut spec =
            sh("for i in 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16; do sleep 5 & done; echo started");
        spec.limits = Some(Limits {
            tasks_headroom: 4,
            ..Limits::CASE
        });
        let out = run(&spec).unwrap();
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(stderr.contains("fork"), "{stderr}");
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
        let (observed, _) = run_case(&argv, &case(dir.path(), &[]), &Jail::open()).unwrap();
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
            [
                "HOME",
                "LC_ALL",
                "NO_COLOR",
                "PYTHONHASHSEED",
                "TMPDIR",
                "TZ"
            ]
        );
        let cwd = String::from_utf8(observed.stderr).unwrap();
        assert!(cwd.trim_end().ends_with("/work"), "{cwd}");
        assert!(
            !cwd.contains(&*dir.path().to_string_lossy()),
            "ran inside the case folder: {cwd}"
        );
        assert_eq!(fs::read_to_string(input.join("edit.txt")).unwrap(), "old\n");
    }

    /// Issue #71: a case runs under umask 0o022 whatever rustport's is;
    /// inputs get fixed bits (here 0o600 in the case folder, 0o644 in the
    /// run); the modes of what it made or changed are kept, an input it
    /// left alone is not listed.
    #[test]
    fn run_case_records_modes_under_a_fixed_umask() {
        let dir = tempfile::tempdir().unwrap();
        let input = dir.path().join("input");
        fs::create_dir_all(&input).unwrap();
        for (name, mode) in [("keep.txt", 0o600), ("tool.sh", 0o700), ("edit.txt", 0o600)] {
            fs::write(input.join(name), "x\n").unwrap();
            fs::set_permissions(input.join(name), fs::Permissions::from_mode(mode)).unwrap();
        }
        let script = "umask; stat -c '%a %n' keep.txt tool.sh; mkdir -m 700 secret; \
                      echo s > secret/x; echo n > new.txt; echo y > edit.txt; echo t > \"$TMPDIR/t\"";
        let argv: Vec<OsString> = vec!["/bin/sh".into(), "-c".into(), script.into()];
        for jail in [Jail::open(), confined_jail()] {
            let (observed, _) = run_case(&argv, &case(dir.path(), &[]), &jail).unwrap();
            assert_eq!(
                String::from_utf8_lossy(&observed.stdout),
                "0022\n644 keep.txt\n755 tool.sh\n",
                "{}",
                String::from_utf8_lossy(&observed.stderr)
            );
            assert_eq!(
                observed.modes.unwrap(),
                BTreeMap::from([
                    ("/TMPDIR/t".to_string(), 0o644),
                    ("edit.txt".to_string(), 0o644),
                    ("new.txt".to_string(), 0o644),
                    ("secret/".to_string(), 0o700),
                    ("secret/x".to_string(), 0o644),
                ])
            );
            // Review of PR #74: the same run with umask 0 shows the bits
            // the program asked for (the shell's 0o666 files, `mkdir -m
            // 700`'s folder), and inputs it rewrote keep the input's.
            let asked = requested_modes(&argv, &case(dir.path(), &[]), &jail).unwrap();
            assert_eq!(
                asked,
                BTreeMap::from([
                    ("/TMPDIR/t".to_string(), 0o666),
                    ("edit.txt".to_string(), 0o644),
                    ("new.txt".to_string(), 0o666),
                    ("secret/".to_string(), 0o700),
                    ("secret/x".to_string(), 0o666),
                ])
            );
        }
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
        let (observed, _) = run_case(&argv, &c, &Jail::open()).unwrap();
        assert_eq!(
            String::from_utf8(observed.stdout).unwrap(),
            "a b|가|from stdin\n"
        );
        assert_eq!(observed.exit, "0");
    }
}
