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

/// The shift rule of SYSTEM_GO, as written there, gives what Go 1.27.5
/// gives on linux/amd64 for counts past the width and past u32 (`n as
/// u32` made 1<<32 a shift by 0). Go's values: `one<<n`, `int64(1)<<n`,
/// `(one<<63)>>n`, `int64(-8)>>n` with `one` a uint64.
#[test]
fn the_shift_rule_gives_gos_values() {
    let go: [(u64, u64, i64, u64, i64); 10] = [
        (0, 1, 1, 9223372036854775808, -8),
        (3, 8, 8, 1152921504606846976, -1),
        (31, 2147483648, 2147483648, 4294967296, -1),
        (32, 4294967296, 4294967296, 2147483648, -1),
        (63, 9223372036854775808, i64::MIN, 1, -1),
        (64, 0, 0, 0, -1),
        (65, 0, 0, 0, -1),
        (1 << 32, 0, 0, 0, -1),
        ((1 << 32) + 1, 0, 0, 0, -1),
        ((1 << 63) + 2, 0, 0, 0, -1),
    ];
    for (n, shl_u, shl_i, shr_u, shr_i) in go {
        let x: u64 = 1;
        assert_eq!(
            u32::try_from(n)
                .ok()
                .and_then(|n| x.checked_shl(n))
                .unwrap_or(0),
            shl_u,
            "{n}"
        );
        let x: i64 = 1;
        assert_eq!(
            u32::try_from(n)
                .ok()
                .and_then(|n| x.checked_shl(n))
                .unwrap_or(0),
            shl_i,
            "{n}"
        );
        let x: u64 = 1 << 63;
        assert_eq!(
            u32::try_from(n)
                .ok()
                .and_then(|n| x.checked_shr(n))
                .unwrap_or(0),
            shr_u,
            "{n}"
        );
        let x: i64 = -8;
        assert_eq!(
            u32::try_from(n)
                .ok()
                .and_then(|n| x.checked_shr(n))
                .unwrap_or(if x < 0 { -1 } else { 0 }),
            shr_i,
            "{n}"
        );
    }
    // The old rule cut the count: a shift by 1<<32 was a shift by 0.
    let n: u64 = 1 << 32;
    assert_eq!(1u64.checked_shl(n as u32).unwrap_or(0), 1);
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
        // Issue #69: shifts past the width and MinInt64 / -1 as Go.
        "wrapping_div and wrapping_rem",
        // Issue #78 (#73's Go part): a count past u32 is not cut, a
        // negative signed count panics.
        "u32::try_from(n).ok().and_then(|n| x.checked_shl(n)).unwrap_or(0)",
        "u32::try_from(n).ok().and_then(|n| x.checked_shr(n)).unwrap_or(0)",
        ".unwrap_or(if x < 0 { -1 } else { 0 }) for a signed x",
        "runtime error: negative shift amount",
        // Issue #77: floats to integers through the runtime.
        "int(x) and int64(x) are go::float_to_i64(x)",
        "go::float_to_u8",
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
    let text = prompt::case_fix(&s, &Filled::default(), &sources, &BTreeMap::new(), &[], &[]);
    assert!(text.contains("behave differently from the Go program built with go build and run"));
    // Issue #75: a panic in the case run shows without its thread id,
    // which changes on every run and would break the recording's key.
    let case = |id: &str| prompt::CaseFeedback {
        name: "boom".into(),
        args: vec!["x".into()],
        stdin: None,
        env: BTreeMap::new(),
        input_files: Vec::new(),
        differences: vec![format!(
            "- stderr differs:\n  expected: \"\"\n  actual: \"\\nthread 'main' ({id}) panicked at src/main_go.rs:20:5:\\nindex out of bounds\\nnote: run with `RUST_BACKTRACE=1`\\n\"\n"
        )],
    };
    let first = prompt::case_fix(
        &s,
        &Filled::default(),
        &sources,
        &BTreeMap::new(),
        &[case("505005")],
        &[],
    );
    let second = prompt::case_fix(
        &s,
        &Filled::default(),
        &sources,
        &BTreeMap::new(),
        &[case("548057")],
        &[],
    );
    assert_eq!(first, second);
    assert!(
        first.contains("thread 'main' panicked at src/main_go.rs:20:5:"),
        "{first}"
    );
    assert!(!first.contains("505005"), "{first}");
}

/// Issue #312: the runtime's scanner and the rules for it are told only to a
/// program that calls `fmt.Scan` or one of its forms; the prompts of every
/// other program stay as they were (`tests/replay` finds its answers by
/// them).
#[test]
fn the_scanner_is_described_only_to_programs_that_scan() {
    let (s, sources) = invstock();
    let slots: Vec<_> = s.module_slots("stock");
    let before = prompt::fill(&s, &Filled::default(), "stock", &sources, &slots, &[]);
    assert!(!before.contains("fscan") && !before.contains("go::scan"));
    let mut program = extract_go(&repo().join("samples/go/invstock/src")).unwrap();
    assert!(program.library_calls.is_empty());
    program.library_calls = vec!["fmt.Scan".to_string()];
    let s = skeleton::generate(&program, "invstock");
    let slots: Vec<_> = s.module_slots("stock");
    let after = prompt::fill(&s, &Filled::default(), "stock", &sources, &slots, &[]);
    for needle in [
        "// crate::go::scan (src/go/scan.rs)",
        "pub fn fscan<",
        "pub fn sscanf(",
        prompt::GO_SCAN,
    ] {
        assert!(after.contains(needle), "{needle}");
    }
    assert!(
        prompt::GO_SCAN.contains("go::fmt::fscanf(&mut go::os::stdin(), \"%d\", &mut [&mut a])")
    );
    // Without the module and the rules it is the same text.
    let start = after.find("// crate::go::scan (").unwrap();
    let end = start + after[start..].find("// crate::go::slices (").unwrap();
    let without = format!("{}{}", &after[..start], &after[end..]).replace(prompt::GO_SCAN, "");
    assert_eq!(without, before);
}

