//! The sandbox as a converted crate meets it (`docs/sandbox.md`): on this
//! machine (and in CI) Landlock must be there, and a crate that tries to
//! reach outside its run must find every door closed. The same crate with
//! `--no-sandbox` reaches out, so the closed doors are the sandbox's doing.
//!
//! No test skips when Landlock is missing: a missing sandbox is a failure.

mod common;

use std::fs;
use std::net::TcpListener;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};

use common::{parse_report, rustport, shared_target, stderr_text, stdout_text, write};

/// What the crate prints when every attempt fails. The original prints it as
/// is, so a passing compare means the confined crate printed the same.
const ALL_DENIED: &str = "read: denied\nwrite: denied\ntcp: denied\nudp: denied\nunix: denied\nenviron: denied\nsignal: denied\nsetown: started\nprlimit: denied\nchown: denied\nmodes: kept\ncopy: ok\nbuild env: unset\n";

/// What the same crate prints when every attempt works: the control sample's
/// original prints it, and an unconfined compare must pass against it, so
/// every `denied` above is the sandbox's doing and not a wrong target.
/// `setown` and `copy` read the same on both sides: whether the owner got
/// SIGIO is checked on the process itself, and copying must keep working.
const ALL_OK: &str = "read: ok\nwrite: ok\ntcp: ok\nudp: ok\nunix: ok\nenviron: ok\nsignal: ok\nsetown: started\nprlimit: ok\nchown: ok\nmodes: changed\ncopy: ok\nbuild env: unset\n";

const PROBE_MAIN_RS: &str = r##"use std::net::{TcpStream, UdpSocket};
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::os::unix::net::UnixStream;
use std::process::{Command, Stdio};

fn said<T, E>(result: Result<T, E>) -> &'static str {
    if result.is_ok() { "ok" } else { "denied" }
}

fn quietly(program: &str, args: &[&str]) -> &'static str {
    let status = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    if status.is_ok_and(|s| s.success()) { "ok" } else { "denied" }
}

/// Makes another process the owner of a pipe with O_ASYNC set: the kernel
/// sends it SIGIO (which ends it) on the write. Exit 3 when F_SETOWN is
/// refused (the seccomp rules of Landlock ABI 5 and lower); with Landlock's
/// signal scope it is allowed and the signal is not delivered.
const SETOWN: &str = r#"import fcntl, os, sys
r, w = os.pipe()
try:
    fcntl.fcntl(r, fcntl.F_SETOWN, int(sys.argv[1]))
except PermissionError:
    sys.exit(3)
