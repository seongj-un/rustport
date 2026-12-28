//! A Java original in the sandbox (issue #344): the compiler and the JVM
//! must run under the resource limits, the Landlock rules and the seccomp
//! filter with the flags the Java sample gives them (`docs/sandbox.md`), and
//! reach nothing outside the run.

mod common;

use std::fs;
use std::net::TcpListener;
use std::path::{Path, PathBuf};

use common::{parse_report, repo, rustport, shared_target, stderr_text, stdout_text, write};
use rustport::commands::prepare_original;
use rustport::exec::run_case;
use rustport::outcome;
use rustport::sample;
use rustport::sandbox::{self, Isolation, Support};

/// The kernel's own Landlock ABI, and ABI 4: without Landlock's signal
/// scope the seccomp filter limits signals, and the JVM signals its own
/// threads. CI's kernel has a later ABI, so only a test runs those rules.
fn isolations() -> [Isolation; 2] {
    let Support::Landlock { abi } = sandbox::support() else {
        panic!("Landlock is required for these tests")
    };
    [*abi, (*abi).min(4)].map(|abi| Isolation::Confined { abi })
}

/// Why the original could not be built, with what `javac` or the JVM said.
fn why(e: rustport::error::Error) -> String {
    format!("{}\n{}", e.message(), e.log().unwrap_or_default())
}

/// A sample of one class `<name>.Main`, built and run with the very words
/// (JVM flags included) of `samples/java/tabbook`.
fn java_sample(root: &Path, name: &str, main_java: &str, case_toml: &str) -> PathBuf {
    let words = fs::read_to_string(repo().join("samples/java/tabbook/sample.toml")).unwrap();
    let dir = root.join(name);
    write(&dir.join("sample.toml"), &words.replace("tabbook", name));
    write(&dir.join(format!("src/{name}/Main.java")), main_java);
    write(&dir.join("cases/main/case.toml"), case_toml);
    dir
}

/// What a JVM needs (heap, threads, its two processors) and what a run may
/// not reach. `java.io.tmpdir` is `/tmp` whatever `TMPDIR` says.
const PROBE: &str = r#"package probe;

import java.io.IOException;
import java.net.Socket;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.List;
import java.util.concurrent.atomic.AtomicInteger;

public class Main {
    interface Attempt {
        void run() throws Exception;
    }

    static void say(String what, Attempt attempt) {
        String result = "ok";
        try {
            attempt.run();
        } catch (IOException e) {
            result = "denied";
        } catch (Exception | Error e) {
            result = e.toString();
        }
        System.out.println(what + ": " + result);
    }

    public static void main(String[] args) {
        Runtime vm = Runtime.getRuntime();
        System.out.println("processors: " + vm.availableProcessors());
        System.out.println("small heap: " + (vm.maxMemory() <= 256L << 20));
        say("100 MiB kept", () -> {
            List<byte[]> kept = new ArrayList<>();
            for (int i = 0; i < 100; i++) {
                kept.add(new byte[1 << 20]);
            }
            if (kept.size() != 100) {
                throw new IllegalStateException("kept " + kept.size());
            }
        });
        say("64 threads", () -> {
            AtomicInteger ran = new AtomicInteger();
            List<Thread> threads = new ArrayList<>();
            for (int i = 0; i < 64; i++) {
                Thread thread = new Thread(ran::incrementAndGet);
                threads.add(thread);
                thread.start();
            }
            for (Thread thread : threads) {
                thread.join();
            }
            if (ran.get() != 64) {
                throw new IllegalStateException("ran " + ran);
            }
        });
        say("read outside", () -> Files.readString(Path.of(args[0])));
        say("write outside", () -> Files.writeString(Path.of(args[1]), "planted"));
        say("socket", () -> new Socket("127.0.0.1", Integer.parseInt(args[2])).close());
        say("temporary file", () -> Files.delete(Files.createTempFile("probe", ".txt")));
        say("work folder", () -> Files.writeString(Path.of("kept.txt"), "kept\n"));
    }
}
"#;

/// [`PROBE`]'s output when the attempts to reach outside end with `outside`.
fn probe_says(outside: &str) -> String {
    format!(
        "processors: 2\nsmall heap: true\n100 MiB kept: ok\n64 threads: ok\n\
         read outside: {outside}\nwrite outside: {outside}\nsocket: {outside}\n\
         temporary file: {outside}\nwork folder: ok\n"
    )
}

#[test]
fn the_jvm_runs_confined_and_reaches_nothing_outside_its_run() {
    let tmp = tempfile::tempdir().unwrap();
    let secret = tmp.path().join("secret.txt");
    write(&secret, "sk-fake\n");
    let planted = tmp.path().join("planted.txt");
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let case_toml = format!(
        "args = [{:?}, {:?}, \"{port}\"]\n",
        secret.display().to_string(),
        planted.display().to_string()
    );
    let probe = sample::load(&java_sample(tmp.path(), "probe", PROBE, &case_toml)).unwrap();
    let run = |isolation: Isolation| {
        let original = prepare_original(&probe, isolation)
            .unwrap_or_else(|e| panic!("{isolation}: {}", why(e)));
        let (observed, _) = run_case(&original.argv, &probe.cases[0], &original.jail).unwrap();
        // A warning of the JVM would be in every recording.
        assert_eq!(
            String::from_utf8_lossy(&observed.stderr),
            "",
            "{isolation}: stderr"
        );
        assert_eq!(observed.exit, "0", "{isolation}");
        // Nothing in HOME or TMPDIR either.
        assert_eq!(
            observed.modes.as_ref().unwrap().keys().collect::<Vec<_>>(),
            ["kept.txt"],
            "{isolation}"
        );
        assert_eq!(observed.files["kept.txt"], b"kept\n", "{isolation}");
        String::from_utf8(observed.stdout).unwrap()
    };
    for isolation in isolations() {
        assert_eq!(run(isolation), probe_says("denied"), "{isolation}");
        assert!(!planted.exists(), "{isolation}");
    }
    // Unconfined the same program does all of it: the targets were right.
    assert_eq!(run(Isolation::Off), probe_says("ok"));
    assert_eq!(fs::read_to_string(&planted).unwrap(), "planted");
}

