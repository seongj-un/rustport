//! The samples under `samples/`: each one's original still matches its
//! recorded results, its reference-rust crate passes every case, and the
//! sample meets the stage-0 rules (case kinds, safe Rust, allowed crates).

mod common;

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use common::{parse_report, repo, rustport, shared_target, stderr_text, stdout_text, tree};

/// Samples without a hand-written reference crate (`<lang>/<name>`): the
/// Go sample's own conversion is compared with it in stage 4B
/// (docs/convert-go.md), and the Java and Kotlin samples' will be (issues
/// #344 and #345). The
/// partial conversion samples have a reference core instead
/// (`reference-partial/`, tests/partial_py.rs, tests/partial_ts.rs and
/// tests/partial_c.rs). Every other sample must have one.
const WITHOUT_REFERENCE: &[&str] = &[
    "c/blockpack",
    "go/invstock",
    "java/tabbook",
    "kotlin/stride",
    "python/depots",
    "python/dupfind",
    "ts/namematch",
];

/// `samples/<lang>/<name>` folders, sorted.
fn sample_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    for lang in fs::read_dir(repo().join("samples")).unwrap() {
        let lang = lang.unwrap().path();
        if !lang.is_dir() {
            continue;
        }
        for sample in fs::read_dir(&lang).unwrap() {
            let sample = sample.unwrap().path();
            if sample.join("sample.toml").is_file() {
                dirs.push(sample);
            }
        }
    }
    dirs.sort();
    dirs
}

/// The sample's `reference-rust` crate; `None` for the samples of
/// [`WITHOUT_REFERENCE`], which must not have one.
fn reference(sample: &Path) -> Option<PathBuf> {
    let name = format!(
        "{}/{}",
        sample
            .parent()
            .unwrap()
            .file_name()
            .unwrap()
            .to_string_lossy(),
        sample.file_name().unwrap().to_string_lossy()
    );
    let dir = sample.join("reference-rust");
    if WITHOUT_REFERENCE.contains(&name.as_str()) {
        assert!(!dir.exists(), "{name} is listed without a reference crate");
        return None;
    }
    assert!(dir.is_dir(), "{name} has no reference-rust crate");
    Some(dir)
}

fn case_dirs(sample: &Path) -> Vec<PathBuf> {
    let mut cases: Vec<PathBuf> = fs::read_dir(sample.join("cases"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.is_dir())
        .collect();
    cases.sort();
    cases
}

fn has_hangul(bytes: &[u8]) -> bool {
    String::from_utf8_lossy(bytes)
        .chars()
        .any(|c| ('\u{AC00}'..='\u{D7A3}').contains(&c))
}

#[test]
fn there_is_one_sample_per_language() {
    let langs: Vec<String> = sample_dirs()
        .iter()
        .map(|dir| {
            dir.parent()
                .unwrap()
                .file_name()
                .unwrap()
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    // One whole-conversion sample per language, plus c/blockpack,
    // python/dupfind, python/depots and ts/namematch for stage 5's
    // partial conversion (docs/partial.md, docs/partial-ts.md).
    assert_eq!(
        langs,
        [
            "c", "c", "go", "java", "kotlin", "python", "python", "python", "ts", "ts"
        ]
    );
}

#[test]
fn samples_cover_the_required_case_kinds() {
    for sample in sample_dirs() {
        let cases = case_dirs(&sample);
        assert!(
            cases.len() >= 8,
            "{}: {} cases",
            sample.display(),
            cases.len()
        );
        let mut exits = BTreeSet::new();
        let (mut writes_file, mut reads_stdin, mut hangul) = (false, false, false);
        for case in &cases {
            let expected = case.join("expected");
            let exit = fs::read_to_string(expected.join("exit_code"))
                .unwrap_or_else(|_| panic!("{} has no recorded exit_code", case.display()));
            exits.insert(exit.trim_end().to_string());
            writes_file |= expected.join("files").is_dir();
            let case_toml = fs::read_to_string(case.join("case.toml")).unwrap();
            reads_stdin |= case_toml
                .lines()
                .any(|l| l.trim_start().starts_with("stdin"));
            hangul |= has_hangul(case_toml.as_bytes())
                || tree(case)
                    .iter()
                    .any(|(path, content)| !path.starts_with("expected") && has_hangul(content));
        }
        let name = sample.display();
        assert!(exits.contains("2"), "{name}: no usage error case (exit 2)");
        assert!(
            exits.contains("1"),
            "{name}: no runtime error case (exit 1)"
        );
        assert!(writes_file, "{name}: no case writes a result file");
        assert!(reads_stdin, "{name}: no case reads stdin");
        assert!(hangul, "{name}: no case has Hangul input");
    }
}

#[test]
fn reference_crates_are_safe_and_use_allowed_crates_only() {
    for sample in sample_dirs() {
        let Some(crate_dir) = reference(&sample) else {
            continue;
        };
        // The same check rustport runs before `compare --rust` builds it.
        let checked =
            rustport::crate_check::check(&crate_dir, rustport::crate_check::Origin::Given)
                .unwrap_or_else(|problems| panic!("{}: {problems:#?}", crate_dir.display()));
        assert_eq!(checked.unsafe_count, 0, "{}: unsafe", crate_dir.display());
        for name in &checked.dependencies {
            assert!(
                rustport::crate_check::ALLOWED_CRATES.contains(&name.as_str()),
                "{name}"
            );
        }
    }
}

#[test]
fn samples_match_their_recordings_and_reference_crates() {
    for sample in sample_dirs() {
        let before = tree(&sample);

        let check = rustport()
            .arg("record")
            .arg(&sample)
            .arg("--check")
            .output()
            .unwrap();
        assert_eq!(
            check.status.code(),
            Some(0),
            "record --check {}:\n{}{}",
            sample.display(),
            stdout_text(&check),
            stderr_text(&check)
        );

        if let Some(crate_dir) = reference(&sample) {
            let out = rustport()
                .arg("compare")
                .arg(&sample)
                .arg("--rust")
                .arg(crate_dir)
                .arg("--json")
                .arg("--target-dir")
                .arg(shared_target("samples"))
                .output()
                .unwrap();
            let report = parse_report(&out);
            assert_eq!(
                out.status.code(),
                Some(0),
                "compare {}: {report}\n{}",
                sample.display(),
                stderr_text(&out)
            );
            assert_eq!(report["summary"]["passed"], report["summary"]["total"]);
            assert_eq!(report["summary"]["total"], case_dirs(&sample).len());
        }

        assert_eq!(tree(&sample), before, "a run changed {}", sample.display());
    }
}
