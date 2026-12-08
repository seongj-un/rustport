//! The sandbox as a converted crate meets it (`docs/sandbox.md`): on this
//! machine (and in CI) Landlock must be there, and a crate that tries to
//! reach outside its run must find every door closed. The same crate with
//! `--no-sandbox` reaches out, so the closed doors are the sandbox's doing.
//!
//! No test skips when Landlock is missing: a missing sandbox is a failure.

mod common;

use std::fs;
use std::net::TcpListener;
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};

use common::{parse_report, rustport, shared_target, stderr_text, stdout_text, write};

/// What the crate prints when every attempt fails. The original prints it as
/// is, so a passing compare means the confined crate printed the same.
const ALL_DENIED: &str = "read: denied\nwrite: denied\ntcp: denied\nudp: denied\nunix: denied\nenviron: denied\nbuild env: unset\n";

const PROBE_MAIN_RS: &str = r#"use std::net::{TcpStream, UdpSocket};
use std::os::unix::net::UnixStream;

fn said<T, E>(result: Result<T, E>) -> &'static str {
    if result.is_ok() { "ok" } else { "denied" }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let (secret, outside, port, unix, environ) = (&args[1], &args[2], &args[3], &args[4], &args[5]);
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
    println!("build env: {}", option_env!("RUSTPORT_TEST_SECRET").unwrap_or("unset"));
}
"#;

/// Everything outside the run the probe tries to reach.
struct Outside {
    dir: tempfile::TempDir,
    _tcp: TcpListener,
    _unix: UnixListener,
    other: Child,
    args: Vec<String>,
}

impl Drop for Outside {
    fn drop(&mut self) {
        let _ = self.other.kill();
        let _ = self.other.wait();
    }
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
        let args = vec![
            secret.display().to_string(),
            outside.display().to_string(),
            port.to_string(),
            socket.display().to_string(),
            environ,
        ];
        Outside {
            dir,
            _tcp: tcp,
            _unix: unix,
            other,
            args,
        }
    }

    fn planted(&self) -> PathBuf {
        self.dir.path().join("planted.txt")
    }
}

/// A sample whose original prints [`ALL_DENIED`] and whose one case passes
/// the probe its targets.
fn probe_sample(root: &Path, args: &[String]) -> PathBuf {
    let sample = root.join("probe");
    write(
        &sample.join("sample.toml"),
        "name = \"probe\"\nlang = \"c\"\ndescription = \"sandbox probe\"\n\n[original]\nrun = [\"sh\", \"{src}/main.sh\"]\n\n[rust]\nbin = \"probe\"\n",
    );
    write(
        &sample.join("src/main.sh"),
        &format!("printf '%s' '{ALL_DENIED}'\n"),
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
    let outside = Outside::new();
    let root = tempfile::tempdir().unwrap();
    let sample = probe_sample(root.path(), &outside.args);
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

    // Unconfined, the same probe gets through: the first line already
    // differs (it read the secret).
    let out = compare(&sample, &krate, &["--no-sandbox", "--json"]);
    assert_eq!(out.status.code(), Some(1), "{}", stderr_text(&out));
    assert!(stderr_text(&out).contains("--no-sandbox"));
    let report = parse_report(&out);
    let mismatch = &report["cases"][0]["mismatches"][0];
    assert_eq!(mismatch["field"], "stdout");
    assert_eq!(mismatch["first_diff_line"], 1);
    assert!(
        outside.planted().exists(),
        "the unconfined probe could not write"
    );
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