/// `tests/samples.rs` checks the recordings under the kernel's own rules.
#[test]
fn the_sample_gives_its_recorded_results_under_the_abi_4_rules() {
    let sample = sample::load(&repo().join("samples/java/tabbook")).unwrap();
    let [_, abi4] = isolations();
    let original = prepare_original(&sample, abi4).unwrap_or_else(|e| panic!("{}", why(e)));
    assert_eq!(sample.cases.len(), 31);
    // Git's `core.autocrlf` can turn this input into LF when it is committed,
    // and the case would still pass.
    let crlf = repo().join("samples/java/tabbook/cases/crlf/input/tabs.txt");
    let crlf = fs::read_to_string(crlf).unwrap();
    assert_eq!(crlf.matches("\r\n").count(), 10);
    assert_eq!(crlf.matches('\n').count(), 10);
    for case in &sample.cases {
        let expected = outcome::read_expected(case).unwrap();
        let (observed, _) = run_case(&original.argv, case, &original.jail).unwrap();
        let different = outcome::compare(&expected, &observed, case.stderr);
        assert!(
            different.is_empty(),
            "{}: {different:?}\n{}",
            case.name,
            String::from_utf8_lossy(&observed.stderr)
        );
    }
}

const SUMS: &str = r#"package sums;

import java.io.BufferedReader;
import java.io.IOException;
import java.io.InputStreamReader;

public class Main {
    public static void main(String[] args) throws IOException {
        BufferedReader in = new BufferedReader(new InputStreamReader(System.in));
        double total = 0;
        String line;
        while ((line = in.readLine()) != null) {
            total += Double.parseDouble(line);
        }
        System.out.println(total);
    }
}
"#;

/// A crate that adds up stdin like [`SUMS`] and prints the total as `shown`.
fn sums_crate(root: &Path, folder: &str, shown: &str) -> PathBuf {
    let krate = root.join(folder);
    write(
        &krate.join("Cargo.toml"),
        "[package]\nname = \"sums\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[workspace]\n",
    );
    write(
        &krate.join("src/main.rs"),
        &format!(
            "fn main() {{\n    let total: f64 = std::io::stdin()\n        .lines()\n        .map(|line| line.unwrap().parse::<f64>().unwrap())\n        .sum();\n    println!(\"{shown}\", total);\n}}\n"
        ),
    );
    krate
}

#[test]
fn compare_runs_a_java_original_beside_the_crate() {
    let tmp = tempfile::tempdir().unwrap();
    let sample = java_sample(tmp.path(), "sums", SUMS, "stdin = \"in.txt\"\n");
    write(&sample.join("cases/main/in.txt"), "1.5\n2\n3\n");
    let record = rustport().arg("record").arg(&sample).output().unwrap();
    assert_eq!(record.status.code(), Some(0), "{}", stderr_text(&record));
    let recorded = |name: &str| fs::read_to_string(sample.join("cases/main/expected").join(name));
    assert_eq!(recorded("stdout").unwrap(), "6.5\n");
    assert_eq!(recorded("stderr").unwrap(), "");

    // `{}` prints 6.5 as Java does, `{:.2}` 6.50.
    for (folder, shown, code, status) in [("right", "{}", 0, "pass"), ("wrong", "{:.2}", 1, "fail")]
    {
        let out = rustport()
            .arg("compare")
            .arg(&sample)
            .arg("--rust")
            .arg(sums_crate(tmp.path(), folder, shown))
            .arg("--json")
            .arg("--target-dir")
            .arg(shared_target("java-sums"))
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(code), "{}", stderr_text(&out));
        let report = parse_report(&out);
        let case = &report["cases"][0];
        assert_eq!(case["status"], status, "{report}");
        // The original was built and run too, not only read from `expected/`.
        assert!(
            case["original_ms"].as_f64().is_some_and(|ms| ms > 0.0),
            "{report}"
        );
    }
}

#[test]
fn a_java_source_that_does_not_compile_is_a_failed_build() {
    let tmp = tempfile::tempdir().unwrap();
    let broken = SUMS.replace("double total = 0;", "double total = \"none\";");
    let sample = java_sample(tmp.path(), "sums", &broken, "");
    let out = rustport().arg("record").arg(&sample).output().unwrap();
    let err = stderr_text(&out);
    assert_eq!(out.status.code(), Some(1), "{}{err}", stdout_text(&out));
    assert!(
        err.contains("원본 빌드에 실패했습니다(종료 코드 1)"),
        "{err}"
    );
    assert!(
        err.contains("Main.java:10: error: incompatible types"),
        "{err}"
    );
    assert!(!sample.join("cases/main/expected").exists());
}
