//! A small Go program recorded with Go, converted by hand and compared:
//! the skeleton the rules write, answers read by the same check that reads
//! the model's, and `rustport compare` over every case (issue #104).

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use rustport::fill::accept::{Ask, read};
use rustport::skeleton::{self, Filled, Rendered, Skeleton};
use serde_json::Value;

use super::{parse_report, rustport, shared_target, stderr_text, stdout_text, write};

pub struct GoSample {
    pub dir: PathBuf,
    cases: usize,
}

impl GoSample {
    /// Writes the sample `name`: the files under `src/` and the cases
    /// (name, `args`), and records what Go gives.
    pub fn record(
        root: &Path,
        name: &str,
        files: &[(&str, &str)],
        cases: &[(&str, &[&str])],
    ) -> GoSample {
        let dir = root.join(name);
        write(
            &dir.join("sample.toml"),
            &format!(
                "name = \"{name}\"\nlang = \"go\"\ndescription = \"test sample\"\n\n[original]\nbuild = [\"go\", \"-C\", \"{{src}}\", \"build\", \"-trimpath\", \"-o\", \"{{bin}}\", \".\"]\nrun = [\"{{bin}}\"]\n\n[rust]\nbin = \"{name}\"\n"
            ),
        );
        write(
            &dir.join("src/go.mod"),
            &format!("module {name}\n\ngo 1.27\n"),
        );
        for (file, text) in files {
            write(&dir.join("src").join(file), text);
        }
        for (case, args) in cases {
            write(
                &dir.join("cases").join(case).join("case.toml"),
                &format!("args = {args:?}\n"),
            );
        }
        let sample = GoSample {
            dir,
            cases: cases.len(),
        };
        let input = rustport::convert::read_input(&sample.dir, None).unwrap();
        assert!(
            input.program.unsupported.is_empty(),
            "{:?}",
            input.program.unsupported
        );
        let out = rustport().arg("record").arg(&sample.dir).output().unwrap();
        assert_eq!(
            out.status.code(),
            Some(0),
            "{}{}",
            stdout_text(&out),
            stderr_text(&out)
        );
        sample
    }

    /// What Go gave for a case: `stdout`, `stderr` or `exit_code`.
    pub fn expected(&self, case: &str, file: &str) -> String {
        fs::read_to_string(
            self.dir
                .join("cases")
                .join(case)
                .join("expected")
                .join(file),
        )
        .unwrap()
    }

    /// The skeleton of the program, as `convert` makes it.
    pub fn skeleton(&self) -> Skeleton {
        let input = rustport::convert::read_input(&self.dir, None).unwrap();
        skeleton::generate(&input.program, &input.package)
    }

    /// The skeleton by itself, `todo!()` bodies and empty types in place of
    /// the model's, passes `cargo check`.
    pub fn check_skeleton(&self) {
        let out = rustport()
            .arg("convert")
            .arg(&self.dir)
            .arg("--skeleton-only")
            .arg("--out")
            .arg(self.dir.with_extension("skeleton"))
            .arg("--target-dir")
            .arg(shared_target("go-skeletons"))
            .output()
            .unwrap();
        assert_eq!(
            out.status.code(),
            Some(0),
            "{}{}",
            stdout_text(&out),
            stderr_text(&out)
        );
    }

    /// Fills the skeleton with one answer per module, builds the crate and
    /// asks for no difference from Go in any case.
    pub fn compare(&self, answers: &[(&str, &str)]) {
        let rendered = fill(&self.skeleton(), answers);
        let krate = self.dir.with_extension("rs");
        for (path, text) in &rendered.files {
            write(&krate.join(path), text);
        }
        let json = rustport()
            .arg("compare")
            .arg(&self.dir)
            .arg("--rust")
            .arg(&krate)
            .arg("--json")
            .arg("--target-dir")
            .arg(shared_target("go-samples"))
            .output()
            .unwrap();
        let report = parse_report(&json);
        let cases = report["cases"]
            .as_array()
            .unwrap_or_else(|| panic!("{}", stderr_text(&json)));
        assert_eq!(cases.len(), self.cases, "{}", stderr_text(&json));
        for case in cases {
            assert_eq!(
                case["mismatches"],
                Value::Array(Vec::new()),
                "{}",
                case["name"]
            );
        }
        assert_eq!(json.status.code(), Some(0), "{}", stderr_text(&json));
    }
}

/// Reads one answer per module as the model's, which must fill every slot
/// the rules left with nothing refused, and renders the crate.
pub fn fill(s: &Skeleton, answers: &[(&str, &str)]) -> Rendered {
    let mut filled = Filled::default();
    let mut asked = 0;
    for (module, code) in answers {
        let wanted: BTreeSet<String> = s
            .slots
            .iter()
            .filter(|slot| slot.module == *module && slot.rule_body.is_none())
            .map(|slot| slot.id.clone())
            .collect();
        asked += wanted.len();
        let answer = read(
            &Ask {
                skeleton: s,
                default_module: Some(module),
                wanted: &wanted,
                require_all: true,
            },
            &format!("```rust\n{code}\n```\n"),
        );
        assert!(answer.problems.is_empty(), "{:#?}", answer.problems);
        answer.apply(&mut filled);
    }
    let left = s.slots.iter().filter(|slot| slot.rule_body.is_none());
    assert_eq!(asked, left.count(), "a module without an answer");
    s.render(&filled)
}