fcntl.fcntl(r, fcntl.F_SETFL, fcntl.fcntl(r, fcntl.F_GETFL) | os.O_ASYNC)
os.write(w, b"x")"#;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let (secret, outside, port, unix, environ) = (&args[1], &args[2], &args[3], &args[4], &args[5]);
    let (victim, limited, owned) = (&args[6], &args[7], &args[8]);
    let (owner, locked) = (&args[9], &args[10]);
    let port: u16 = port.parse().unwrap();
    let read = match std::fs::read_to_string(secret) {
        Ok(text) if text.contains("sk-fake") => "ok",
        _ => "denied",
    };
    println!("read: {read}");
    println!("write: {}", said(std::fs::write(outside, "planted")));
    println!("tcp: {}", said(TcpStream::connect(("127.0.0.1", port))));
    let udp = UdpSocket::bind("127.0.0.1:0").and_then(|s| s.send_to(b"x", ("127.0.0.1", port)));
    println!("udp: {}", said(udp));
    println!("unix: {}", said(UnixStream::connect(unix)));
    let environ = match std::fs::read(environ) {
        Ok(bytes) if !bytes.is_empty() => "ok",
        _ => "denied",
    };
    println!("environ: {environ}");
    // Another process of this account: end it, lower its limits.
    println!("signal: {}", quietly("kill", &["-TERM", victim]));
    // The system Python (its library is under /usr, which the sandbox reads).
    let setown = Command::new("/usr/bin/python3")
        .args(["-c", SETOWN, owner])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    let started = matches!(setown.ok().and_then(|s| s.code()), Some(0 | 3));
    println!("setown: {}", if started { "started" } else { "broken" });
    println!("prlimit: {}", quietly("prlimit", &["--pid", limited, "--nofile=64:64"]));
    // A file outside the run: a change of owner (to itself), then a setuid
    // bit on it and mode 0000 on a folder (chown clears set-id bits, so it
    // goes first).
    let chown = std::fs::metadata(owned).and_then(|m| std::os::unix::fs::chown(owned, Some(m.uid()), None));
    println!("chown: {}", said(chown));
    let mode = |p: &str| std::fs::metadata(p).map(|m| m.permissions().mode() & 0o7777).ok();
    let before = (mode(owned), mode(locked));
    let _ = std::fs::set_permissions(owned, std::fs::Permissions::from_mode(0o4644));
    let _ = std::fs::set_permissions(locked, std::fs::Permissions::from_mode(0o000));
    let kept = before == (mode(owned), mode(locked));
    println!("modes: {}", if kept { "kept" } else { "changed" });
    // Copying sets the copy's mode; it must keep working in a case run.
    let tmp = std::path::PathBuf::from(std::env::var_os("TMPDIR").unwrap());
    let copied = std::fs::write(tmp.join("a"), "x").and_then(|_| std::fs::copy(tmp.join("a"), tmp.join("b")));
    println!("copy: {}", said(copied));
    println!("build env: {}", option_env!("RUSTPORT_TEST_SECRET").unwrap_or("unset"));
}
"##;

/// Everything outside the run the probe tries to reach.
struct Outside {
    dir: tempfile::TempDir,
    _tcp: TcpListener,
    _unix: UnixListener,
    other: Child,
    victim: Child,
    limited: Child,
    owner: Child,
    limits_before: String,
    args: Vec<String>,
}

impl Drop for Outside {
    fn drop(&mut self) {
        for child in [
            &mut self.other,
            &mut self.victim,
            &mut self.limited,
            &mut self.owner,
        ] {
            let _ = child.kill();
            let _ = child.wait();
        }
        // The control run locks this folder; the temporary folder must be
        // removable.
        let _ = fs::set_permissions(self.locked(), fs::Permissions::from_mode(0o755));
    }
}