/// Issue #75: what `without_thread_ids` takes out and what it leaves, and
/// its time on a worst shape (n = 2000).
#[test]
fn panic_lines_lose_only_their_thread_id() {
    let cases = [
        (
            "thread 'main' (505005) panicked at src/main_go.rs:20:5:\nboom\n",
            "thread 'main' panicked at src/main_go.rs:20:5:\nboom\n",
        ),
        (
            "thread '<unnamed>' (7) panicked at x.rs:1:1:",
            "thread '<unnamed>' panicked at x.rs:1:1:",
        ),
        // Not a panic line: left as it is.
        ("thread 'main' (12) exited", "thread 'main' (12) exited"),
        ("thread 'main' () panicked", "thread 'main' () panicked"),
        ("thread 'main' (1a) panicked", "thread 'main' (1a) panicked"),
        (
            "thread 'ma\nin' (1) panicked",
            "thread 'ma\nin' (1) panicked",
        ),
        ("thread 'main", "thread 'main"),
        ("thread '", "thread '"),
        // A program's own output that looks like one is changed too; the
        // expected side has no Rust thread ids, so nothing is lost there.
        (
            "a thread 'x' (1) panicked, thread 'y' (22) panicked",
            "a thread 'x' panicked, thread 'y' panicked",
        ),
        (
            "스레드 thread '한' (3) panicked",
            "스레드 thread '한' panicked",
        ),
    ];
    for (text, want) in cases {
        assert_eq!(prompt::without_thread_ids(text), want, "{text:?}");
    }
    // 2000 panic lines, 2000 openings without an end on one line, and a
    // name that runs to the end: well under a second.
    let started = std::time::Instant::now();
    let lines = "thread 'main' (123456789) panicked at a.rs:1:1:\n".repeat(2000);
    let opened = "thread '".repeat(2000);
    let long = format!("thread '{}", "x".repeat(200_000));
    let got = prompt::without_thread_ids(&lines);
    assert_eq!(got, "thread 'main' panicked at a.rs:1:1:\n".repeat(2000));
    assert_eq!(prompt::without_thread_ids(&opened), opened);
    assert_eq!(prompt::without_thread_ids(&long), long);
    assert!(
        started.elapsed() < std::time::Duration::from_secs(2),
        "{:?}",
        started.elapsed()
    );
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
/// (`const reportPerm = 0o644`). Issue #71: the answer check no longer
/// reads the permission argument; the frontend's record gives the call's
/// bound, the rules cap the runtime's file writes at it from `main`, and
/// `rt_write_file` refuses more bits when it runs (`tests/mode_caps.rs`).
#[test]
fn go_permission_arguments_are_left_to_the_runtime() {
    let (s, _) = invstock();
    let id = "main_go::run";
    let slot = s.slots.iter().find(|slot| slot.id == id).unwrap();
    assert!(slot.writes_files);
    assert_eq!(slot.file_modes[0].bound, Some(0o644));
    assert!(
        s.main_rs()
            .contains("fn main() {\n    go::os::seal_mode_caps(Some(0o644), "),
        "{}",
        s.main_rs()
    );
    for body in [
        "let _ = go::os::rt_write_file(\"o\", b\"\", REPORT_PERM as u32); 0",
        "let _ = go::os::rt_write_file(\"o\", b\"\", 0o644); 0",
        "let perm = 0o644; let _ = go::os::rt_write_file(\"o\", b\"\", perm); 0",
        "let _ = go::os::rt_write_file(\"o\", b\"\", 0o600); 0",
        "let _ = go::os::rt_write_file(\"o\", b\"\", go::os::MODE_PERM); 0",
        "let report_perm = 0o600; let _ = go::os::rt_write_file(\"o\", b\"\", report_perm); 0",
    ] {
        let got = answer(&s, id, body);
        assert!(got.problems.is_empty(), "{body}: {}", messages(&got));
    }
}

/// The answers PR #68's security review got past the check (issue #69),
/// each refused now: a runtime call the original does not make, a helper
/// that writes, the runtime function taken as a value or renamed, an
/// `impl Drop` for another module's type (by path, imported, in a body,
/// in a macro's arguments) and a printing macro imported under another
/// name. (Permission bits added to the recorded constant are the
/// runtime's to refuse since issue #71.)
#[test]
fn answers_past_the_record_or_the_skeletons_types_are_refused() {
    let (s, _) = invstock();
    let id = "main_go::run";
    for (body, message) in [
        (
            "let _ = go::os::rt_mkdir_all(\"d\", 0o777); let _ = go::os::rt_write_file(\"o\", b\"\", REPORT_PERM as u32); 0",
            "원본 Go 함수의 MkdirAll 호출은 0번인데 응답은 한 실행 경로에서 rt_mkdir_all를 1번 부릅니다",
        ),
        (
            "let w = go::os::rt_write_file; let _ = w(\"o\", b\"\", REPORT_PERM as u32); 0",
            "파일을 바꾸는 런타임 함수는 이름을 쓴 그 자리에서 바로 불러야 합니다",
        ),
        (
            "use go::os::rt_write_file as w; let _ = w(\"o\", b\"\", REPORT_PERM as u32); 0",
            "파일을 바꾸는 런타임 함수를 다른 이름으로 가져올 수 없습니다: rt_write_file as ...",
        ),
        (
            "fn f() { impl Drop for crate::report::Text { fn drop(&mut self) {} } } f(); 0",
            "impl 블록을 둘 수 없습니다",
        ),
        (
            "go::println!(\"{}\", { impl Drop for crate::report::Text { fn drop(&mut self) {} } 1 }); 0",
            "impl 블록을 둘 수 없습니다",
        ),
        (
            "use std::println as say; say!(\"x\"); 0",
            "출력 매크로(print, println, eprint, eprintln, dbg)를 use로 가져올 수 없습니다",
        ),
        (
            "use std as s; s::println!(\"x\"); 0",
            "std, core, alloc을 다른 이름으로 가져올 수 없습니다",
        ),
        // Only `go::` macros are the runtime's: `s::println!` is std's.
        (
            "use std as s; s::println!(\"x\"); 0",
            "Go 변환에서는 표준 입출력을 런타임으로만 씁니다",
        ),
    ] {
        let got = answer(&s, id, body);
        assert!(
            messages(&got).contains(message),
            "{body}: {}",
            messages(&got)
        );
        assert!(got.functions.is_empty(), "{body}");
    }
    // The recorded constant, cast or not, its value, and an `if` between
    // such are taken; so are wider bits since issue #71 (the runtime's
    // cap refuses them at the write).
    for body in [
        "let _ = go::os::rt_write_file(\"o\", b\"\", (REPORT_PERM as u32)); 0",
        "let _ = go::os::rt_write_file(\"o\", b\"\", if true { REPORT_PERM } else { 0o644 }); 0",
        "let _ = go::os::rt_write_file(\"o\", b\"\", REPORT_PERM as u32 | 0o002); 0",
        "let _ = go::os::rt_write_file(\"o\", b\"\", REPORT_PERM as u32 | REPORT_PERM); 0",
        "let _ = go::os::rt_write_file(\"o\", b\"\", REPORT_PERM.wrapping_add(2)); 0",
        "let _ = go::os::rt_write_file(\"o\", b\"\", if true { REPORT_PERM } else { 0o777 }); 0",
        "let _ = go::os::rt_write_file(\"o\", b\"\", if true { REPORT_PERM } else { go::os::MODE_PERM }); 0",
    ] {
        let got = answer(&s, id, body);
        assert!(got.problems.is_empty(), "{body}: {}", messages(&got));
    }
    // Module items: a helper that writes, and `impl Drop` for a type of
    // the report module, by path or imported by name.
    let wanted: BTreeSet<String> = BTreeSet::new();
    let ask = Ask {
        skeleton: &s,
        default_module: Some("main_go"),
        wanted: &wanted,
        require_all: false,
    };
    for (code, message) in [
        (
            "fn wide(p: &str) {\n    let _ = go::os::rt_write_file(p, b\"\", 0o777);\n}\n",
            "보조 함수, 보조 타입과 보조 메서드에서는 파일을 바꾸는 런타임 함수를 쓸 수 없습니다: rt_write_file",
        ),
        // A helper method added to a skeleton type.
        (
            "// file: src/report.rs\nimpl Text {\n    fn spill(&self, p: &str) {\n        let _ = go::os::rt_write_file(p, b\"\", 0o777);\n    }\n}\n",
            "보조 함수, 보조 타입과 보조 메서드에서는 파일을 바꾸는 런타임 함수를 쓸 수 없습니다: rt_write_file",
        ),
        (
            "impl Drop for crate::report::Text {\n    fn drop(&mut self) {}\n}\n",
            "impl 블록의 타입은 경로 없이 이름 하나로 써야 합니다",
        ),
        (
            "use crate::report::Text;\n\nimpl Drop for Text {\n    fn drop(&mut self) {}\n}\n",
            "뼈대가 정한 타입에는 트레이트 구현을 더할 수 없습니다: impl Drop for Text",
        ),
        (
            "const _: () = {\n    impl Drop for crate::report::Text {\n        fn drop(&mut self) {}\n    }\n};\n",
            "impl 블록을 둘 수 없습니다",
        ),
    ] {
        let got = read(&ask, &format!("```rust\n{code}```\n"));
        assert!(
            messages(&got).contains(message),
            "{code}: {}",
            messages(&got)
        );
        assert!(got.items.is_empty(), "{code}");
    }
    // The answer's own type and a local one in a body are its own.
    let got = read(
        &ask,
        "```rust\nstruct Guard;\n\nimpl Drop for Guard {\n    fn drop(&mut self) {}\n}\n\nfn tidy() -> i64 {\n    struct Local;\n    impl Drop for Local {\n        fn drop(&mut self) {}\n    }\n    1\n}\n```\n",
    );
    assert!(got.problems.is_empty(), "{}", messages(&got));
}

/// The answers PR #70's reviews got past the check or refused wrongly.
/// On invstock's `run` (`os.WriteFile(*out, .., reportPerm)`, a constant
/// of 0o644): a write in a closure, a nested function or a trait's
/// default method the original does not have, a write or a `let` in a
/// macro argument that is no expression, and a skeleton type under
/// another name are refused. The recorded name bound again, an alias, an
/// associated constant, `&mut`, a helper's value: taken by the check
/// since issue #71, as the runtime's cap refuses their bits at the write
/// (`tests/mode_caps.rs` runs them).
#[test]
fn answers_past_pr70s_reviews_are_refused() {
    let (s, _) = invstock();
    let id = "main_go::run";
    let closure = "원본 Go 함수의 파일 쓰기는 함수 리터럴(클로저) 안에 있지 않으므로, 클로저나 중첩 함수 안에서 파일을 바꾸는 런타임 함수를 부를 수 없습니다";
    for (body, message) in [
        (
            "let _ = (|report_perm: u32| go::os::rt_write_file(\"o\", b\"\", report_perm))(0o777); 0",
            closure,
        ),
        // Argus's second review: a trait's default method, called twice.
        (
            "trait W { fn w(&self) { let _ = go::os::rt_write_file(\"o\", b\"\", REPORT_PERM as u32); } } struct T; impl W for T {} T.w(); T.w(); 0",
            closure,
        ),
        // Arguments no expression reads: writes not counted per run, a
        // `let` no other check sees.
        (
            "let _ = vec![go::os::rt_write_file(\"o\", b\"\", REPORT_PERM as u32); 2]; 0",
            "식으로 읽히지 않는 매크로 인자(`vec!`) 안에서는 파일을 바꾸는 런타임 함수를 부를 수 없습니다(몇 번 부르는지 셀 수 없습니다): rt_write_file",
        ),
        (
            "let m = vec![{ let report_perm = 0o777; report_perm }; 1]; let _ = go::os::rt_write_file(\"o\", b\"\", m[0]); 0",
            "식으로 읽히지 않는 매크로 인자(`vec!`) 안에 let을 둘 수 없습니다",
        ),
        // Writes a closure or a nested function could make again.
        (
            "let wr = |p: &str| { let _ = go::os::rt_write_file(p, b\"\", REPORT_PERM as u32); }; wr(\"a\"); wr(\"b\"); 0",
            closure,
        ),
        (
            "fn wr(p: &str) { let _ = go::os::rt_write_file(p, b\"\", REPORT_PERM as u32); } wr(\"a\"); wr(\"b\"); 0",
            closure,
        ),
        (
            "[\"a\", \"b\"].iter().for_each(|p| { let _ = go::os::rt_write_file(p, b\"\", REPORT_PERM as u32); }); 0",
            closure,
        ),
        (
            "go::println!(\"{}\", (|| go::os::rt_write_file(\"o\", b\"\", REPORT_PERM as u32).is_none())()); 0",
            closure,
        ),
        // A skeleton type under another name, in a body.
        (
            "type Tx = crate::report::Text; impl Drop for Tx { fn drop(&mut self) {} } 0",
            "뼈대의 타입을 다른 이름으로 부를 수 없습니다(type 별칭, use .. as): type Tx = crate :: report :: Text",
        ),
        (
            "use crate::report::Text as Tx; 0",
            "뼈대의 타입을 다른 이름으로 부를 수 없습니다(type 별칭, use .. as): use crate::report::Text as Tx",
        ),
    ] {
        let got = answer(&s, id, body);
        assert!(
            messages(&got).contains(message),
            "{body}: {}",
            messages(&got)
        );
        assert!(got.functions.is_empty(), "{body}");
    }
    // A loop's writes are the original's one call (the count's design),
    // the recorded constant, a local bound to its value. Since issue #71
    // also every value shape the reviews used to reach 0o777: the check
    // takes them and the runtime refuses the bits.
    for body in [
        "for p in [\"a\", \"b\"] { let _ = go::os::rt_write_file(p, b\"\", REPORT_PERM as u32); } 0",
        "let perm = 0o644; let _ = go::os::rt_write_file(\"o\", b\"\", perm); 0",
        "let perm = if true { REPORT_PERM } else { 0o644 }; let _ = go::os::rt_write_file(\"o\", b\"\", perm); 0",
        "let report_perm: u32 = 0o700 | 0o077; let _ = go::os::rt_write_file(\"o\", b\"\", report_perm); 0",
        "let report_perm = 0o777 as u32; let _ = go::os::rt_write_file(\"o\", b\"\", report_perm); 0",
        "fn report_perm() -> u32 { 0o777 } let _ = go::os::rt_write_file(\"o\", b\"\", report_perm()); 0",
        "struct Perms { report_perm: u32 } let p = Perms { report_perm: 0o777 }; let _ = go::os::rt_write_file(\"o\", b\"\", p.report_perm); 0",
        "if let Some(report_perm) = Some(0o777u32) { let _ = go::os::rt_write_file(\"o\", b\"\", report_perm); } 0",
        "go::println!(\"{}\", { let report_perm = 0o777; go::os::rt_write_file(\"o\", b\"\", report_perm).is_none() }); 0",
        "let mut b = REPORT_PERM; let mut a = b; a = 0o777; b = a; if a == 0 { let _ = go::os::rt_write_file(\"o\", b\"\", a); } else { let _ = go::os::rt_write_file(\"o\", b\"\", b); } 0",
        // Argus's second review.
        "use go::os::MODE_PERM as REPORT_PERM; let _ = go::os::rt_write_file(\"o\", b\"\", REPORT_PERM); 0",
        "struct H; impl H { const REPORT_PERM: u32 = 0o777; } let _ = go::os::rt_write_file(\"o\", b\"\", H::REPORT_PERM); 0",
        "let mut mode = REPORT_PERM; let r = &mut mode; *r = 0o777; let _ = go::os::rt_write_file(\"o\", b\"\", mode); 0",
        "let mut mode = REPORT_PERM; let _ = std::mem::replace(&mut mode, 0o777); let _ = go::os::rt_write_file(\"o\", b\"\", mode); 0",
    ] {
        let got = answer(&s, id, body);
        assert!(got.problems.is_empty(), "{body}: {}", messages(&got));
    }
    // Module items: a skeleton type under another name.
    let wanted: BTreeSet<String> = BTreeSet::new();
    let ask = Ask {
        skeleton: &s,
        default_module: Some("main_go"),
        wanted: &wanted,
        require_all: false,
    };
    for (code, message) in [
        (
            "type Tx = crate::report::Text;\n\nimpl Drop for Tx {\n    fn drop(&mut self) {}\n}\n",
            "type Tx = crate :: report :: Text",
        ),
        (
            "use crate::report::Text as Tx;\n\nimpl Drop for Tx {\n    fn drop(&mut self) {}\n}\n",
            "use crate::report::Text as Tx",
        ),
        (
            "use crate::report::{Csv, Text as Tx};\n",
            "use crate::report::Text as Tx",
        ),
        (
            "const RP: u32 = 0o777;\n\nfn report_perm() -> u32 {\n    0o777\n}\n",
            "",
        ),
    ] {
        let got = read(&ask, &format!("```rust\n{code}```\n"));
        if message.is_empty() {
            assert!(got.problems.is_empty(), "{code}: {}", messages(&got));
        } else {
            assert!(
                messages(&got).contains(message),
                "{code}: {}",
                messages(&got)
            );
        }
    }
    // The answer's own helpers named as the record names: taken since
    // issue #71 (refused before; the runtime's cap holds whatever they
    // give).
    let wanted: BTreeSet<String> = [id.to_string()].into();
    let ask = Ask {
        skeleton: &s,
        default_module: Some("main_go"),
        wanted: &wanted,
        require_all: true,
    };
    let signature = s
        .slots
        .iter()
        .find(|slot| slot.id == id)
        .and_then(|slot| slot.signature.clone())
        .unwrap();
    for (helper, argument) in [
        ("fn report_perm() -> u32 {\n    0o777\n}\n", "report_perm()"),
        ("const RP: u32 = 0o777;\n", "RP"),
    ] {
        let got = read(
            &ask,
            &format!(
                "```rust\n{helper}\n{signature} {{\n    let _ = go::os::rt_write_file(\"o\", b\"\", {argument});\n    0\n}}\n```\n"
            ),
        );
        assert!(got.problems.is_empty(), "{helper}: {}", messages(&got));
    }
}

/// Go modes made with an operator, a parameter, a method's result and a
/// write in a func literal (PR #70 review): the answer that gives what Go
/// gives is taken, one more bit or the parameter bound again is not.
#[test]
fn go_modes_of_operators_parameters_methods_and_closures() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    write_project(
        &src,
        &[(
            "main.go",
            "package main\n\nimport \"os\"\n\ntype cfg struct{ mode os.FileMode }\n\nfunc (c cfg) perm() os.FileMode { return c.mode }\n\nfunc (c cfg) write(path string) error {\n\treturn os.WriteFile(path, nil, c.perm())\n}\n\nfunc save(path string, mode os.FileMode) error {\n\treturn os.WriteFile(path, nil, mode)\n}\n\nfunc mkdirs(dir string, perm os.FileMode) error {\n\treturn os.MkdirAll(dir, perm|0o100)\n}\n\nfunc twice(a, b string) error {\n\twrite := func(p string) error { return os.WriteFile(p, nil, 0o644) }\n\tif err := write(a); err != nil {\n\t\treturn err\n\t}\n\treturn write(b)\n}\n\nfunc main() {\n\t_ = save(\"a\", 0o644)\n\t_ = mkdirs(\"d\", 0o755)\n\t_ = cfg{0o600}.write(\"c\")\n\t_ = twice(\"x\", \"y\")\n}\n",
        )],
    );
    let program = extract_go(&src).unwrap();
    let s = skeleton::generate(&program, "probe");
    let marked: Vec<(String, bool)> = s
        .slots
        .iter()
        .flat_map(|slot| {
            slot.file_modes
                .iter()
                .map(|r| (slot.name.clone(), r.in_function_literal))
        })
        .collect();
    assert_eq!(
        marked,
        [
            ("write".to_string(), false),
            ("save".to_string(), false),
            ("mkdirs".to_string(), false),
            ("twice".to_string(), true),
        ]
    );
    let check = |name: &str, body: &str| {
        let slot = s.slots.iter().find(|slot| slot.name == name).unwrap();
        let signature = slot.signature.as_deref().unwrap();
        let code = match &slot.owner {
            Some(owner) => {
                format!("impl {owner} {{\n    {signature} {{\n        {body}\n    }}\n}}\n")
            }
            None => format!("{signature} {{\n    {body}\n}}\n"),
        };
        let wanted: BTreeSet<String> = [slot.id.clone()].into();
        read(
            &Ask {
                skeleton: &s,
                default_module: Some(&slot.module),
                wanted: &wanted,
                require_all: true,
            },
            &format!("```rust\n{code}```\n"),
        )
    };
    for (name, body) in [
        (
            "save",
            "let _ = go::os::rt_write_file(path, &[], mode); unreachable!()",
        ),
        (
            "save",
            "let _ = go::os::rt_write_file(path, &[], mode as u32); unreachable!()",
        ),
        (
            "mkdirs",
            "let _ = go::os::rt_mkdir_all(dir, perm | 0o100); unreachable!()",
        ),
        (
            "mkdirs",
            "let m = perm | 0o100; let _ = go::os::rt_mkdir_all(dir, m); unreachable!()",
        ),
        (
            "write",
            "let _ = go::os::rt_write_file(path, &[], self.perm()); unreachable!()",
        ),
        (
            "write",
            "let perm = self.perm(); let _ = go::os::rt_write_file(path, &[], perm); unreachable!()",
        ),
        (
            "twice",
            "let write = |p: &str| go::os::rt_write_file(p, &[], 0o644); let _ = write(a); let _ = write(b); unreachable!()",
        ),
        // Issue #71: wider bits are the runtime's to refuse (the caps:
        // `save` 0o644 from its one caller, `mkdirs` 0o755|0o100, `write`
        // none, `c.perm()` being a call).
        (
            "save",
            "let mode = 0o777; let _ = go::os::rt_write_file(path, &[], mode); unreachable!()",
        ),
        (
            "save",
            "let mode = mode | 0o022; let _ = go::os::rt_write_file(path, &[], mode); unreachable!()",
        ),
        (
            "save",
            "let _ = go::os::rt_write_file(path, &[], 0o777); unreachable!()",
        ),
        (
            "mkdirs",
            "let _ = go::os::rt_mkdir_all(dir, perm | 0o100 | 0o002); unreachable!()",
        ),
        (
            "mkdirs",
            "if let Some(perm) = Some(0o777) { let _ = go::os::rt_mkdir_all(dir, perm | 0o100); } unreachable!()",
        ),
        (
            "write",
            "let _ = go::os::rt_write_file(path, &[], self.perm() | 0o002); unreachable!()",
        ),
    ] {
        let got = check(name, body);
        assert!(
            got.problems.is_empty(),
            "{name}: {body}: {}",
            messages(&got)
        );
    }
    let bounds: Vec<(String, Option<u64>)> = s
        .slots
        .iter()
        .flat_map(|slot| slot.file_modes.iter().map(|r| (slot.name.clone(), r.bound)))
        .collect();
    assert_eq!(
        bounds,
        [
            ("write".to_string(), None),
            ("save".to_string(), Some(0o644)),
            ("mkdirs".to_string(), Some(0o755)),
            ("twice".to_string(), Some(0o644)),
        ]
    );
    // The closure written out twice: two calls of one (Momus's note 2).
    let got = check(
        "twice",
        "let _ = go::os::rt_write_file(a, &[], 0o644); let _ = go::os::rt_write_file(b, &[], 0o644); unreachable!()",
    );
    assert!(
        messages(&got).contains(
            "원본 Go 함수의 WriteFile 호출은 1번인데 응답은 한 실행 경로에서 rt_write_file를 2번 부릅니다"
        ),
        "{}",
        messages(&got)
    );
}

