//! A Kotlin original in the sandbox (issue #345). Its program is a JVM like
//! a Java one (tests/java.rs); what is new is the build: `kotlinc` is a shell
//! script that starts the `java` on `PATH`, so the compiler is a grandchild
//! of rustport and needs a second installation (`docs/sandbox.md`).

mod common;

use std::ffi::OsString;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use common::{repo, rustport, stderr_text, stdout_text, write};
use rustport::commands::prepare_original;
use rustport::exec::run_case;
use rustport::outcome;
use rustport::sample;
use rustport::sandbox::{self, Isolation, Support};

/// `tests/samples.rs` checks the recordings under the kernel's own rules.
/// Below Landlock ABI 6 the seccomp filter limits signals to the process
/// rustport started, and the compiler's JVM is not that one.
#[test]
fn the_sample_gives_its_recorded_results_under_the_abi_4_rules() {
    let Support::Landlock { abi } = sandbox::support() else {
        panic!("Landlock is required for these tests")
    };
    let abi4 = Isolation::Confined { abi: (*abi).min(4) };
    let sample = sample::load(&repo().join("samples/kotlin/stride")).unwrap();
    let original = prepare_original(&sample, abi4)
        .unwrap_or_else(|e| panic!("{}\n{}", e.message(), e.log().unwrap_or_default()));
    assert_eq!(sample.cases.len(), 35);
    // Git's `core.autocrlf` can turn this input into LF when it is committed,
    // and the case would still pass.
    let crlf = repo().join("samples/kotlin/stride/cases/crlf/input/log.txt");
    let crlf = fs::read_to_string(crlf).unwrap();
    assert_eq!(crlf.matches("\r\n").count(), 14);
    assert_eq!(crlf.matches('\n').count(), 14);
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

const SUMS: &str = r#"package sums

fun main() {
    val total = generateSequence(::readlnOrNull).sumOf { it.toDouble() }
    println(total)
}
"#;

/// A sample of one file `sums/Main.kt`, built and run with the very words
/// (JVM flags included) of `samples/kotlin/stride`, but with the compiler's
/// output at `jar`.
fn kotlin_sample(root: &Path, main_kt: &str, jar: &str) -> PathBuf {
    let words = fs::read_to_string(repo().join("samples/kotlin/stride/sample.toml")).unwrap();
    let to = "\"-d\", \"{bin}.jar\"";
    assert_eq!(words.matches(to).count(), 1);
    let words = words
        .replace("stride", "sums")
        .replace(to, &format!("\"-d\", {jar:?}"));
    write(&root.join("sample.toml"), &words);
    write(&root.join("src/sums/Main.kt"), main_kt);
    write(&root.join("cases/main/case.toml"), "stdin = \"in.txt\"\n");
    write(&root.join("cases/main/in.txt"), "1.5\n2\n3\n");
    root.to_path_buf()
}

/// The build reads and runs the JDK of the `java` on `PATH`, and writes
/// neither there nor in the sample. The `JAVA_HOME` of rustport's own
/// environment does not reach it: `kotlinc` would prefer that one's `java`.
#[test]
fn a_kotlin_build_uses_the_java_on_path_and_writes_only_its_own_folder() {
    let tmp = tempfile::tempdir().unwrap();
    // The `java` on `PATH` is a link here, so that its installation as found
    // is a folder this test may let the unconfined build write in.
    let path = sandbox::host_path();
    let java = sandbox::find_program(Some(&path), "java".as_ref()).expect("java on PATH");
    let jdk = tmp.path().join("jdk");
    fs::create_dir_all(jdk.join("bin")).unwrap();
    std::os::unix::fs::symlink(java.canonicalize().unwrap(), jdk.join("bin/java")).unwrap();
    let mut path_with_jdk = OsString::from(jdk.join("bin"));
    path_with_jdk.push(":");
    path_with_jdk.push(&path);
    let other = tmp.path().join("other-jdk");
    let broken = other.join("bin/java");
    write(
        &broken,
        "#!/bin/sh\necho the java of JAVA_HOME >&2\nexit 3\n",
    );
    fs::set_permissions(&broken, fs::Permissions::from_mode(0o755)).unwrap();
    let record = |sample: &Path, options: &[&str]| {
        rustport()
            .arg("record")
            .arg(sample)
            .args(options)
            .env("PATH", &path_with_jdk)
            .env("JAVA_HOME", &other)
            .output()
            .unwrap()
    };

    let sample = kotlin_sample(&tmp.path().join("sums"), SUMS, "{bin}.jar");
    let out = record(&sample, &[]);
    assert_eq!(out.status.code(), Some(0), "{}", stderr_text(&out));
    let recorded = |name: &str| fs::read_to_string(sample.join("cases/main/expected").join(name));
    assert_eq!(recorded("stdout").unwrap(), "6.5\n");
    assert_eq!(recorded("stderr").unwrap(), "");

    for (name, planted) in [
        ("in-jdk", jdk.join("planted.jar")),
        ("in-sample", tmp.path().join("in-sample/src/planted.jar")),
    ] {
        let jar = planted.display().to_string();
        let sample = kotlin_sample(&tmp.path().join(name), SUMS, &jar);
        let out = record(&sample, &[]);
        let err = stderr_text(&out);
        assert_eq!(out.status.code(), Some(1), "{name}: {err}");
        assert!(
            err.contains("원본 빌드에 실패했습니다(종료 코드 1)")
                && err.contains(&format!("error: invalid jar path: {jar}")),
            "{name}: {err}"
        );
        assert!(!planted.exists(), "{name}");
        // Unconfined the same build writes it: the path was right.
        record(&sample, &["--no-sandbox"]);
        assert!(planted.exists(), "{name}");
    }
}

#[test]
fn a_kotlin_source_that_does_not_compile_is_a_failed_build() {
    let tmp = tempfile::tempdir().unwrap();
    let broken = SUMS.replace("val total =", "val total: Int =");
    let sample = kotlin_sample(tmp.path(), &broken, "{bin}.jar");
    let out = rustport().arg("record").arg(&sample).output().unwrap();
    let err = stderr_text(&out);
    assert_eq!(out.status.code(), Some(1), "{}{err}", stdout_text(&out));
    assert!(
        err.contains("원본 빌드에 실패했습니다(종료 코드 1)"),
        "{err}"
    );
    assert!(err.contains("sums/Main.kt:4:"), "{err}");
    assert!(err.contains("error: "), "{err}");
    // The colors of the compiler's messages come from a library it unpacks
    // in `/tmp`, which the sandbox refuses with a line of its own.
    assert!(!err.contains("jansi"), "{err}");
    assert!(!sample.join("cases/main/expected").exists());
}