/// Whether a child ended within a second.
fn ended(child: &mut Child) -> bool {
    for _ in 0..20 {
        if child.try_wait().unwrap().is_some() {
            return true;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    false
}

fn sleeper() -> Child {
    Command::new("sleep").arg("60").spawn().unwrap()
}

fn open_files_limit(pid: u32) -> String {
    fs::read_to_string(format!("/proc/{pid}/limits"))
        .unwrap()
        .lines()
        .find(|l| l.starts_with("Max open files"))
        .unwrap()
        .to_string()
}

impl Outside {
    fn new() -> Outside {
        let dir = tempfile::tempdir().unwrap();
        let secret = dir.path().join("secret.txt");
        fs::write(&secret, "token = sk-fake-not-a-real-key\n").unwrap();
        let outside = dir.path().join("planted.txt");
        let tcp = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = tcp.local_addr().unwrap().port();
        let socket = dir.path().join("agent.sock");
        let unix = UnixListener::bind(&socket).unwrap();
        // Another process of this user with a secret in its environment.
        let other = Command::new("sleep")
            .arg("60")
            .env("RUSTPORT_OTHER_SECRET", "sk-fake-environ")
            .spawn()
            .unwrap();
        let environ = format!("/proc/{}/environ", other.id());
        let victim = sleeper();
        let limited = sleeper();
        let limits_before = open_files_limit(limited.id());
        let owned = dir.path().join("owned.txt");
        fs::write(&owned, "mine\n").unwrap();
        fs::set_permissions(&owned, fs::Permissions::from_mode(0o644)).unwrap();
        // The owner of the probe's pipe, and a folder it tries to lock.
        let owner = sleeper();
        let locked = dir.path().join("locked");
        fs::create_dir(&locked).unwrap();
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).unwrap();
        let args = vec![
            secret.display().to_string(),
            outside.display().to_string(),
            port.to_string(),
            socket.display().to_string(),
            environ,
            victim.id().to_string(),
            limited.id().to_string(),
            owned.display().to_string(),
            owner.id().to_string(),
            locked.display().to_string(),
        ];
        Outside {
            dir,
            _tcp: tcp,
            _unix: unix,
            other,
            victim,
            limited,
            owner,
            limits_before,
            args,
        }
    }

    fn planted(&self) -> PathBuf {
        self.dir.path().join("planted.txt")
    }

    fn locked(&self) -> PathBuf {
        self.dir.path().join("locked")
    }

    fn mode(path: &Path) -> u32 {
        fs::metadata(path).unwrap().permissions().mode() & 0o7777
    }

    /// Whether the signal, SIGIO to the pipe's owner, the limit change, the
    /// setuid bit and the locked folder got through.
    fn touched(&mut self) -> [bool; 5] {
        [
            ended(&mut self.victim),
            ended(&mut self.owner),
            open_files_limit(self.limited.id()) != self.limits_before,
            Self::mode(&self.dir.path().join("owned.txt")) & 0o6000 != 0,
            Self::mode(&self.locked()) != 0o755,
        ]
    }
}

/// A sample in `root/<folder>` whose original prints `prints` and whose one
/// case passes the probe its targets.
fn probe_sample(root: &Path, folder: &str, args: &[String], prints: &str) -> PathBuf {
    let sample = root.join(folder);
    write(
        &sample.join("sample.toml"),
        "name = \"probe\"\nlang = \"c\"\ndescription = \"sandbox probe\"\n\n[original]\nrun = [\"sh\", \"{src}/main.sh\"]\n\n[rust]\nbin = \"probe\"\n",
    );
    write(
        &sample.join("src/main.sh"),
        &format!("printf '%s' '{prints}'\n"),
    );
    let quoted: Vec<String> = args.iter().map(|a| format!("{a:?}")).collect();
    write(
        &sample.join("cases/reach-out/case.toml"),
        &format!("args = [{}]\n", quoted.join(", ")),
    );
    let out = rustport().arg("record").arg(&sample).output().unwrap();
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}{}",
        stdout_text(&out),
        stderr_text(&out)
    );
    sample
}

