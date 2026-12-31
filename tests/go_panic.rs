//! Issue #313: how a program that stops with a panic ends. The original is
//! recorded with Go 1.27.5 and a hand-written answer on the runtime is
//! compared case by case: the deferred calls run, stderr says `panic: ..`
//! and the exit code is 2, where Rust alone says `thread 'main' panicked`
//! and ends with 101.
//!
//! `GOTRACEBACK=none` leaves out Go's goroutine trace, which names the
//! original's own source lines, so those cases compare stderr too.
//!
//! Needs Go (CI has it).

mod common;

use std::fs;
use std::path::{Path, PathBuf};

use common::{Run, parse_report, rustport, shared_target, stderr_text, stdout_text, write};
use serde_json::Value;

const GO_MAIN: &str = r#"package main

import (
	"bufio"
	"errors"
	"fmt"
	"os"
	"strings"
)

type node struct {
	v    int
	next *node
}

type broken struct{ code int }

func (b broken) Error() string { return fmt.Sprintf("broken %d", b.code) }

func init() {
	if os.Args[1] == "init" {
		panic("in init")
	}
}

func deferred() {
	defer fmt.Println("deferred 1")
	defer fmt.Println("deferred 2")
	panic("after the deferred calls")
}

func second() { panic("second\nline") }

func main() {
	fmt.Println("start")
	xs, s := []int{1, 2, 3}, "abc"
	z := len(os.Args) - 2
	switch os.Args[1] {
	case "text":
		panic("boom")
	case "lines":
		panic("one\ntwo\n")
	case "empty":
		panic("")
	case "sprintf":
		panic(fmt.Sprintf("bad %d %q", 7, "x"))
	case "error":
		panic(fmt.Errorf("outer: %w", errors.New("inner")))
	case "own-error":
		panic(broken{4})
	case "index":
		fmt.Println(xs[z+5])
	case "index-negative":
		fmt.Println(xs[z-1])
	case "byte":
		fmt.Println(s[z+3])
	case "slice-end":
		fmt.Println(xs[:z+5])
	case "slice-end-negative":
		fmt.Println(xs[:z-1])
	case "slice-start":
		fmt.Println(xs[z+4:])
	case "slice-start-negative":
		fmt.Println(xs[z-1:])
	case "slice-order":
		fmt.Println(xs[z+3 : z+1])
	case "text-end":
		fmt.Println(s[:z+5])
	case "text-start":
		fmt.Println(s[z+4:])
	case "text-order":
		fmt.Println(s[z+3 : z+1])
	case "divide":
		fmt.Println(5 / z)
	case "remainder":
		fmt.Println(5 % z)
	case "nil":
		n := &node{v: 1}
		fmt.Println(n.next.v)
	case "repeat":
		fmt.Println(strings.Repeat("x", z-1))
	case "defer":
		deferred()
	case "defer-panics":
		defer second()
		panic("first")
	case "defer-exits":
		defer os.Exit(3)
		panic("not said")
	case "unflushed":
		w := bufio.NewWriter(os.Stdout)
		fmt.Fprintln(w, "held")
		panic("the writer keeps it")
	case "flushed":
		w := bufio.NewWriter(os.Stdout)
		defer w.Flush()
		fmt.Fprintln(w, "held")
		panic("the writer is flushed")
	case "trace":
		panic("with a trace")
	}
	fmt.Println("end")
}
"#;

/// Deferred calls are values that make the call when they are dropped, as
/// the prompt's rule for `defer` allows. The cases of `FAULTS` stop as only
/// a fault of the conversion can.
const RUST_MAIN: &str = r#"use crate::go;
use go::io::Writer as _;
use std::cell::RefCell;

struct Node {
    v: i64,
    next: Option<Box<Node>>,
}

struct Defer<F: FnMut()>(F);

impl<F: FnMut()> Drop for Defer<F> {
    fn drop(&mut self) {
        (self.0)();
    }
}