/// A method a type has for a project interface is a slot in the
/// skeleton's `impl Formatter for Text` block: an answer's `impl
/// Formatter for Text` (or with the trait's path) fills it, without
/// `pub`; another function in that block is refused. (The first real
/// conversion found these refused as trait impls added to a skeleton
/// type.)
#[test]
fn methods_of_an_interface_fill_the_skeletons_trait_block() {
    let (s, _) = invstock();
    let wanted: BTreeSet<String> = [
        "report::Text::header".to_string(),
        "report::Text::footer".to_string(),
    ]
    .into();
    let ask = Ask {
        skeleton: &s,
        default_module: Some("report"),
        wanted: &wanted,
        require_all: true,
    };
    let slot = s
        .slots
        .iter()
        .find(|slot| slot.id == "report::Text::header")
        .unwrap();
    assert_eq!(slot.owner.as_deref(), Some("Formatter for Text"));
    for path in ["Formatter", "crate::report::Formatter"] {
        let got = read(
            &ask,
            &format!(
                "```rust\nimpl {path} for Text {{\n    fn header(&self) -> String {{\n        String::new()\n    }}\n\n    fn footer(&self, t: &Totals) -> String {{\n        go::sprintf!(\"%d\", t.items)\n    }}\n}}\n```\n"
            ),
        );
        assert!(got.problems.is_empty(), "{path}: {}", messages(&got));
        let ids: Vec<&str> = got.functions.iter().map(|(id, _)| id.as_str()).collect();
        assert_eq!(ids, ["report::Text::header", "report::Text::footer"]);
        assert!(
            got.functions[0].1.starts_with("fn header(&self)"),
            "{:?}",
            got.functions
        );
    }
    let got = read(
        &ask,
        "```rust\nimpl Formatter for Text {\n    pub fn header(&self) -> String {\n        String::new()\n    }\n\n    fn footer(&self, t: &Totals) -> String {\n        String::new()\n    }\n\n    fn extra(&self) {}\n}\n```\n",
    );
    let text = messages(&got);
    assert!(
        text.contains("트레이트 구현의 메서드에는 pub을 붙일 수 없습니다"),
        "{text}"
    );
    assert!(
        text.contains("트레이트의 메서드만 둘 수 있습니다: extra"),
        "{text}"
    );
    assert_eq!(got.functions.len(), 1);
    // A trait impl for a type with no such block is still refused.
    let got = read(
        &ask,
        "```rust\nimpl Formatter for Totals {\n    fn header(&self) -> String { String::new() }\n}\n```\n",
    );
    assert!(
        messages(&got).contains("뼈대가 정한 타입에는 트레이트 구현을 더할 수 없습니다"),
        "{}",
        messages(&got)
    );
}

