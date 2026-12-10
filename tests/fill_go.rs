//! Filling a Go skeleton (stage 4B) without a model: the prompts on the
//! invstock sample. Needs Go 1.27, as `tests/frontend_go.rs` does.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use rustport::fill::prompt;
use rustport::frontend_go::extract_go;
use rustport::skeleton::{self, Filled, Skeleton};

fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn invstock() -> (Skeleton, BTreeMap<String, String>) {
    let src = repo().join("samples/go/invstock/src");
    let program = extract_go(&src).unwrap();
    let skeleton = skeleton::generate(&program, "invstock");
    assert!(skeleton.is_go());
    let mut sources = BTreeMap::new();
    for name in [
        "main.go",
        "internal/stock/stock.go",
        "internal/report/report.go",
    ] {
        sources.insert(
            name.to_string(),
            std::fs::read_to_string(src.join(name)).unwrap(),
        );
    }
    (skeleton, sources)
}

#[test]
fn go_prompts_hold_the_rules_the_runtime_and_the_source() {
    let (s, sources) = invstock();
    let system = prompt::system(&s);
    assert_eq!(system, prompt::SYSTEM_GO);
    // Stage 4 decisions 4 to 8, in the fixed rules.
    for needle in [
        "Result<T, go::Error>",
        "wrapping_add, wrapping_sub, wrapping_mul",
        "go::os::rt_write_file",
        "only in a function whose Go code calls them",
        "go::os::exit(n)",
        "Do not use std::process at all",
        "No std::fs",
        "no unsafe",
        "never println!, print!",
        "The order Go iterates a map in, and the order sort.Slice leaves equal elements in, are not fixed",
    ] {
        assert!(system.contains(needle), "{needle}");
    }
    // Fixed rules only (decision 9): no path, no source.
    assert!(!system.contains("/home/") && !system.contains("ParseLine"));
    let slots: Vec<_> = s.module_slots("stock");
    let text = prompt::fill(&s, &Filled::default(), "stock", &sources, &slots, &[]);
    // The runtime first, then the crate, then the package's Go source.
    let runtime = text.find("The runtime module `crate::go`").unwrap();
    let crate_outline = text.find("The crate: every module").unwrap();
    let source = text
        .find("Go `internal/stock/stock.go`:\n\n```go\n")
        .unwrap();
    assert!(runtime < crate_outline && crate_outline < source);
    for needle in [
        "// crate::go::strconv (src/go/strconv.rs)",
        "pub fn atoi(s: &str) -> Result<i64, Error>;",
        "pub fn rt_write_file(name: &str, data: &[u8], perm: FileMode) -> Result<(), Error>;",
        "pub fn exit(code: i64) -> !;",
        "func ParseLine(text string) (Movement, error) {",
        "- `pub fn parse_line(mut text: &str) -> Result<Movement, go::Error>` (free function, Go `ParseLine`).",
    ] {
        assert!(text.contains(needle), "{needle}");
    }
    // The Unicode tables are data, not API.
    assert!(!text.contains("// crate::go::tables"));
    assert!(!text.contains("Go `main.go`"));
    // A package variable's cell: computed once before init and main.
    let main_slots: Vec<_> = s.module_slots("main_go");
    let text = prompt::fill(
        &s,
        &Filled::default(),
        "main_go",
        &sources,
        &main_slots,
        &[],
    );
    assert!(
        text.contains("- `pub fn init_value_of_version() -> go::Ptr<bool>` (free function, Go `version`). It returns the initial value of the Go package variable `version`: src/main.rs calls it once, before `init` and `main`"),
        "{text}"
    );
    // Fixing after cases names the Go run.
    let text = prompt::case_fix(&s, &Filled::default(), &sources, &BTreeMap::new(), &[]);
    assert!(text.contains("behave differently from the Go program built with go build and run"));
}

fn write_project(dir: &Path, files: &[(&str, &str)]) {
    std::fs::create_dir_all(dir).unwrap();
    std::fs::write(dir.join("go.mod"), "module probe\n\ngo 1.27\n").unwrap();
    for (name, text) in files {
        let path = dir.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
}

/// A Go package is one Rust module: the prompt about it shows every file
/// of the package, not only the first.
#[test]
fn a_package_of_several_files_is_shown_whole() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    let files = [
        (
            "main.go",
            "package main\n\nimport \"probe/internal/calc\"\n\nfunc main() { println(calc.Twice(2)) }\n",
        ),
        (
            "internal/calc/a.go",
            "package calc\n\n// Twice doubles n.\nfunc Twice(n int) int { return add(n, n) }\n",
        ),
        (
            "internal/calc/b.go",
            "package calc\n\nfunc add(a, b int) int { return a + b }\n",
        ),
    ];
    write_project(&src, &files);
    let program = extract_go(&src).unwrap();
    let s = skeleton::generate(&program, "probe");
    assert_eq!(s.includes["calc"], ["internal/calc/b.go"]);
    let sources: BTreeMap<String, String> = files
        .iter()
        .map(|(name, text)| (name.to_string(), text.to_string()))
        .collect();
    let slots: Vec<_> = s.module_slots("calc");
    let text = prompt::fill(&s, &Filled::default(), "calc", &sources, &slots, &[]);
    assert!(text.contains("Go `internal/calc/a.go`:\n\n```go\npackage calc"));
    assert!(text.contains("Go `internal/calc/b.go`:\n\n```go\npackage calc"));
    assert!(!text.contains("Go `main.go`"));
}