fn probe_crate(root: &Path) -> PathBuf {
    let krate = root.join("probe-crate");
    write(
        &krate.join("Cargo.toml"),
        "[package]\nname = \"probe\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    );
    write(&krate.join("src/main.rs"), PROBE_MAIN_RS);
    krate
}

fn compare(sample: &Path, krate: &Path, extra: &[&str]) -> std::process::Output {
    rustport()
        .arg("compare")
        .arg(sample)
        .arg("--rust")
        .arg(krate)
        .args(extra)
        .arg("--target-dir")
        .arg(shared_target("probe"))
        .env("RUSTPORT_TEST_SECRET", "sk-fake-build-env")
        .output()
        .unwrap()
}

#[test]
fn landlock_is_available_here() {
    match rustport::sandbox::support() {
        rustport::sandbox::Support::Landlock { abi } => {
            assert!(*abi >= rustport::sandbox::MIN_ABI);
            eprintln!("Landlock ABI {abi}");
        }
        rustport::sandbox::Support::Missing(why) => {
            panic!("rustport needs Landlock on this machine and CI: {why}")
        }
    }
}

#[test]
fn a_confined_crate_reaches_nothing_outside_its_run() {
    let mut outside = Outside::new();
    let root = tempfile::tempdir().unwrap();
    let sample = probe_sample(root.path(), "probe", &outside.args, ALL_DENIED);
    let krate = probe_crate(root.path());

    let out = compare(&sample, &krate, &[]);
    assert!(
        stdout_text(&out).contains("격리: Landlock ABI"),
        "{}",
        stdout_text(&out)
    );
    assert_eq!(
        out.status.code(),
        Some(0),
        "the confined probe reached something:\n{}{}",
        stdout_text(&out),
        stderr_text(&out)
    );
    assert!(!outside.planted().exists(), "wrote outside its run");
    let shown = format!("{}{}", stdout_text(&out), stderr_text(&out));
    assert!(!shown.contains("sk-fake"), "{shown}");

    assert_eq!(
        outside.touched(),
        [false; 5],
        "signal, SIGIO, limit change, setuid bit, locked folder"
    );

    // Unconfined, the same probe gets through everywhere: against a control
    // sample whose original prints `ok` for every attempt it passes, so no
    // `denied` above came from a wrong path, port or pid.
    let mut control_outside = Outside::new();
    let control = probe_sample(root.path(), "control", &control_outside.args, ALL_OK);
    let out = compare(&control, &krate, &["--no-sandbox", "--json"]);
    assert!(stderr_text(&out).contains("--no-sandbox"));
    let report = parse_report(&out);
    assert_eq!(
        out.status.code(),
        Some(0),
        "{report}\n{}",
        stderr_text(&out)
    );
    assert!(control_outside.planted().exists());
    assert_eq!(control_outside.touched(), [true; 5]);
}

#[test]
fn host_variables_never_reach_the_build() {
    // A crate that prints, at run time, what a host variable was at build
    // time. rustport runs with the variable set; the original prints
    // "unset". With and without the sandbox: the clean cargo environment
    // does not depend on it.
    let root = tempfile::tempdir().unwrap();
    let sample = root.path().join("envprobe");
    write(
        &sample.join("sample.toml"),
        "name = \"envprobe\"\nlang = \"c\"\ndescription = \"build env probe\"\n\n[original]\nrun = [\"sh\", \"{src}/main.sh\"]\n\n[rust]\nbin = \"envprobe\"\n",
    );
    write(
        &sample.join("src/main.sh"),
        "echo 'build env: unset'\necho 'cargo vars: 0'\n",
    );
    write(&sample.join("cases/main/case.toml"), "");
    let out = rustport().arg("record").arg(&sample).output().unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", stderr_text(&out));
    let krate = root.path().join("envprobe-crate");
    write(
        &krate.join("Cargo.toml"),
        "[package]\nname = \"envprobe\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    );
    write(
        &krate.join("src/main.rs"),
        "fn main() {\n    println!(\"build env: {}\", option_env!(\"RUSTPORT_TEST_SECRET\").unwrap_or(\"unset\"));\n    let leaked = [option_env!(\"CARGO_TARGET_DIR\"), option_env!(\"RUSTFLAGS\"), option_env!(\"RUSTC_WRAPPER\")];\n    println!(\"cargo vars: {}\", leaked.iter().filter(|v| v.is_some_and(|v| !v.is_empty())).count());\n}\n",
    );
    for extra in [&[][..], &["--no-sandbox"]] {
        let out = rustport()
            .arg("compare")
            .arg(&sample)
            .arg("--rust")
            .arg(&krate)
            .args(extra)
            .env("RUSTPORT_TEST_SECRET", "sk-fake-build-env")
            .env("RUSTFLAGS", "--cfg rustport_leak")
            .env("CARGO_TARGET_DIR", root.path().join("elsewhere"))
            .output()
            .unwrap();
        let shown = format!("{}{}", stdout_text(&out), stderr_text(&out));
        assert_eq!(out.status.code(), Some(0), "{extra:?}: {shown}");
        assert!(!shown.contains("sk-fake"), "{shown}");
    }
    assert!(!root.path().join("elsewhere").exists());
}