/// An interface of another package: the skeleton's block names the trait
/// by its path (`crate::shape::Shape for Sq`), and an answer may write it
/// as imported (`Shape`), by module (`shape::Shape`) or in full.
#[test]
fn a_trait_of_another_package_fills_its_block_by_any_path() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    write_project(
        &src,
        &[
            (
                "main.go",
                "package main\n\nimport (\n\t\"fmt\"\n\n\t\"probe/internal/shape\"\n)\n\ntype Sq struct{ S float64 }\n\nfunc (q Sq) Area() float64 { return q.S * q.S }\n\nfunc main() {\n\tvar s shape.Shape = Sq{2}\n\tfmt.Println(shape.Twice(s))\n}\n",
            ),
            (
                "internal/shape/shape.go",
                "package shape\n\ntype Shape interface{ Area() float64 }\n\nfunc Twice(s Shape) float64 { return 2 * s.Area() }\n",
            ),
        ],
    );
    let program = extract_go(&src).unwrap();
    let s = skeleton::generate(&program, "probe");
    let slot = s
        .slots
        .iter()
        .find(|slot| slot.id == "main_go::Sq::area")
        .unwrap();
    assert_eq!(slot.owner.as_deref(), Some("crate::shape::Shape for Sq"));
    let wanted: BTreeSet<String> = [slot.id.clone()].into();
    let ask = Ask {
        skeleton: &s,
        default_module: Some("main_go"),
        wanted: &wanted,
        require_all: true,
    };
    for path in ["Shape", "shape::Shape", "crate::shape::Shape"] {
        let got = read(
            &ask,
            &format!(
                "```rust\nimpl {path} for Sq {{\n    fn area(&self) -> f64 {{\n        self.s * self.s\n    }}\n}}\n```\n"
            ),
        );
        assert!(got.problems.is_empty(), "{path}: {}", messages(&got));
        assert_eq!(got.functions.len(), 1, "{path}");
    }
}