pub fn init() {
    if go::os::args()[1] == "init" {
        panic!("in init");
    }
}

fn deferred() {
    let _first = Defer(|| {
        go::println!("deferred 1");
    });
    let _second = Defer(|| {
        go::println!("deferred 2");
    });
    panic!("after the deferred calls");
}

fn second() {
    panic!("second\nline");
}

pub fn main() {
    go::println!("start");
    let args = go::os::args();
    let (xs, s) = (vec![1i64, 2, 3], String::from("abc"));
    let z = args.len() as i64 - 2;
    match args[1].as_str() {
        "text" => panic!("boom"),
        "lines" => panic!("one\ntwo\n"),
        "empty" => panic!(""),
        "sprintf" => panic!("{}", go::sprintf!("bad %d %q", 7i64, "x")),
        "error" => panic!("{}", go::errorf!("outer: %w", go::errors::new("inner")).error()),
        "own-error" => panic!("{}", go::sprintf!("broken %d", 4i64)),
        "index" => {
            go::println!(xs[(z + 5) as usize]);
        }
        "index-negative" => {
            go::println!(xs[(z - 1) as usize]);
        }
        "byte" => {
            go::println!(s.as_bytes()[(z + 3) as usize]);
        }
        "slice-end" => {
            go::println!(xs[..(z + 5) as usize].to_vec());
        }
        "slice-end-negative" => {
            go::println!(xs[..(z - 1) as usize].to_vec());
        }
        "slice-start" => {
            go::println!(xs[(z + 4) as usize..].to_vec());
        }
        "slice-start-negative" => {
            go::println!(xs[(z - 1) as usize..].to_vec());
        }
        "slice-order" => {
            go::println!(xs[(z + 3) as usize..(z + 1) as usize].to_vec());
        }
        "text-end" => {
            go::println!(s[..(z + 5) as usize].to_string());
        }
        "text-start" => {
            go::println!(s[(z + 4) as usize..].to_string());
        }
        "text-order" => {
            go::println!(s[(z + 3) as usize..(z + 1) as usize].to_string());
        }
        "divide" => {
            go::println!(5i64.wrapping_div(z));
        }
        "remainder" => {
            go::println!(5i64.wrapping_rem(z));
        }
        "nil" => {
            let n = Node { v: 1, next: None };
            go::println!(n.next.as_ref().unwrap().v);
        }
        "repeat" => {
            go::println!(go::strings::repeat("x", z - 1));
        }
        "defer" => deferred(),
        "defer-panics" => {
            let _second = Defer(second);
            panic!("first");
        }
        "defer-exits" => {
            let _exit = Defer(|| go::os::exit(3));
            panic!("not said");
        }
        "unflushed" => {
            let mut w = go::bufio::new_writer(go::os::stdout());
            go::fprintln!(&mut w, "held");
            panic!("the writer keeps it");
        }
        "flushed" => {
            let w = RefCell::new(go::bufio::new_writer(go::os::stdout()));
            let _flush = Defer(|| {
                let _ = w.borrow_mut().flush();
            });
            go::fprintln!(&mut *w.borrow_mut(), "held");
            panic!("the writer is flushed");
        }
        "trace" => panic!("with a trace"),
        "fault-cell" => {
            let cell = RefCell::new(1i64);
            let _held = cell.borrow_mut();
            go::println!(*cell.borrow());
        }
        "fault-cut" => {
            go::println!("가"[..(z + 1) as usize].to_string());
        }
        "fault-todo" => todo!(),
        _ => {}
    }
    go::println!("end");
}
"#;

