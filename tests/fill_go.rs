//! Filling a Go skeleton (stage 4B) without a model: the prompts on the
//! invstock sample and the Go rules of the answer check. Needs Go 1.27,
//! as `tests/frontend_go.rs` does.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use rustport::fill::accept::{Answer, Ask, read};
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

/// The answer to one slot: its own signature with `body`.
fn answer(s: &Skeleton, id: &str, body: &str) -> Answer {
    let slot = s.slots.iter().find(|slot| slot.id == id).unwrap();
    let signature = slot.signature.as_deref().unwrap();
    let module = id.split("::").next().unwrap();
    let wanted: BTreeSet<String> = [id.to_string()].into();
    read(
        &Ask {
            skeleton: s,
            default_module: Some(module),
            wanted: &wanted,
            require_all: true,
        },
        &format!("```rust\n{signature} {{\n    {body}\n}}\n```\n"),
    )
}

fn messages(answer: &Answer) -> String {
    answer
        .problems
        .iter()
        .map(|p| p.message.clone())
        .collect::<Vec<_>>()
        .join("\n")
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

/// The runtime writes os.Stdout and os.Stderr unbuffered, as Go does, and
/// `go::os::exit` flushes nothing: output past it (std's printing macros
/// or streams) could be lost or land elsewhere, so it is refused, while
/// the runtime's own macros (`go::println!`) are not. std::process and
/// std::fs are refused as in Python and C; the `rt_` names only where the
/// Go function writes files.
#[test]
fn go_answers_reach_streams_processes_and_files_only_through_the_runtime() {
    let (s, _) = invstock();
    let id = "main_go::join_counts";
    let streams = "Go 변환에서는 표준 입출력을 런타임으로만 씁니다";
    for (body, expected) in [
        ("println!(\"{}\", 1); String::new()", streams),
        ("print!(\"x\"); String::new()", streams),
        ("eprintln!(\"x\"); String::new()", streams),
        ("std::println!(\"x\"); String::new()", streams),
        ("::std::eprint!(\"x\"); String::new()", streams),
        ("dbg!(counts); String::new()", streams),
        ("let _ = std::io::stdout(); String::new()", streams),
        (
            "use std::io::{Write, stderr}; let _ = stderr(); String::new()",
            streams,
        ),
        (
            "use std::io as sio; String::new()",
            "Go 변환에서는 std::io 모듈을 다른 이름으로",
        ),
        (
            "std::process::exit(1)",
            "Go 변환에서는 std::process를 쓸 수 없습니다",
        ),
        (
            "use std::process; process::exit(1)",
            "Go 변환에서는 std::process를 쓸 수 없습니다",
        ),
        (
            "let _ = std::fs::read(\"x\"); String::new()",
            "go::os::rt_write_file",
        ),
        (
            "let _ = go::os::rt_write_file(\"x\", b\"\", 0o644); String::new()",
            "원본 Go 함수가 파일을 바꾸지 않으므로",
        ),
        ("unsafe { String::new() }", "unsafe를 쓸 수 없습니다"),
        ("todo!()", "todo!로 남긴 본문은 받지 않습니다"),
    ] {
        let got = answer(&s, id, body);
        assert!(
            messages(&got).contains(expected),
            "{body}: {}",
            messages(&got)
        );
        assert!(got.functions.is_empty(), "{body}");
    }
    for body in [
        "go::println!(\"x\", counts.len()); go::sprintf!(\"%d\", 1)",
        "go::fprintln!(&mut go::os::stderr(), \"x\"); String::new()",
        "go::fmt::println(&[go::v(&1)]); String::new()",
        "use std::io::Write; let mut v: Vec<u8> = Vec::new(); let _ = v.write_all(b\"x\"); String::new()",
        "go::os::exit(1)",
    ] {
        let got = answer(&s, id, body);
        assert!(got.problems.is_empty(), "{body}: {}", messages(&got));
        assert_eq!(got.functions.len(), 1, "{body}");
    }
}

/// `run` writes the report with `os.WriteFile(*out, ..., reportPerm)`
/// (`const reportPerm = 0o644`): the answer's `rt_write_file` call must
/// pass the constant or its value, as the Go frontend recorded the call
/// from `go/types` (stage 4 decision 7).
#[test]
fn go_permissions_are_compared_with_the_frontends_record() {
    let (s, _) = invstock();
    let id = "main_go::run";
    let slot = s.slots.iter().find(|slot| slot.id == id).unwrap();
    assert!(slot.writes_files);
    for body in [
        "let _ = go::os::rt_write_file(\"o\", b\"\", REPORT_PERM as u32); 0",
        "let _ = go::os::rt_write_file(\"o\", b\"\", 0o644); 0",
        "let perm = 0o644; let _ = go::os::rt_write_file(\"o\", b\"\", perm); 0",
    ] {
        let got = answer(&s, id, body);
        assert!(got.problems.is_empty(), "{body}: {}", messages(&got));
    }
    for body in [
        "let _ = go::os::rt_write_file(\"o\", b\"\", 0o600); 0",
        "let _ = go::os::rt_write_file(\"o\", b\"\", go::os::MODE_PERM); 0",
        "let report_perm = 0o600; let _ = go::os::rt_write_file(\"o\", b\"\", report_perm); 0",
    ] {
        let got = answer(&s, id, body);
        assert!(
            messages(&got).contains(
                "원본 Go 함수의 os.WriteFile(68번째 줄)가 권한을 `reportPerm`로 주는데 응답의 rt_ 호출 인자에 그 권한이 없습니다"
            ),
            "{body}: {}",
            messages(&got)
        );
    }
}

/// The Go rules of the answer check at their worst shapes, n = 2000: one
/// function with 2000 runtime and 2000 std printing macros, 2000 `rt_`
/// calls passing the same name, and 2000 `use` lines of std::io names.
/// Each check reads the tokens once.
#[test]
fn go_answer_checks_read_in_seconds() {
    let (s, _) = invstock();
    let n = 2000;
    let mut body = String::new();
    for i in 0..n {
        body.push_str(&format!(
            "go::println!(\"a\", {i}); println!(\"{{}}\", {i}); use std::io::stdout as o{i}; let _ = go::os::rt_write_file(\"o\", b\"\", REPORT_PERM as u32);\n    "
        ));
    }
    body.push('0');
    let started = std::time::Instant::now();
    let got = answer(&s, "main_go::run", &body);
    let took = started.elapsed();
    assert!(took.as_secs() < 10, "{took:?}");
    assert_eq!(
        got.problems.len(),
        1,
        "{}",
        messages(&got).chars().take(500).collect::<String>()
    );
    assert!(messages(&got).contains("Go 변환에서는 표준 입출력을 런타임으로만 씁니다"));
}