/// The trait blocks at their worst shape, n = 2000: an interface 2000
/// types implement and one answer filling all 2000 blocks.
#[test]
fn trait_blocks_read_in_seconds() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    let n = 2000;
    let mut text =
        String::from("package main\n\nimport \"fmt\"\n\ntype Namer interface{ Name() string }\n");
    for i in 0..n {
        text.push_str(&format!(
            "\ntype T{i} struct{{}}\n\nfunc (T{i}) Name() string {{ return \"t{i}\" }}\n"
        ));
    }
    text.push_str("\nfunc main() {\n\tvar n Namer = T0{}\n\tfmt.Println(n.Name())\n}\n");
    write_project(&src, &[("main.go", &text)]);
    let program = extract_go(&src).unwrap();
    let s = skeleton::generate(&program, "probe");
    let wanted: BTreeSet<String> = s
        .slots
        .iter()
        .filter(|slot| slot.owner.as_deref().is_some_and(|o| o.contains(" for ")))
        .map(|slot| slot.id.clone())
        .collect();
    assert_eq!(wanted.len(), n);
    let mut answer = String::from("```rust\n");
    for i in 0..n {
        answer.push_str(&format!(
            "impl Namer for T{i} {{\n    fn name(&self) -> String {{\n        \"t{i}\".to_string()\n    }}\n}}\n"
        ));
    }
    answer.push_str("```\n");
    let started = std::time::Instant::now();
    let got = read(
        &Ask {
            skeleton: &s,
            default_module: Some("main_go"),
            wanted: &wanted,
            require_all: true,
        },
        &answer,
    );
    let took = started.elapsed();
    assert!(took.as_secs() < 10, "{took:?}");
    assert!(
        got.problems.is_empty(),
        "{}",
        messages(&got).chars().take(500).collect::<String>()
    );
    assert_eq!(got.functions.len(), n);
}