/// (case, what Go 1.27.5 wrote to stdout, the text after `panic: ` on
/// stderr, whether stderr is compared)
const CASES: [(&str, &str, &str, bool); 28] = [
    ("init", "", "in init", true),
    ("text", "start\n", "boom", true),
    ("lines", "start\n", "one\n\ttwo\n\t", true),
    ("empty", "start\n", "", true),
    ("sprintf", "start\n", "bad 7 \"x\"", true),
    ("error", "start\n", "outer: inner", true),
    ("own-error", "start\n", "broken 4", true),
    (
        "index",
        "start\n",
        "runtime error: index out of range [5] with length 3",
        true,
    ),
    (
        "index-negative",
        "start\n",
        "runtime error: index out of range [-1]",
        true,
    ),
    (
        "byte",
        "start\n",
        "runtime error: index out of range [3] with length 3",
        true,
    ),
    (
        "slice-end",
        "start\n",
        "runtime error: slice bounds out of range [:5] with capacity 3",
        true,
    ),
    (
        "slice-end-negative",
        "start\n",
        "runtime error: slice bounds out of range [:-1]",
        true,
    ),
    (
        "slice-start",
        "start\n",
        "runtime error: slice bounds out of range [4:3]",
        true,
    ),
    (
        "slice-start-negative",
        "start\n",
        "runtime error: slice bounds out of range [-1:]",
        true,
    ),
    (
        "slice-order",
        "start\n",
        "runtime error: slice bounds out of range [3:1]",
        true,
    ),
    (
        "text-end",
        "start\n",
        "runtime error: slice bounds out of range [:5] with length 3",
        true,
    ),
    (
        "text-start",
        "start\n",
        "runtime error: slice bounds out of range [4:3]",
        true,
    ),
    (
        "text-order",
        "start\n",
        "runtime error: slice bounds out of range [3:1]",
        true,
    ),
    (
        "divide",
        "start\n",
        "runtime error: integer divide by zero",
        true,
    ),
    (
        "remainder",
        "start\n",
        "runtime error: integer divide by zero",
        true,
    ),
    // Go's next line has addresses of the original.
    (
        "nil",
        "start\n",
        "runtime error: invalid memory address or nil pointer dereference",
        false,
    ),
    ("repeat", "start\n", "strings: negative Repeat count", true),
    (
        "defer",
        "start\ndeferred 2\ndeferred 1\n",
        "after the deferred calls",
        true,
    ),
    (
        "defer-panics",
        "start\n",
        "first\n\tpanic: second\n\tline",
        true,
    ),
    ("unflushed", "start\n", "the writer keeps it", true),
    ("flushed", "start\nheld\n", "the writer is flushed", true),
    // Without GOTRACEBACK: the trace names the original's lines.
    ("trace", "start\n", "with a trace", false),
    ("trace-0", "start\n", "with a trace", true),
];

/// Cases where Go goes on and only the answer stops.
const FAULTS: [&str; 3] = ["fault-cell", "fault-cut", "fault-todo"];

fn sample(root: &Path) -> PathBuf {
    let sample = root.join("panics");
    write(
        &sample.join("sample.toml"),
        "name = \"panics\"\nlang = \"go\"\ndescription = \"test sample\"\n\n[original]\nbuild = [\"go\", \"-C\", \"{src}\", \"build\", \"-trimpath\", \"-o\", \"{bin}\", \".\"]\nrun = [\"{bin}\"]\n\n[rust]\nbin = \"panics\"\n",
    );
    write(&sample.join("src/go.mod"), "module panics\n\ngo 1.27\n");
    write(&sample.join("src/main.go"), GO_MAIN);
    let case = |name: &str, rest: &str| {
        let arg = name.trim_end_matches("-0");
        write(
            &sample.join("cases").join(name).join("case.toml"),
            &format!("args = [\"{arg}\"]\n{rest}"),
        );
    };
    for (name, _, _, exact) in CASES {
        case(
            name,
            match name {
                "trace-0" => "env = { GOTRACEBACK = \"0\" }\n",
                _ if exact => "env = { GOTRACEBACK = \"none\" }\n",
                _ => "stderr = \"ignore\"\n",
            },
        );
    }
    case("defer-exits", "");
    case("no-panic", "");
    for name in FAULTS {
        case(name, "");
    }
    sample
}

fn expected(sample: &Path, case: &str, file: &str) -> String {
    fs::read_to_string(sample.join("cases").join(case).join("expected").join(file)).unwrap()
}

#[test]
fn a_panic_ends_the_program_as_in_go() {
    let tmp = tempfile::tempdir().unwrap();
    let sample = sample(tmp.path());
    let input = rustport::convert::read_input(&sample, None).unwrap();
    assert!(
        input.program.unsupported.is_empty(),
        "{:?}",
        input.program.unsupported
    );
    let out = rustport().arg("record").arg(&sample).output().unwrap();
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}{}",
        stdout_text(&out),
        stderr_text(&out)
    );

    // What Go 1.27.5 did, as recorded.
    for (case, stdout, said, exact) in CASES {
        assert_eq!(expected(&sample, case, "exit_code"), "2\n", "{case}");
        assert_eq!(expected(&sample, case, "stdout"), stdout, "{case}");
        let stderr = expected(&sample, case, "stderr");
        let panic = format!("panic: {said}\n");
        if exact {
            assert_eq!(stderr, panic, "{case}");
        } else {
            assert!(stderr.starts_with(&panic), "{case}: {stderr}");
            assert!(stderr.contains("\n\ngoroutine 1 [running]:\n"), "{stderr}");
        }
    }
    assert_eq!(expected(&sample, "defer-exits", "exit_code"), "3\n");
    assert_eq!(expected(&sample, "defer-exits", "stderr"), "");

    let skeleton = rustport::skeleton::generate(&input.program, &input.package);
    let rendered = skeleton.render(&rustport::skeleton::Filled::default());
    let krate = tmp.path().join("panics-rs");
    for (path, text) in &rendered.files {
        write(&krate.join(path), text);
    }
    write(&krate.join("src/main_go.rs"), RUST_MAIN);
    let target = shared_target("go-panic");
    let json = rustport()
        .arg("compare")
        .arg(&sample)
        .arg("--rust")
        .arg(&krate)
        .arg("--json")
        .arg("--target-dir")
        .arg(&target)
        .output()
        .unwrap();
    let report = parse_report(&json);
    let cases = report["cases"]
        .as_array()
        .unwrap_or_else(|| panic!("{}", stderr_text(&json)));
    assert_eq!(cases.len(), CASES.len() + FAULTS.len() + 2);
    let differ: Vec<String> = cases
        .iter()
        .filter(|case| case["mismatches"] != Value::Array(Vec::new()))
        .map(|case| format!("{}: {}", case["name"], case["mismatches"]))
        .collect();
    assert_eq!(differ.len(), FAULTS.len(), "{}", differ.join("\n"));
    let answer = |case: &str| {
        Run::new(target.join("release/panics"))
            .arg(case)
            .output()
            .unwrap()
    };
    // Only the conversion's own faults, which no Go program has: they keep
    // Rust's text and exit code, so none passes for a panic of the original.
    for (case, name) in differ.iter().zip(FAULTS) {
        assert!(case.starts_with(&format!("\"{name}\": ")), "{case}");
        let run = answer(name);
        assert_eq!(run.status.code(), Some(101), "{name}");
        let stderr = stderr_text(&run);
        assert!(stderr.contains(" panicked at src/main_go.rs:"), "{stderr}");
    }

    // With a trace: Go's first lines, then the place in the converted code.
    let line = RUST_MAIN
        .lines()
        .position(|line| line.contains("\"trace\" =>"))
        .unwrap()
        + 1;
    let run = answer("trace");
    assert_eq!(run.status.code(), Some(2));
    assert_eq!(
        stderr_text(&run),
        format!("panic: with a trace\n\ngoroutine 1 [running]:\n\tsrc/main_go.rs:{line}:20\n")
    );
}