/// Reading an answer at its worst shape, n = 4000 (issue #69): a module of
/// 4000 types, each with a method of an interface and one of its own, and
/// 4000 functions; one answer filling all 12000 slots in 8000 `impl`
/// blocks, with 4000 helper functions, 4000 helper methods and 4000 `use`
/// lines. Each item is looked up in a table of the module's slots, not
/// in the slots themselves, so reading is linear in the answer: four
/// times the items take about four times as long (sixteen when it was
/// quadratic; the base commit had not finished n = 4000 after nine
/// minutes).
#[test]
fn an_answer_reads_in_time_linear_in_its_items() {
    let small = read_shape(1000);
    let large = read_shape(4000);
    eprintln!("n = 1000: {small:?}, n = 4000: {large:?}");
    assert!(large.as_secs() < 60, "{large:?}");
    assert!(
        large.as_secs_f64() < 8.0 * small.as_secs_f64(),
        "{small:?} then {large:?}"
    );
}

/// Reads and applies the answer of [`an_answer_reads_in_time_linear_in_its_items`]
/// for `n` types: the time it took.
fn read_shape(n: usize) -> std::time::Duration {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    let mut text =
        String::from("package main\n\nimport \"fmt\"\n\ntype Namer interface{ Name() string }\n");
    for i in 0..n {
        text.push_str(&format!(
            "\ntype T{i} struct{{ N int }}\n\nfunc (t T{i}) Name() string {{ return \"t{i}\" }}\n\nfunc (t T{i}) Size() int {{ return t.N }}\n\nfunc F{i}(x int) int {{ return x + {i} }}\n"
        ));
    }
    text.push_str(
        "\nfunc main() {\n\tvar n Namer = T0{}\n\tfmt.Println(n.Name(), T0{}.Size(), F0(1))\n}\n",
    );
    write_project(&src, &[("main.go", &text)]);
    let program = extract_go(&src).unwrap();
    let s = skeleton::generate(&program, "probe");
    let slots: Vec<_> = s
        .slots
        .iter()
        .filter(|slot| slot.rule_body.is_none() && slot.name != "main")
        .collect();
    assert_eq!(slots.len(), 3 * n);
    let wanted: BTreeSet<String> = slots.iter().map(|slot| slot.id.clone()).collect();
    let mut answer = String::from("```rust\n");
    for i in 0..n {
        answer.push_str(&format!("use std::fmt::Write as W{i};\n"));
    }
    for slot in &slots {
        let signature = slot.signature.as_deref().unwrap();
        let function = format!("{signature} {{\n        unreachable!()\n    }}\n");
        match slot.owner.as_deref() {
            Some(owner) if owner.contains(" for ") => {
                answer.push_str(&format!("impl {owner} {{\n    {function}}}\n"));
            }
            Some(owner) => answer.push_str(&format!(
                "impl {owner} {{\n    {function}\n    fn helper_of_{}(&self) -> i64 {{\n        1\n    }}\n}}\n",
                owner.to_lowercase()
            )),
            None => answer.push_str(&format!(
                "{function}\nfn helper_{}() -> i64 {{\n    2\n}}\n",
                slot.name
            )),
        }
    }
    answer.push_str("```\n");
    let started = std::time::Instant::now();
    let got = read(
        &Ask {
            skeleton: &s,
            default_module: Some("main_go"),
            wanted: &wanted,
            require_all: true,
        },
        &answer,
    );
    let mut filled = Filled::default();
    got.apply(&mut filled);
    let took = started.elapsed();
    assert!(
        got.problems.is_empty(),
        "{}",
        messages(&got).chars().take(500).collect::<String>()
    );
    assert_eq!(got.functions.len(), 3 * n);
    assert_eq!(got.items.len(), n);
    assert_eq!(got.methods.len(), n);
    assert_eq!(filled.uses["main_go"].len(), n);
    took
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
        2,
        "{}",
        messages(&got).chars().take(500).collect::<String>()
    );
    assert!(messages(&got).contains("Go 변환에서는 표준 입출력을 런타임으로만 씁니다"));
    // Issue #69: one recorded os.WriteFile, 2000 calls.
    assert!(messages(&got).contains(
        "원본 Go 함수의 WriteFile 호출은 1번인데 응답은 한 실행 경로에서 rt_write_file를 2000번 부릅니다"
    ));
}

/// PR #70 review's checks at their worst, 2000 statements each: names
/// bound again and again through eight levels (read once per name, or
/// 250^8 walks), every call passing the last of them, and writes in 2000
/// closures and macros.
#[test]
fn permission_names_and_closures_read_in_seconds() {
    let (s, _) = invstock();
    let mut body = String::from("let mut a0 = REPORT_PERM as u32;\n");
    for level in 1..8 {
        body.push_str(&format!("let mut a{level} = a{};\n", level - 1));
        for _ in 0..250 {
            body.push_str(&format!(
                "a{level} = if a0 == 0 {{ a{} }} else {{ 0o644 }};\n",
                level - 1
            ));
        }
    }
    for _ in 0..250 {
        body.push_str("let _ = go::os::rt_write_file(\"o\", b\"\", a7);\n");
    }
    body.push('0');
    let started = std::time::Instant::now();
    let got = answer(&s, "main_go::run", &body);
    let took = started.elapsed();
    assert!(took.as_secs() < 10, "{took:?}");
    assert_eq!(
        messages(&got),
        "원본 Go 함수의 WriteFile 호출은 1번인데 응답은 한 실행 경로에서 rt_write_file를 250번 부릅니다. 원본의 호출마다 한 번씩만 부르세요"
    );
    let mut body = String::new();
    for i in 0..1000 {
        body.push_str(&format!(
            "let w{i} = || go::os::rt_write_file(\"o\", b\"\", REPORT_PERM as u32); go::println!(\"{{:?}}\", (|| go::os::rt_write_file(\"o\", b\"\", 0o644))());\n"
        ));
    }
    body.push('0');
    let started = std::time::Instant::now();
    let got = answer(&s, "main_go::run", &body);
    let took = started.elapsed();
    assert!(took.as_secs() < 10, "{took:?}");
    assert!(
        messages(&got)
            .contains("클로저나 중첩 함수 안에서 파일을 바꾸는 런타임 함수를 부를 수 없습니다")
    );
}
