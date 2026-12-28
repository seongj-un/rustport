//! The Go skeleton rules (stage 4 decision 4) on the invstock sample and
//! on small programs: what the rules write and what they leave to the
//! model. The `cargo check` of the sample's skeleton runs in CI
//! (`convert --skeleton-only`).

mod common;

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use rustport::frontend_go::extract_go;
use rustport::skeleton;

fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn rendered(src: &Path) -> (skeleton::Skeleton, skeleton::Rendered) {
    let program = extract_go(src).unwrap();
    let skeleton = skeleton::generate(&program, "probe");
    let rendered = skeleton.render_alone();
    (skeleton, rendered)
}

fn signature<'a>(s: &'a skeleton::Skeleton, id: &str) -> &'a str {
    let slot = s
        .slots
        .iter()
        .find(|slot| slot.id == id)
        .unwrap_or_else(|| panic!("no slot {id}"));
    slot.signature
        .as_deref()
        .unwrap_or_else(|| panic!("{id} has no signature: {:?}", slot.unmapped))
}

#[test]
fn the_sample_skeleton_has_rule_types_and_signatures() {
    let (s, r) = rendered(&repo().join("samples/go/invstock/src"));
    assert!(s.is_go());
    let ids: Vec<&str> = s.slots.iter().map(|slot| slot.id.as_str()).collect();
    assert_eq!(ids.len(), 24, "{ids:?}");
    // Every slot has a signature from the rules.
    for slot in &s.slots {
        assert!(slot.signature.is_some(), "{}: {:?}", slot.id, slot.unmapped);
    }
    // The package-level flag is computed before `main` (issue #55).
    assert_eq!(
        signature(&s, "main_go::init_value_of_version"),
        "pub fn init_value_of_version() -> go::Ptr<bool>"
    );
    assert!(
        r.files["src/main.rs"].contains("    main_go::version();\n    main_go::main();\n"),
        "{}",
        r.files["src/main.rs"]
    );
    assert_eq!(
        signature(&s, "stock::parse_line"),
        "pub fn parse_line(mut text: &str) -> Result<Movement, go::Error>"
    );
    assert_eq!(
        signature(&s, "stock::Op::string"),
        "pub fn string(&self) -> String"
    );
    assert_eq!(
        signature(&s, "stock::LineError::unwrap"),
        "pub fn unwrap(&self) -> Option<go::Error>"
    );
    // `var ErrX = errors.New(...)` is the runtime's sentinel, by the rules.
    let sentinel = s
        .slots
        .iter()
        .find(|slot| slot.id == "stock::err_insufficient")
        .unwrap();
    assert_eq!(
        sentinel.rule_body.as_deref(),
        Some(
            "{\n    go::errors::sentinel(\"invstock/internal/stock.ErrInsufficient\", \"insufficient stock\")\n}"
        )
    );

    let stock = &r.files["src/stock.rs"];
    for want in [
        "pub struct Op(pub i64);",
        "pub const IN: Op = Op(0);",
        "pub struct Movement {\n    pub op: Op,\n    pub item: String,\n    pub qty: i64,\n    pub price: f64,\n}",
        "go::V::stringer(\"stock.Op\", Op::string(self), go::v(&self.0))",
        "(\"items\", go::Value::plain(&self.items))",
        "impl go::errors::ErrorValue for LineError {",
        "\"*stock.LineError\".into()",
    ] {
        assert!(
            stock.contains(want),
            "src/stock.rs lacks {want:?}:\n{stock}"
        );
    }
    let main = &r.files["src/main.rs"];
    assert!(
        main.contains("mod go;\nmod main_go;\nmod report;\nmod stock;\n"),
        "{main}"
    );
    assert!(
        main.contains("    main_go::main();\n    go::os::exit(0);\n"),
        "{main}"
    );
    for (path, _) in skeleton::RUNTIME_GO {
        assert!(r.files.contains_key(*path), "{path}");
    }
    assert!(!r.files.contains_key("src/thrown.rs"));
}

fn write_project(dir: &Path, files: &[(&str, &str)]) {
    fs::create_dir_all(dir).unwrap();
    fs::write(dir.join("go.mod"), "module probe\n\ngo 1.27\n").unwrap();
    for (name, text) in files {
        let path = dir.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
}

#[test]
fn interfaces_pointers_and_init_follow_the_rules() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    write_project(
        &src,
        &[(
            "main.go",
            r#"package main

import "fmt"

type Shape interface {
	Area() float64
	Scale(f float64)
}

type Sq struct{ side float64 }

func (s Sq) Area() float64 { return s.side * s.side }

func (s *Sq) Scale(f float64) { s.side *= f }

type Key struct{ a int }

var seen map[Key]int

var count = 3

func total(shapes []Shape) float64 {
	t := 0.0
	for _, s := range shapes {
		t += s.Area()
	}
	return t
}

func grow(s Shape) { s.Scale(2) }

func find(p *Sq) bool { return p == nil }

func fresh() *Sq { return &Sq{side: 1} }

func init() { count++ }

func main() {
	fmt.Println(total([]Shape{&Sq{2}}), seen, find(nil), fresh())
	grow(&Sq{1})
}
"#,
        )],
    );
    let (s, r) = rendered(&src);
    let main_go = &r.files["src/main_go.rs"];
    // A method with a pointer receiver in an implementing type takes
    // `&mut self` in the trait; the others `&self`.
    assert!(
        main_go.contains(
            "pub trait Shape {\n    fn area(&self) -> f64;\n    fn scale(&mut self, f: f64);\n}"
        ),
        "{main_go}"
    );
    assert_eq!(
        signature(&s, "main_go::Sq::area"),
        "fn area(&self) -> f64",
        "methods of the trait are in its block"
    );
    assert!(s.slots.iter().any(
        |slot| slot.id == "main_go::Sq::scale" && slot.owner.as_deref() == Some("Shape for Sq")
    ),);
    assert_eq!(
        signature(&s, "main_go::total"),
        "pub fn total(mut shapes: &[Box<dyn Shape>]) -> f64"
    );
    assert_eq!(
        signature(&s, "main_go::grow"),
        "pub fn grow(mut s: &mut dyn Shape)"
    );
    assert_eq!(signature(&s, "main_go::fresh"), "pub fn fresh() -> Sq");
    // Compared with nil, a pointer is the model's (`Option`).
    let find = s
        .slots
        .iter()
        .find(|slot| slot.id == "main_go::find")
        .unwrap();
    assert!(find.signature.is_none());
    assert!(
        find.unmapped.as_deref().unwrap().contains("nil"),
        "{find:?}"
    );
    // A map with a struct key is the model's; a changed package variable
    // too.
    let seen = s
        .slots
        .iter()
        .find(|slot| slot.id == "main_go::seen")
        .unwrap();
    assert!(seen.signature.is_none(), "{seen:?}");
    let count = s
        .slots
        .iter()
        .find(|slot| slot.id == "main_go::count")
        .unwrap();
    assert!(count.signature.is_none(), "{count:?}");
    let main = &r.files["src/main.rs"];
    assert!(
        main.contains("    main_go::init();\n    main_go::main();\n    go::os::exit(0);\n"),
        "{main}"
    );
}

/// A package variable whose initial value writes files (a function value
/// calling `os.WriteFile`) gives its slot the writes and modes, as a
/// function's slot has them (issue #55): the answer check lets the
/// `rt_write_file` call through and compares the mode.
#[test]
fn package_variables_that_write_files_carry_the_writes() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    write_project(
        &src,
        &[(
            "main.go",
            r#"package main

import "os"

var save = func(p string, b []byte) error {
	return os.WriteFile(p, b, 0o600)
}

var name = "out.txt"

func main() {
	_ = save(name, []byte("x"))
}
"#,
        )],
    );
    let (s, _) = rendered(&src);
    let slot = |id: &str| {
        s.slots
            .iter()
            .find(|slot| slot.id == id)
            .unwrap_or_else(|| panic!("no slot {id}"))
    };
    let save = slot("main_go::save");
    assert!(save.writes_files, "{save:?}");
    assert_eq!(save.file_modes.len(), 1, "{save:?}");
    assert_eq!(save.file_modes[0].call, "os.WriteFile");
    let mode = save.file_modes[0].mode.as_ref().expect("a literal mode");
    assert!(
        format!("{mode:?}").contains("384") || format!("{mode:?}").contains("0o600"),
        "{mode:?}"
    );
    let main = slot("main_go::main");
    assert!(!main.writes_files, "{main:?}");
}

/// Hermes' decision on issue #55: a package variable whose initial value
/// calls a function but whose type the rules cannot write (a function
/// value, an interface) is outside v1, not a note: it would not be
/// computed before `main`. One with a type the rules write is not listed.
#[test]
fn package_variables_with_calls_and_no_rule_type_are_outside_v1() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    write_project(
        &src,
        &[(
            "main.go",
            "package main\n\nimport (\n\t\"flag\"\n\t\"fmt\"\n)\n\nvar verbose = flag.Bool(\"v\", false, \"v\")\n\nvar handler = pick()\n\nfunc pick() func() string {\n\treturn func() string { return \"x\" }\n}\n\nfunc main() {\n\tflag.Parse()\n\tfmt.Println(handler(), *verbose)\n}\n",
        )],
    );
    let program = extract_go(&src).unwrap();
    let listed: Vec<String> = program
        .unsupported
        .iter()
        .filter(|u| {
            u.construct
                .starts_with(skeleton::UNCOMPUTED_PACKAGE_VARIABLE)
        })
        .map(|u| format!("{}:{} {}", u.file, u.line, u.construct))
        .collect();
    assert_eq!(listed.len(), 1, "{listed:?}");
    assert!(
        listed[0].starts_with(
            "main.go:10 package variable computed before main whose type the rules cannot write (handler: "
        ),
        "{listed:?}"
    );
}

/// Issue #55: a package variable whose initial value calls a function is
/// a cell the rules write, computed in Go's initialization order before
/// `init` and `main`; the model writes only its value. One the code
/// changes stops the conversion.
#[test]
fn package_variables_with_calls_are_computed_before_main() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    write_project(
        &src,
        &[(
            "main.go",
            r#"package main

import (
	"flag"
	"fmt"
)

var b = flag.Bool("b", false, "b")

var a = flag.String("a", count(), "a")

var limit = len("abc")

func count() string { return "x" }

func init() {}

func main() {
	flag.Parse()
	fmt.Println(*a, *b, limit)
}
"#,
        )],
    );
    let (s, r) = rendered(&src);
    let main = &r.files["src/main.rs"];
    assert!(
        main.contains(
            "    main_go::b();\n    main_go::a();\n    main_go::init();\n    main_go::main();\n"
        ),
        "{main}"
    );
    assert_eq!(
        signature(&s, "main_go::init_value_of_a"),
        "pub fn init_value_of_a() -> go::Ptr<String>"
    );
    let module = &r.files["src/main_go.rs"];
    assert!(
        module.contains("pub fn a() -> go::Ptr<String> {"),
        "{module}"
    );
    // No call (a constant value): no cell, as before.
    assert!(!module.contains("LIMIT_CELL"), "{module}");

    write_project(
        &src,
        &[(
            "main.go",
            "package main\n\nimport \"flag\"\n\nvar b = flag.Bool(\"b\", false, \"b\")\n\nvar x, y = two()\n\nvar m = map[string]int{}\n\nvar v, ok = m[\"k\"]\n\nfunc two() (int, int) { return 1, 2 }\n\nfunc main() {\n\tb = nil\n\t_ = x + y\n\t_, _ = v, ok\n}\n",
        )],
    );
    let program = extract_go(&src).unwrap();
    let constructs: Vec<&str> = program
        .unsupported
        .iter()
        .map(|u| u.construct.as_str())
        .collect();
    // Issue #64: one the code changes is computed before main as well, as
    // a state (`changed_variables_with_initial_values_are_states_filled_before_main`).
    assert_eq!(
        constructs,
        [
            "package variables set together by one call",
            "package variables set together by one expression"
        ]
    );
}

/// Issue #60: a pointer kept in a cell (`flag.Bool`) that the code only
/// writes through (`*verbose = true`) stays a cell: the cell holds a
/// shared `go::Ptr`, so every read sees the write, as in Go. Assigning the
/// variable itself makes it a state `main.rs` fills first (issue #64).
#[test]
fn pointer_cells_written_through_stay_cells() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    let text = "package main\n\nimport (\n\t\"flag\"\n\t\"fmt\"\n)\n\nvar verbose = flag.Bool(\"v\", false, \"v\")\n\nfunc main() {\n\tflag.Parse()\n\t*verbose = true\n\tfmt.Println(*verbose)\n}\n";
    write_project(&src, &[("main.go", text)]);
    let program = extract_go(&src).unwrap();
    assert!(program.unsupported.is_empty(), "{:?}", program.unsupported);
    let (_, r) = rendered(&src);
    assert!(r.files["src/main_go.rs"].contains("VERBOSE_CELL"));
    let rebound = text.replace("*verbose = true", "verbose = new(bool)");
    write_project(&src, &[("main.go", &rebound)]);
    let program = extract_go(&src).unwrap();
    assert!(program.unsupported.is_empty(), "{:?}", program.unsupported);
    let (_, r) = rendered(&src);
    assert!(
        r.files["src/main_go.rs"]
            .contains("pub static VERBOSE_STATE: std::cell::RefCell<go::Ptr<bool>>"),
        "{}",
        r.files["src/main_go.rs"]
    );
    assert!(
        r.files["src/main.rs"]
            .contains("    main_go::VERBOSE_STATE.with(|_| ());\n    main_go::main();\n"),
        "{}",
        r.files["src/main.rs"]
    );
}

/// What `go run .` prints in `dir` (stdout, then stderr), with the Go on
/// PATH and no toolchain download.
fn go_run(dir: &Path) -> (String, String) {
    go_run_with(dir, &[])
}

/// `go run . <args>` in `dir`, as [`go_run`].
fn go_run_with(dir: &Path, args: &[&str]) -> (String, String) {
    let go = rustport::frontend_go::find_go().unwrap_or_else(|e| panic!("{e}"));
    let out = common::Run::new(&go.program)
        .args(["run", "."])
        .args(args)
        .current_dir(dir)
        .env("GOTOOLCHAIN", "local")
        .output()
        .expect("go runs");
    assert!(out.status.success(), "{}", common::stderr_text(&out));
    (common::stdout_text(&out), common::stderr_text(&out))
}

/// Issue #60: packages initialize in Go's order (the Go 1.21 spec): of the
/// packages sorted by import path, standard ones included, the first one
/// whose imports are all initialized goes next. `y` imports nothing and
/// goes first; `x` waits for `z` and `os`. The order `src/main.rs` calls
/// the packages' `init` in is the one Go 1.27.5 printed.
#[test]
fn package_inits_follow_the_go_initialization_order() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    write_project(
        &src,
        &[
            ("go.mod", "module example.com/m\n\ngo 1.27\n"),
            (
                "main.go",
                "package main\n\nimport (\n\t\"example.com/m/x\"\n\t\"example.com/m/y\"\n)\n\nfunc init() { println(\"main\") }\n\nfunc main() {\n\tx.F()\n\ty.F()\n}\n",
            ),
            (
                "x/x.go",
                "package x\n\nimport (\n\t\"os\"\n\n\t\"example.com/m/z\"\n)\n\nfunc init() {\n\tprintln(\"x\")\n\t_ = os.Args\n\tz.F()\n}\n\nfunc F() {}\n",
            ),
            (
                "y/y.go",
                "package y\n\nfunc init() { println(\"y\") }\n\nfunc F() {}\n",
            ),
            (
                "z/z.go",
                "package z\n\nfunc init() { println(\"z\") }\n\nfunc F() {}\n",
            ),
        ],
    );
    let (go_order, ours) = init_orders(&src);
    assert_eq!(go_order, ["y", "z", "x", "main"], "Go 1.27.5");
    assert_eq!(ours, go_order);
}

/// The package names in the order `go run` printed them from their
/// `init`, and in the order `src/main.rs` calls their `init`.
fn init_orders(src: &Path) -> (Vec<String>, Vec<String>) {
    let (_, printed) = go_run(src);
    let go_order: Vec<String> = printed.lines().map(str::to_string).collect();
    let (_, r) = rendered(src);
    let ours = r.files["src/main.rs"]
        .lines()
        .filter(|l| l.contains("::init()"))
        .map(|l| {
            let module = l.trim().split("::").next().unwrap();
            module.strip_suffix("_go").unwrap_or(module).to_string()
        })
        .collect();
    (go_order, ours)
}

/// Issue #60: Go 1.27.5 orders only the packages that have something to
/// initialize (an init with a body, a variable not written as static
/// data, or an import that has), so a package with nothing to do holds
/// back none of its importers: `x` importing only `unicode/utf8`, or a
/// project package `z` of plain literals, goes before `y`, where the
/// spec's words would put `y` first. With a map variable `z` has code to
/// run and `y` goes first. Where that depends on whether the compiler
/// writes `var n = calc()` as static data, the conversion stops.
#[test]
fn packages_with_nothing_to_initialize_hold_back_no_importer() {
    let main_go = "package main\n\nimport (\n\t\"example.com/m/x\"\n\t\"example.com/m/y\"\n)\n\nfunc main() {\n\tx.F()\n\ty.F()\n}\n";
    let y_go = "package y\n\nfunc init() { println(\"y\") }\n\nfunc F() {}\n";
    let x_z = "package x\n\nimport \"example.com/m/z\"\n\nfunc init() {\n\tprintln(\"x\")\n\tz.F()\n}\n\nfunc F() {}\n";
    let x_utf8 = "package x\n\nimport \"unicode/utf8\"\n\nfunc init() {\n\tprintln(\"x\")\n\t_ = utf8.RuneLen(1)\n}\n\nfunc F() {}\n";
    let plain_z = "package z\n\ntype pair struct{ a, b int }\n\nvar t = [2]pair{{1, 2}, {3, 4}}\n\nvar s = []string{\"a\", \"b\"}\n\nfunc F() { _, _ = t, s }\n";
    let map_z = "package z\n\nvar m = map[string]int{\"a\": 1}\n\nfunc F() { _ = m }\n";
    let call_z =
        "package z\n\nvar n = calc()\n\nfunc calc() int { return 3 }\n\nfunc F() { _ = n }\n";
    type Case<'a> = (&'a str, &'a [(&'a str, &'a str)], [&'a str; 2]);
    let cases: [Case; 3] = [
        ("utf8", &[("x/x.go", x_utf8)], ["x", "y"]),
        ("plain", &[("x/x.go", x_z), ("z/z.go", plain_z)], ["x", "y"]),
        ("map", &[("x/x.go", x_z), ("z/z.go", map_z)], ["y", "x"]),
    ];
    for (name, files, expected) in cases {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("src");
        let mut all = vec![
            ("go.mod", "module example.com/m\n\ngo 1.27\n"),
            ("main.go", main_go),
            ("y/y.go", y_go),
        ];
        all.extend_from_slice(files);
        write_project(&src, &all);
        let (go_order, ours) = init_orders(&src);
        assert_eq!(go_order, expected, "{name}: Go 1.27.5");
        assert_eq!(ours, go_order, "{name}");
    }

    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    write_project(
        &src,
        &[
            ("go.mod", "module example.com/m\n\ngo 1.27\n"),
            ("main.go", main_go),
            ("y/y.go", y_go),
            ("x/x.go", x_z),
            ("z/z.go", call_z),
        ],
    );
    let program = extract_go(&src).unwrap();
    let stopped: Vec<&str> = program
        .unsupported
        .iter()
        .filter(|u| {
            u.construct
                == "package initialization order that depends on which variables the Go compiler initializes without code"
        })
        .map(|u| u.file.as_str())
        .collect();
    assert_eq!(stopped, ["x/x.go", "y/y.go"], "{:?}", program.unsupported);
}

/// Issue #60: an initial value with no call that reads a package variable
/// the code changes (`limit = base * 2`, and `twice` through `limit`) is a
/// cell computed before `main`, like one with a call: Go prints 20 after
/// `base = 1`, where a value computed at first use would be 2. A value
/// that reads nothing stays as it was. A changed variable whose initial
/// value reads another changed one is a state `main.rs` fills first (issue
/// #64; it stopped before).
#[test]
fn initial_values_reading_changed_variables_are_computed_before_main() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    write_project(
        &src,
        &[(
            "main.go",
            "package main\n\nimport \"fmt\"\n\nvar base = 10\n\nvar limit = base * 2\n\nvar twice = limit + 0\n\nvar plain = 3 * 4\n\nfunc main() {\n\tbase = 1\n\tfmt.Println(limit, twice, plain, base)\n}\n",
        )],
    );
    assert_eq!(go_run(&src).0, "20 20 12 1\n", "Go 1.27.5");
    let program = extract_go(&src).unwrap();
    // (name, before main): `base` is a constant the code changes, a state
    // filled at its first use.
    let before: Vec<(&str, bool)> = program.modules[0]
        .items
        .iter()
        .filter_map(|i| match i {
            rustport::ir::Item::Const(c) => Some((c.name.as_str(), c.before_main())),
            _ => None,
        })
        .collect();
    assert_eq!(
        before,
        [
            ("base", false),
            ("limit", true),
            ("twice", true),
            ("plain", false)
        ]
    );
    let (_, r) = rendered(&src);
    let main = &r.files["src/main.rs"];
    assert!(
        main.contains("    main_go::limit();\n    main_go::twice();\n    main_go::main();\n"),
        "{main}"
    );
    let module = &r.files["src/main_go.rs"];
    assert!(
        module.contains("LIMIT_CELL") && module.contains("TWICE_CELL"),
        "{module}"
    );
    assert!(!module.contains("PLAIN_CELL"), "{module}");

    write_project(
        &src,
        &[(
            "main.go",
            "package main\n\nimport \"fmt\"\n\nvar a = 1\n\nvar b = a * 10\n\nfunc main() {\n\ta = 2\n\tb += a\n\tfmt.Println(a, b)\n}\n",
        )],
    );
    assert_eq!(go_run(&src).0, "2 12\n", "Go 1.27.5");
    let program = extract_go(&src).unwrap();
    assert!(program.unsupported.is_empty(), "{:?}", program.unsupported);
    let (s, r) = rendered(&src);
    assert!(
        r.files["src/main.rs"]
            .contains("    main_go::B_STATE.with(|_| ());\n    main_go::main();\n"),
        "{}",
        r.files["src/main.rs"]
    );
    assert!(
        r.files["src/main_go.rs"].contains(
            "pub static B_STATE: std::cell::RefCell<i64> = std::cell::RefCell::new(b());"
        ),
        "{}",
        r.files["src/main_go.rs"]
    );
    assert_eq!(signature(&s, "main_go::b"), "pub fn b() -> i64");

    // A function value read from a changed variable: computed before main
    // too, but the rules cannot write its type, so it stops.
    write_project(
        &src,
        &[(
            "main.go",
            "package main\n\nimport \"fmt\"\n\nvar greet = func() string { return \"hi\" }\n\nvar current = greet\n\nfunc main() {\n\tgreet = func() string { return \"yo\" }\n\tfmt.Println(current(), greet())\n}\n",
        )],
    );
    assert_eq!(go_run(&src).0, "hi yo\n", "Go 1.27.5");
    let program = extract_go(&src).unwrap();
    let uncomputed: Vec<u32> = program
        .unsupported
        .iter()
        .filter(|u| {
            u.construct.starts_with(
                "package variable computed before main whose type the rules cannot write",
            )
        })
        .map(|u| u.line)
        .collect();
    assert_eq!(uncomputed, [7], "{:?}", program.unsupported);
}

/// (name, mutated, plain, before main) of each package variable in `file`.
fn var_kinds<'a>(
    program: &'a rustport::ir::Program,
    file: &str,
) -> Vec<(&'a str, bool, bool, bool)> {
    program
        .modules
        .iter()
        .filter(|m| m.file == file)
        .flat_map(|m| &m.items)
        .filter_map(|i| match i {
            rustport::ir::Item::Const(c) if c.variable => {
                Some((c.name.as_str(), c.mutated, c.plain, c.before_main()))
            }
            _ => None,
        })
        .collect()
}

/// Issue #64 (Momus, PR #63 review): another package changing a variable
/// through its package name (`conf.Base = 1`) changes it, in each of the
/// five ways: assignment, `++`, a slice element, a map entry, and lending
/// its address to a function that writes through it (bound to a local, an
/// address stops: `addresses_kept_beyond_a_call_stop`). None of them is a
/// Rust `const` or read afresh any more.
#[test]
fn variables_another_package_changes_are_changed() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    write_project(
        &src,
        &[
            ("go.mod", "module example.com/m\n\ngo 1.27\n"),
            (
                "conf/conf.go",
                "package conf\n\nvar Base = 10\n\nvar Count = 0\n\nvar Items = []int{1, 2}\n\nvar Table = map[string]int{\"a\": 1}\n\nvar Ptr = 5\n\nvar Kept = 7\n",
            ),
            (
                "main.go",
                "package main\n\nimport (\n\t\"fmt\"\n\n\t\"example.com/m/conf\"\n)\n\nfunc set(p *int) { *p = 6 }\n\nfunc main() {\n\tconf.Base = 1\n\tconf.Count++\n\tconf.Items[0] = 9\n\tconf.Table[\"b\"] = 2\n\tset(&conf.Ptr)\n\tfmt.Println(conf.Base, conf.Count, conf.Items, conf.Table, conf.Ptr, conf.Kept)\n}\n",
            ),
        ],
    );
    assert_eq!(go_run(&src).0, "1 1 [9 2] map[a:1 b:2] 6 7\n", "Go 1.27.5");
    let program = extract_go(&src).unwrap();
    assert!(program.unsupported.is_empty(), "{:?}", program.unsupported);
    assert_eq!(
        var_kinds(&program, "conf/conf.go"),
        [
            ("Base", true, true, false),
            ("Count", true, true, false),
            ("Items", true, false, true),
            ("Table", true, false, true),
            ("Ptr", true, true, false),
            ("Kept", false, true, false),
        ]
    );
    let (_, r) = rendered(&src);
    let conf = r
        .files
        .iter()
        .find(|(path, _)| path.contains("conf"))
        .map(|(_, code)| code.as_str())
        .unwrap();
    assert!(!conf.contains("pub const BASE"), "{conf}");
    assert!(conf.contains("pub const KEPT: i64 = 7;"), "{conf}");
    let main = &r.files["src/main.rs"];
    assert!(
        main.contains("ITEMS_STATE.with(|_| ());\n")
            && main.contains("TABLE_STATE.with(|_| ());\n"),
        "{main}"
    );
}

/// Issue #64 (Momus, PR #63 review): an initial value that reads through a
/// pointer standard code changes (`flag.Parse` sets `*maxItems`) is
/// computed before `main`, as Go does: with `-n 50 -name bob` Go prints
/// `50 80 hi anon`, where a value computed at first use would be 40 and
/// `hi bob`. Only a value that is the same whenever it is computed (a
/// constant, a struct of numbers) is computed where it is read; a slice no
/// code changes is a cell too, since a standard function given it may
/// change its elements.
#[test]
fn values_read_through_standard_pointers_are_computed_before_main() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    write_project(
        &src,
        &[(
            "main.go",
            r#"package main

import (
	"flag"
	"fmt"
)

type point struct{ x, y int }

var maxItems = flag.Int("n", 100, "max")

var warnAt = *maxItems * 8 / 10

var name = flag.String("name", "anon", "name")

var greeting = "hi " + *name

var limit = 3 * 4

var origin = point{1, 2}

var sizes = []int{1, 2}

var show = func() string { return *name }

var counted = count()

func count() int { return 3 }

func main() {
	flag.Parse()
	fmt.Println(*maxItems, warnAt, greeting, limit, origin.x, sizes[1], show(), counted)
}
"#,
        )],
    );
    // `show` reads `*name` when it is called, after `flag.Parse`, in Go as
    // in Rust: the body of a function literal is not part of the value.
    assert_eq!(
        go_run_with(&src, &["-n", "50", "-name", "bob"]).0,
        "50 80 hi anon 12 1 2 bob 3\n",
        "Go 1.27.5"
    );
    let program = extract_go(&src).unwrap();
    assert!(program.unsupported.is_empty(), "{:?}", program.unsupported);
    assert_eq!(
        var_kinds(&program, "main.go"),
        [
            ("maxItems", false, false, true),
            ("warnAt", false, false, true),
            ("name", false, false, true),
            ("greeting", false, false, true),
            ("limit", false, true, false),
            ("origin", false, true, false),
            ("sizes", false, false, true),
            ("show", false, true, false),
            ("counted", false, false, true),
        ]
    );
    let (_, r) = rendered(&src);
    let main = &r.files["src/main.rs"];
    assert!(
        main.contains(
            "    main_go::max_items();\n    main_go::warn_at();\n    main_go::name();\n    main_go::greeting();\n    main_go::sizes();\n    main_go::counted();\n    main_go::main();\n"
        ),
        "{main}"
    );
}

/// The stop for an address of a package variable that may outlive its use.
const ADDRESS_KEPT: &str = "address of a package variable kept beyond the call that borrows it";

/// The stop for an initial value sharing a slice or map with a variable
/// the code changes.
const SHARES_CHANGED: &str = "package variable whose initial value shares a slice or map with a package variable the code changes";

/// (file, line, construct) of the stops about storage two variables share.
fn sharing_stops(program: &rustport::ir::Program) -> Vec<(&str, u32, &str)> {
    let mut stops: Vec<(&str, u32, &str)> = program
        .unsupported
        .iter()
        .filter(|u| u.construct == ADDRESS_KEPT || u.construct == SHARES_CHANGED)
        .map(|u| (u.file.as_str(), u.line, u.construct.as_str()))
        .collect();
    stops.sort();
    stops
}

/// Review of PR #66 (Momus, required 1): the skeleton keeps every package
/// variable in a cell or state of its own and a `go::Ptr` holds its own
/// value, so an initial value that points into another variable (`&x`,
/// `&cfg.Port`, `arr[:]`, a pointer method bound to `ctr`) cannot keep the
/// alias: Go prints `5 5` where the conversion would print `10 5`. Those
/// stop. So does a copy of a slice another variable holds when the code
/// changes either one (`alias`); unchanged (`reader`), both read the same
/// either way. `&config{..}` makes a new value and stays.
#[test]
fn initial_values_sharing_another_variable_stop() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    write_project(
        &src,
        &[(
            "main.go",
            r#"package main

import "fmt"

type config struct{ Port int }

func start() int { return 10 }

var x = start()

var p = &x

var y = 10

var q = &y

var cfg = config{Port: 8080}

var port = &cfg.Port

var arr = [3]int{1, 2, 3}

var view = arr[:]

var base = []int{1, 2}

var alias = base

var kept = []int{4, 5}

var reader = kept

type counter struct{ n int }

func (c *counter) Inc() { c.n++ }

var ctr counter

var tick = ctr.Inc

var fresh = &config{Port: 1}

func main() {
	*p = 5
	*q = 8
	*port = 9090
	view[0] = 9
	alias[0] = 7
	tick()
	fmt.Println(x, *p, y, *q, cfg.Port, *port, arr, view, base, alias, kept[0], reader[1], ctr.n, fresh.Port)
}
"#,
        )],
    );
    assert_eq!(
        go_run(&src).0,
        "5 5 8 8 9090 9090 [9 2 3] [9 2 3] [7 2] [7 2] 4 5 1 1\n",
        "Go 1.27.5"
    );
    let program = extract_go(&src).unwrap();
    assert_eq!(
        sharing_stops(&program),
        [
            ("main.go", 11, ADDRESS_KEPT),
            ("main.go", 15, ADDRESS_KEPT),
            ("main.go", 19, ADDRESS_KEPT),
            ("main.go", 23, ADDRESS_KEPT),
            ("main.go", 27, SHARES_CHANGED),
            ("main.go", 39, ADDRESS_KEPT),
        ],
        "{:?}",
        program.unsupported
    );
}

/// Review of PR #66, round 2 (Momus, required 1): an address of a package
/// variable made in a function body and handed on (returned by `addr`,
/// assigned by `init`, an array slice returned by `all`) breaks the alias
/// as one in an initial value does: Go prints `5 5`, the conversion would
/// print `10 5`. So every address of a package variable, or of a part of
/// one, stops unless it is only lent for a call (`checkAddresses`): bound
/// to a local, put in a composite literal, kept by a project function or
/// method, captured by a returned closure, lent around a cycle of calls to
/// a function that keeps it (`ping` and `pong`),
/// given to a function value or an interface method, a method value, a
/// parameter's method value or reslice returned (`bind`, `rest`), appended
/// as an element, or converted to another slice type.
#[test]
fn addresses_kept_beyond_a_call_stop() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    write_project(
        &src,
        &[
            (
                "main.go",
                r#"package main

import "fmt"

type Config struct{ Port int }

func start() int { return 10 }

var x = start()

var p = addr()

func addr() *int { return &x }

func load() Config { return Config{Port: 80} }

var active = load()

var current *Config

func init() { current = &active }

var arr = [3]int{1, 2, 3}

var view = all()

func all() []int { return arr[:] }

func main() {
	*p = 5
	current.Port = 8080
	view[0] = 9
	fmt.Println(x, *p, active.Port, current.Port, arr, view)
	kept()
	handed()
	more()
}
"#,
            ),
            (
                "more.go",
                r#"package main

import "fmt"

func bind(c *counter) func() { return c.Inc }

var ctr2 counter

func rest(s []int) []int { return s[1:] }

var nums2 = [3]int{1, 2, 3}

var ptrs []*int

var x2 = 1

type ints []int

var arr3 = [2]int{1, 2}

func more() {
	g := bind(&ctr2)
	g()
	r := rest(nums2[:])
	r[0] = 9
	ptrs = append(ptrs, &x2)
	*ptrs[0] = 5
	view2 := ints(arr3[:])
	view2[1] = 7
	fmt.Println(ctr2.n, nums2, x2, arr3)
}
"#,
            ),
            (
                "kept.go",
                r#"package main

import "fmt"

type item struct{ n int }

var items = []item{{1}, {2}}

type window struct{ cells []int }

var grid [4]int

var saved *int

func keep(q *int) { saved = q }

var y = 1

type reg struct{ n int }

var regs []*reg

func (r *reg) add() { regs = append(regs, r) }

var rg reg

func later(q *int) func() int { return func() int { return *q } }

var z = 2

func kept() {
	it := &items[0]
	it.n = 3
	win := window{cells: grid[:]}
	win.cells[1] = 6
	keep(&y)
	*saved = 7
	rg.add()
	regs[0].n = 8
	f := later(&z)
	z = 9
	fmt.Println(items[0].n, grid, y, rg.n, f())
}
"#,
            ),
            (
                "handed.go",
                r#"package main

import "fmt"

var held *int

func ping(q *int, n int) {
	if n > 0 {
		pong(q, n-1)
	} else {
		*q += 10
	}
}

func pong(q *int, n int) {
	if n > 0 {
		ping(q, n-1)
	} else {
		held = q
	}
}

var w = 0

func bump(q *int) { *q++ }

var v = 0

type setter interface{ set(q *int) }

type impl struct{}

func (impl) set(q *int) { *q = 4 }

var u = 0

type counter struct{ n int }

func (c *counter) Inc() { c.n++ }

var ctr counter

func handed() {
	ping(&w, 2)
	use := bump
	use(&v)
	var s setter = impl{}
	s.set(&u)
	h := ctr.Inc
	h()
	fmt.Println(w, v, u, ctr.n)
}
"#,
            ),
        ],
    );
    assert_eq!(
        go_run(&src).0,
        "5 5 8080 8080 [9 2 3] [9 2 3]\n3 [0 6 0 0] 7 8 9\n10 1 4 1\n1 [1 9 3] 5 [1 7]\n",
        "Go 1.27.5"
    );
    let program = extract_go(&src).unwrap();
    assert_eq!(
        sharing_stops(&program),
        [
            ("handed.go", 44, ADDRESS_KEPT),
            ("handed.go", 46, ADDRESS_KEPT),
            ("handed.go", 48, ADDRESS_KEPT),
            ("handed.go", 49, ADDRESS_KEPT),
            ("kept.go", 32, ADDRESS_KEPT),
            ("kept.go", 34, ADDRESS_KEPT),
            ("kept.go", 36, ADDRESS_KEPT),
            ("kept.go", 38, ADDRESS_KEPT),
            ("kept.go", 40, ADDRESS_KEPT),
            ("main.go", 13, ADDRESS_KEPT),
            ("main.go", 21, ADDRESS_KEPT),
            ("main.go", 27, ADDRESS_KEPT),
            ("more.go", 22, ADDRESS_KEPT),
            ("more.go", 24, ADDRESS_KEPT),
            ("more.go", 26, ADDRESS_KEPT),
            ("more.go", 28, ADDRESS_KEPT),
        ],
        "{:?}",
        program.unsupported
    );
}

/// Review of PR #66, round 2: an address only lent for a call converts,
/// as a Rust borrow of the variable's state. A project function that reads
/// through it (`sum(&items)`, Momus note 3), passes it on to one that
/// writes a field (`fill` to `set`), sorts through it in a closure given
/// to `sort.Slice`, reslices it into itself (`s = s[1:]`), or passes it
/// back to itself or around a cycle of calls that keep nothing (`fillN`,
/// `even` and `odd`, issue #67: judged as a fixed point); a method
/// called on the variable (`ctr.Twice` calls `c.Inc`); a standard function
/// that keeps nothing (`utf8.EncodeRune`, `fmt.Println`, `copy`, a
/// conversion to a string). `flag.StringVar` keeps the address it is given
/// and writes the flag there in `flag.Parse` (Go prints `y 3` for `-name=y
/// -n=3`); the runtime's `string_var` takes a `go::Ptr`, which cannot
/// point into the variable's state, so it stops.
#[test]
fn addresses_lent_for_a_call_convert() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    write_project(
        &src,
        &[(
            "main.go",
            r#"package main

import (
	"fmt"
	"sort"
	"strings"
	"unicode/utf8"
)

var items = [3]int{1, 2, 3}

var total = sum(&items)

func sum(q *[3]int) int {
	t := 0
	for _, v := range q {
		t += v
	}
	return t
}

type counter struct{ n int }

func (c *counter) Inc() { c.n++ }

func (c *counter) Twice() {
	c.Inc()
	c.Inc()
}

var ctr counter

type config struct{ Port int }

func (c config) describe() string { return fmt.Sprint("port ", c.Port) }

var cfg = config{Port: 80}

func fill(c *config) { set(c) }

func set(c *config) {
	if c != nil {
		c.Port = 8080
	}
}

var buf [4]byte

var nums = [4]int{3, 1, 4, 2}

func order(s []int) {
	sort.Slice(s, func(i, j int) bool { return s[i] > s[j] })
}

var buf2 [3]byte

func fillAll(s []byte) {
	for len(s) > 0 {
		s[0] = 'z'
		s = s[1:]
	}
}

var sb strings.Builder

var arr2 [2]int

var text = [3]byte{'a', 'b', 'c'}

type tally struct{ Count int }

var tl tally

func fillN(c *tally, n int) {
	if n > 0 {
		c.Count++
		fillN(c, n-1)
	}
}

func even(c *tally, n int) {
	if n > 0 {
		c.Count++
		odd(c, n-1)
	}
}

func odd(c *tally, n int) {
	if n > 0 {
		even(c, n-1)
	}
}

func main() {
	fillN(&tl, 3)
	even(&tl, 4)
	fmt.Println(tl.Count)
	ctr.Inc()
	ctr.Twice()
	n := utf8.EncodeRune(buf[:], 'é')
	fill(&cfg)
	fmt.Println(&cfg, cfg.describe())
	order(nums[:])
	fillAll(buf2[:])
	sb.WriteString("hi")
	copy(arr2[:], []int{7})
	fmt.Println(total, ctr.n, n, buf, nums, string(buf2[:]), sb.String(), arr2, len(arr2[:]), string(text[:2]))
}
"#,
        )],
    );
    assert_eq!(
        go_run(&src).0,
        "5\n&{8080} port 8080\n6 3 2 [195 169 0 0] [4 3 2 1] zzz hi [7 0] 2 ab\n",
        "Go 1.27.5"
    );
    let program = extract_go(&src).unwrap();
    assert!(program.unsupported.is_empty(), "{:?}", program.unsupported);

    write_project(
        &src,
        &[(
            "main.go",
            r#"package main

import (
	"flag"
	"fmt"
)

var name = "anon"

type options struct{ Count int }

var opts = &options{}

func main() {
	flag.StringVar(&name, "name", "anon", "who")
	flag.IntVar(&opts.Count, "n", 1, "how many")
	flag.Parse()
	fmt.Println(name, opts.Count)
}
"#,
        )],
    );
    assert_eq!(
        go_run_with(&src, &["-name=y", "-n=3"]).0,
        "y 3\n",
        "Go 1.27.5"
    );
    let program = extract_go(&src).unwrap();
    assert_eq!(
        sharing_stops(&program),
        [("main.go", 16, ADDRESS_KEPT)],
        "{:?}",
        program.unsupported
    );
}

/// Issue #67 (PR #66 review round 3, Momus recommended 1): a package
/// variable whose address only goes to `flag.StringVar`, `IntVar`,
/// `Int64Var`, `BoolVar` or `Float64Var` as the destination is kept in the runtime's
/// shared `go::Ptr`, which `go::flag::string_var` and the rest write, so
/// `flag.Parse` sets what the code reads, as in Go. Its initial value is a
/// cell computed once; with none the rules write Go's zero value. One
/// whose address also goes elsewhere (`bump(&level)`) still stops at its
/// flag call, and so does a field (`&opts.Count`).
#[test]
fn flag_destinations_are_shared_pointers() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    write_project(
        &src,
        &[(
            "main.go",
            r#"package main

import (
	"flag"
	"fmt"
)

var name string

var count = 1

var verbose bool

var ratio = half()

var level = 2

var seed int64

func half() float64 { return 0.5 }

func bump(p *int) { *p++ }

func init() {
	flag.StringVar(&name, "name", "anon", "who")
	flag.IntVar(&count, "n", 3, "how many")
	flag.BoolVar(&verbose, "v", false, "talk")
	flag.Float64Var(&ratio, "r", 0.25, "ratio")
	flag.IntVar(&level, "l", 1, "level")
	flag.Int64Var(&seed, "seed", 9, "seed")
}

func main() {
	flag.Parse()
	bump(&level)
	count++
	fmt.Println(name, count, verbose, ratio, level, seed)
}
"#,
        )],
    );
    assert_eq!(
        go_run_with(&src, &[]).0,
        "anon 4 false 0.25 2 9\n",
        "Go 1.27.5"
    );
    assert_eq!(
        go_run_with(
            &src,
            &["-name=y", "-n=7", "-v", "-r=1.5", "-l=4", "-seed=3"]
        )
        .0,
        "y 8 true 1.5 5 3\n",
        "Go 1.27.5"
    );
    let program = extract_go(&src).unwrap();
    assert_eq!(
        sharing_stops(&program),
        [("main.go", 29, ADDRESS_KEPT)],
        "{:?}",
        program.unsupported
    );
    let targets: Vec<(&str, bool, bool, bool)> = program
        .modules
        .iter()
        .flat_map(|m| &m.items)
        .filter_map(|i| match i {
            rustport::ir::Item::Const(c) if c.variable => {
                Some((c.name.as_str(), c.flag_target, c.mutated, c.plain))
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        targets,
        [
            ("name", true, false, false),
            ("count", true, false, false),
            ("verbose", true, false, false),
            ("ratio", true, false, false),
            ("level", false, true, true),
            ("seed", true, false, false),
        ]
    );
    let (skeleton, r) = rendered(&src);
    let module = &r.files["src/main_go.rs"];
    for (rust, ty) in [
        ("name", "String"),
        ("count", "i64"),
        ("verbose", "bool"),
        ("ratio", "f64"),
        ("seed", "i64"),
    ] {
        assert!(
            module.contains(&format!("pub fn {rust}() -> go::Ptr<{ty}> {{")),
            "{module}"
        );
        assert!(
            signature(&skeleton, &format!("main_go::init_value_of_{rust}"))
                .contains(&format!("-> go::Ptr<{ty}>")),
            "{rust}"
        );
    }
    // No initial value (Go's zero value) or a literal one: written by the
    // rules. A call is the model's.
    let body = |name: &str| {
        skeleton
            .slots
            .iter()
            .find(|s| s.name == name)
            .unwrap_or_else(|| panic!("no slot {name}"))
            .rule_body
            .clone()
    };
    assert_eq!(
        body("init_value_of_name").as_deref(),
        Some("{\n    go::Ptr::new(Default::default())\n}")
    );
    assert_eq!(
        body("init_value_of_count").as_deref(),
        Some("{\n    go::Ptr::new(1)\n}")
    );
    assert_eq!(body("init_value_of_ratio"), None);
    // Computed before main in Go's order, before init.
    let main = &r.files["src/main.rs"];
    assert!(
        main.contains("main_go::count();\n    main_go::ratio();\n"),
        "{main}"
    );
}

/// Review of PR #66, round 2 (Momus recommended 1, Argus note 1): a
/// standard function writes into a slice or map only where the runtime
/// takes it as `&mut` (sorting, `utf8.EncodeRune`, a file's `Read`), so
/// handing one to `strings.Join` or `fmt.Println` changes nothing: a
/// variable sharing it with another converts (`tags`, `cfg`, `commands`).
/// `sort.Ints(nums)` writes, so `sorted`, which shares `nums`, stops; so
/// does `shown`, since a conversion to another slice type (`byLen(words)`
/// given to `sort.Sort`) shares it. A conversion to a string copies
/// (`string(raw)`), so `copied` converts.
#[test]
fn slices_only_read_by_standard_functions_are_unchanged() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    write_project(
        &src,
        &[(
            "main.go",
            r#"package main

import (
	"fmt"
	"sort"
	"strings"
)

var defaultTags = []string{"x", "y"}

var tags = defaultTags

type Config struct {
	Name  string
	Paths []string
}

var defaultPaths = []string{"/etc", "/usr"}

var cfg = Config{Name: "app", Paths: defaultPaths}

var aliases = map[string]string{"ls": "list"}

var commands = map[string]map[string]string{"main": aliases}

var nums = []int{3, 1, 2}

var sorted = nums

type byLen []string

func (b byLen) Len() int { return len(b) }

func (b byLen) Less(i, j int) bool { return len(b[i]) < len(b[j]) }

func (b byLen) Swap(i, j int) { b[i], b[j] = b[j], b[i] }

var words = []string{"ccc", "a", "bb"}

var shown = words

var raw = []byte("hi")

var copied = raw

func main() {
	fmt.Println(strings.Join(tags, ","), len(defaultTags))
	fmt.Println(cfg.Name, strings.Join(cfg.Paths, ":"))
	fmt.Println(commands["main"]["ls"], aliases)
	sort.Ints(nums)
	fmt.Println(sorted)
	sort.Sort(byLen(words))
	fmt.Println(shown, string(raw), copied)
}
"#,
        )],
    );
    assert_eq!(
        go_run(&src).0,
        "x,y 2\napp /etc:/usr\nlist map[ls:list]\n[1 2 3]\n[a bb ccc] hi [104 105]\n",
        "Go 1.27.5"
    );
    let program = extract_go(&src).unwrap();
    assert_eq!(
        sharing_stops(&program),
        [
            ("main.go", 28, SHARES_CHANGED),
            ("main.go", 40, SHARES_CHANGED)
        ],
        "{:?}",
        program.unsupported
    );
    let changed: Vec<(&str, bool)> = var_kinds(&program, "main.go")
        .into_iter()
        .map(|(name, mutated, _, _)| (name, mutated))
        .collect();
    assert_eq!(
        changed,
        [
            ("defaultTags", false),
            ("tags", false),
            ("defaultPaths", false),
            ("cfg", false),
            ("aliases", false),
            ("commands", false),
            ("nums", true),
            ("sorted", false),
            ("words", true),
            ("shown", false),
            ("raw", false),
            ("copied", false),
        ]
    );
}

/// Review of PR #66 (Momus, recommended 1 and 2): slicing an array takes
/// its address, so the array a slice given to `utf8.EncodeRune` writes
/// into is changed (a slice that is returned or put in a struct stops:
/// `addresses_kept_beyond_a_call_stop`); `for idx, last = range items`
/// assigns both; a slice or map given to a standard function that writes
/// into it (`utf8.EncodeRune`), a function value or an interface method is
/// changed. Each of those variables is a state, none a Rust `const` read
/// afresh.
#[test]
fn array_slices_range_assignments_and_unknown_callees_change_variables() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    write_project(
        &src,
        &[(
            "main.go",
            r#"package main

import (
	"fmt"
	"unicode/utf8"
)

var buf [4]byte

var idx = -1

var last = "none"

var items = []string{"a", "b"}

var data = make([]byte, 2)

var table = map[string]int{}

var data2 = make([]byte, 1)

var data3 = make([]byte, 2)

type filler interface{ fill(b []byte) }

type upper struct{}

func (upper) fill(b []byte) { b[0] = 'U' }

func encode(b []byte) { utf8.EncodeRune(b, 'x') }

func fill(m map[string]int) { m["k"] = 1 }

func main() {
	var fl filler = upper{}
	fl.fill(data2)
	encode(data3)
	n := utf8.EncodeRune(buf[:], 'é')
	for idx, last = range items {
	}
	utf8.EncodeRune(data, 'h')
	call := fill
	call(table)
	fmt.Println(n, buf[:n], buf, idx, last, data[0], data[1], table["k"], data2[0], data3[0])
}
"#,
        )],
    );
    assert_eq!(
        go_run(&src).0,
        "2 [195 169] [195 169 0 0] 1 b 104 0 1 85 120\n",
        "Go 1.27.5"
    );
    let program = extract_go(&src).unwrap();
    assert!(program.unsupported.is_empty(), "{:?}", program.unsupported);
    assert_eq!(
        var_kinds(&program, "main.go"),
        [
            ("buf", true, true, false),
            ("idx", true, true, false),
            ("last", true, true, false),
            ("items", false, false, true),
            ("data", true, false, true),
            ("table", true, false, true),
            ("data2", true, false, true),
            ("data3", true, false, true),
        ]
    );
    let (_, r) = rendered(&src);
    let module = &r.files["src/main_go.rs"];
    assert!(
        !module.contains("pub const IDX") && !module.contains("pub const LAST"),
        "{module}"
    );
}

/// Review of PR #66 (Momus, note 1): Go computes a package variable before
/// `main`, where a panic stops the program before it prints anything, so
/// only an initial value that cannot panic may be computed later: no type
/// assertion, index, slice-to-array conversion, division or shift by a
/// value that is not constant, or comparison of interfaces. Float
/// division, conversions, `len` and struct literals stay plain.
#[test]
fn initial_values_that_may_panic_are_not_plain() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    write_project(
        &src,
        &[(
            "main.go",
            r#"package main

import "fmt"

var asserted = any("s").(string)

var picked = [3]int{1, 2, 3}[1]

var ratio = 10 / len([]int{1})

var shifted = 1 << len([]int{1})

var arrayOf = [2]int([]int{1, 2})

var same = any(1) == any(2)

var boxed = struct{ v any }{1} == struct{ v any }{2}

var half = 1.0 / float64(len([]int{1}))

var total = len([]int{1, 2}) + 3

var label = string(rune(65 + len([]int{1})))

var pair = struct{ a, b int }{1, len([]int{})}

func main() {
	fmt.Println(asserted, picked, ratio, shifted, arrayOf, same, boxed, half, total, label, pair)
}
"#,
        )],
    );
    assert_eq!(
        go_run(&src).0,
        "s 2 10 2 [1 2] false false 1 5 B {1 0}\n",
        "Go 1.27.5"
    );
    let program = extract_go(&src).unwrap();
    let plain: Vec<(&str, bool)> = var_kinds(&program, "main.go")
        .into_iter()
        .map(|(name, _, plain, _)| (name, plain))
        .collect();
    assert_eq!(
        plain,
        [
            ("asserted", false),
            ("picked", false),
            ("ratio", false),
            ("shifted", false),
            ("arrayOf", false),
            ("same", false),
            ("boxed", false),
            ("half", true),
            ("total", true),
            ("label", true),
            ("pair", true),
        ]
    );
}

/// The new checks at their worst shape: 2000 variables sharing one slice
/// the code changes, beside 500 taking the address of one each and 500
/// plain values with many parts (3500 variables; each is checked against
/// the whole program as before, which makes 8000 take about 36 s here
/// with or without this change). Whether the shared one is written is
/// asked once, not once per variable that shares it.
#[test]
fn sharing_and_plain_checks_read_in_seconds() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    let n = 2000;
    let mut text = String::from("package main\n\nvar base = []int{1}\n");
    for i in 0..n {
        text.push_str(&format!("\nvar b{i} = base\n"));
    }
    for i in 0..n / 4 {
        text.push_str(&format!(
            "\nvar x{i} = {i}\n\nvar p{i} = &x{i}\n\nvar v{i} = [2]int{{1, 2}}[0] + len([]int{{{i}}}) * 2\n"
        ));
    }
    text.push_str("\nfunc main() {\n\tbase[0] = 2\n}\n");
    write_project(&src, &[("main.go", &text)]);
    let started = std::time::Instant::now();
    let program = extract_go(&src).unwrap();
    let took = started.elapsed();
    assert!(took.as_secs() < 60, "{took:?}");
    assert!(
        program.notes.iter().any(|note| note.contains(&format!(
            "{} more of \"package variable whose initial value shares a slice or map with a package variable the code changes\"",
            n - 5
        ))),
        "{:?}",
        program.notes
    );
}

/// The address rule at its worst shapes, n = 2000: one variable lent 2000
/// times to the head of a chain of 2000 functions that each pass the
/// pointer on, 2000 calls of a pointer method on one variable, and 500
/// more variables lent to the same chain. Each parameter is looked into
/// once (keepsParam), not once per address given to it; none of it stops.
#[test]
fn address_checks_read_in_seconds() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    let n = 2000;
    let mut text = String::from(
        "package main\n\ntype counter struct{ n int }\n\nfunc (c *counter) Inc() { c.n++ }\n\nvar ctr counter\n\nvar x int\n",
    );
    for i in 0..n {
        text.push_str(&format!("\nfunc f{i}(p *int) {{ f{}(p) }}\n", i + 1));
    }
    text.push_str(&format!("\nfunc f{n}(p *int) {{ *p++ }}\n"));
    for i in 0..n / 4 {
        text.push_str(&format!("\nvar v{i} int\n"));
    }
    text.push_str("\nfunc main() {\n");
    for _ in 0..n {
        text.push_str("\tf0(&x)\n\tctr.Inc()\n");
    }
    for i in 0..n / 4 {
        text.push_str(&format!("\tf0(&v{i})\n"));
    }
    text.push_str("}\n");
    write_project(&src, &[("main.go", &text)]);
    let started = std::time::Instant::now();
    let program = extract_go(&src).unwrap();
    let took = started.elapsed();
    assert!(took.as_secs() < 30, "{took:?}");
    assert!(program.unsupported.is_empty(), "{:?}", program.unsupported);
}

/// Issue #67 at its worst shapes, n = 2000: a cycle of 2000 functions
/// lending the pointer round to each other with one that keeps it (every
/// parameter of the cycle keeps it, found by one pass over who lends to
/// whom), a cycle of 2000 that keeps nothing, and 2000 package variables
/// each the destination of a `flag.StringVar`.
#[test]
fn keeping_fixpoint_and_flag_targets_read_in_seconds() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    let n = 2000;
    let mut text = String::from(
        "package main\n\nimport (\n\t\"flag\"\n\t\"fmt\"\n)\n\nvar held *int\n\nvar x int\n\nvar y int\n",
    );
    for i in 0..n {
        let next = (i + 1) % n;
        let keep = if i == n / 2 { "\n\theld = p" } else { "" };
        text.push_str(&format!(
            "\nfunc g{i}(p *int, k int) {{\n\tif k > 0 {{\n\t\tg{next}(p, k-1)\n\t}}{keep}\n}}\n"
        ));
        text.push_str(&format!(
            "\nfunc h{i}(p *int, k int) {{\n\tif k > 0 {{\n\t\th{next}(p, k-1)\n\t}}\n\t*p++\n}}\n"
        ));
        text.push_str(&format!("\nvar s{i} string\n"));
    }
    text.push_str("\nfunc init() {\n");
    for i in 0..n {
        text.push_str(&format!("\tflag.StringVar(&s{i}, \"s{i}\", \"\", \"\")\n"));
    }
    text.push_str("}\n\nfunc main() {\n\tflag.Parse()\n\tg0(&x, 3)\n\th0(&y, 3)\n\tfmt.Println(s0, x, y)\n}\n");
    write_project(&src, &[("main.go", &text)]);
    let started = std::time::Instant::now();
    let program = extract_go(&src).unwrap();
    let took = started.elapsed();
    assert!(took.as_secs() < 30, "{took:?}");
    let stops = sharing_stops(&program);
    assert_eq!(stops.len(), 1, "{stops:?}");
    assert_eq!(stops[0].2, ADDRESS_KEPT);
    let targets = program
        .modules
        .iter()
        .flat_map(|m| &m.items)
        .filter(|i| matches!(i, rustport::ir::Item::Const(c) if c.flag_target))
        .count();
    assert_eq!(targets, n);
}

/// Review of PR #66 (Argus, note 1): only an initial value that is one
/// `errors.New` of a constant text is the package's sentinel the rules
/// write. A wrapped call (`logged(errors.New(..))`), an argument of
/// `fmt.Errorf`, or `errors.New` in a comment beside `load()` is computed
/// before `main` like any other variable, so its calls run and its text is
/// Go's.
#[test]
fn only_a_whole_errors_new_is_a_sentinel() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    write_project(
        &src,
        &[(
            "main.go",
            r#"package main

import (
	"errors"
	"fmt"
)

const msg = "from const"

func logged(err error) error {
	fmt.Println("logged", err)
	return err
}

func load() error { return errors.New("load failed") }

var ErrPlain = errors.New("plain")

var ErrConst = errors.New(msg)

var ErrWrapped = logged(errors.New("wrapped"))

var ErrBad = fmt.Errorf("parse: %w", errors.New("bad input"))

var (
	ErrLoad = load() // was errors.New("old")
)

func main() {
	fmt.Println(ErrPlain, ErrConst, ErrWrapped, ErrBad, ErrLoad, errors.Unwrap(ErrBad) != nil)
}
"#,
        )],
    );
    assert_eq!(
        go_run(&src).0,
        "logged wrapped\nplain from const wrapped parse: bad input load failed true\n",
        "Go 1.27.5"
    );
    let program = extract_go(&src).unwrap();
    assert!(program.unsupported.is_empty(), "{:?}", program.unsupported);
    let texts: Vec<(&str, Option<&str>)> = program.modules[0]
        .items
        .iter()
        .filter_map(|i| match i {
            rustport::ir::Item::Const(c) if c.variable => {
                Some((c.name.as_str(), c.error_text.as_deref()))
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        texts,
        [
            ("ErrPlain", Some("plain")),
            ("ErrConst", Some("from const")),
            ("ErrWrapped", None),
            ("ErrBad", None),
            ("ErrLoad", None),
        ]
    );
    let (s, r) = rendered(&src);
    let module = &r.files["src/main_go.rs"];
    assert_eq!(
        module.matches("go::errors::sentinel(").count(),
        2,
        "{module}"
    );
    for name in ["err_wrapped", "err_bad", "err_load"] {
        assert_eq!(
            signature(&s, &format!("main_go::init_value_of_{name}")),
            format!("pub fn init_value_of_{name}() -> go::Error")
        );
    }
}

/// Issue #326: a type named like one of Rust that the skeleton writes gets a
/// number. `struct Result` made every `Result<T, go::Error>` of the module an
/// error, and `struct HashMap` was the import's name again.
#[test]
fn types_named_like_rusts_own_are_numbered() {
    let (s, r) = rendered(&repo().join("tests/fixtures/skeleton/prelude-names-go/src"));
    for (id, want) in [
        (
            "main_go::Result2::add",
            "pub fn add(&mut self, mut v: Vec2)",
        ),
        (
            "main_go::parse",
            "pub fn parse(mut text: String) -> Result<Result2, go::Error>",
        ),
        (
            "main_go::tally",
            "pub fn tally(mut results: &[Result2], mut by: &HashMap<String, Vec2>) -> HashMap2",
        ),
        (
            "main_go::total",
            "pub fn total(mut boxes: &[Box<dyn Box2>], mut o: Option2) -> i64",
        ),
    ] {
        assert_eq!(signature(&s, id), want);
    }
    let module = &r.files["src/main_go.rs"];
    for want in [
        "use std::collections::HashMap;\n",
        "/// Go `type Result struct` (main.go).\n",
        "pub struct Result2 {\n    pub name: String,\n    pub parts: Vec<Vec2>,\n}",
        "pub struct HashMap2 {\n    pub sizes: HashMap<String, i64>,\n}",
        // A type over another one is a function too, one with fields is not,
        // and `Q` is the model's to write.
        "pub struct N(pub i64);\n",
        "/// Go `const n`.\npub const N2: i64 = 5;\n",
        "pub struct P {\n    pub at: N,\n}",
        "/// Go `const p`.\npub const P: N = N(6);\n",
        "/// Go `const q`.\npub const Q2: &str = \"q\";\n",
    ] {
        assert!(module.contains(want), "lacks {want:?}:\n{module}");
    }
}

/// Issue #241: the methods of a type the model writes are functions named
/// after both. Neither part is escaped, only the whole name, and one that
/// is taken gets a number: `store_r#type` was no name at all.
#[test]
fn methods_named_like_keywords_are_functions_of_one_name() {
    let (s, r) = rendered(&repo().join("tests/fixtures/skeleton/keyword-names-go/src"));
    let methods: Vec<(&str, &str)> = s
        .slots
        .iter()
        .filter(|slot| slot.ts_name.contains('.'))
        .map(|slot| (slot.ts_name.as_str(), slot.id.as_str()))
        .collect();
    assert_eq!(
        methods,
        [
            ("store.Type", "main_go::store_type"),
            ("store.Do", "main_go::store_do"),
            ("store.Move", "main_go::store_move"),
            ("store.Open", "main_go::store_open"),
            // `clientType` is there too, and keeps its name.
            ("client.Type", "main_go::client_type2"),
            ("job.RunAll", "main_go::job_run_all"),
            ("jobRun.All", "main_go::job_run_all2"),
            ("rt.Open", "main_go::rt_open_"),
            ("include.Str", "main_go::include_str_"),
            ("Set.Union", "main_go::set_union"),
            ("Set.Len", "main_go::set_len"),
            // `table` has a function of this name for its first value.
            ("initValue.OfTable", "main_go::init_value_of_table2"),
            ("_۰a.N", "main_go::v۰a_n"),
        ]
    );
    assert!(s.slots.iter().any(|slot| slot.id == "main_go::client_type"));
    let module = &r.files["src/main_go.rs"];
    for want in [
        "static IN_CELL: ",
        "pub fn r#in() -> go::Ptr<String> {",
        "pub fn init_value_of_in() -> go::Ptr<String>",
        "pub static MATCH_STATE: ",
        // Names beside the variables' own ones (issue #274).
        "static TABLE_CELL: ",
        "pub fn init_value_of_table() -> go::Ptr<String>",
        "pub const TABLE_CELL2: i64 = 3;",
        "pub const MATCH_STATE2: i64 = 4;",
    ] {
        assert!(module.contains(want), "lacks {want:?}:\n{module}");
    }
}

/// `frontends/go/supported.go` says which names of the standard library a
/// program may use, `src/skeleton/runtime_go` stands in for them: each name
/// of the one is an item of the other, by the names the prompts give
/// (`strconv.Atoi` is `go::strconv::atoi`).
#[test]
fn every_supported_go_name_has_its_runtime_item() {
    // Counterparts by another name.
    const OTHER: &[(&str, &str)] = &[
        // An `int` is an i64 as well.
        ("flag.Int64", "int"),
        ("flag.Int64Var", "int_var"),
        // The rules write `go::Value` for a type with a `String` method.
        ("fmt.Stringer.String", "value"),
        // On `go::os::stdin()`, as Go's own.
        ("fmt.Scan", "fscan"),
        ("fmt.Scanf", "fscanf"),
        ("fmt.Scanln", "fscanln"),
        ("math.IsNaN", "is_nan"),
        ("math.Mod", "mod_"),
        ("math.NaN", "nan"),
    ];
    let list = include_str!("../frontends/go/supported.go");
    let list = &list[list.find("var supportedStd").unwrap()..];
    let list = &list[..list.find("\n}\n").unwrap()];
    let quoted = regex::Regex::new(r#""([^"]+)"(:)?"#).unwrap();
    let (mut package, mut checked, mut missing) = ("", 0, Vec::new());
    for line in list.lines() {
        let line = line.split("//").next().unwrap();
        for found in quoted.captures_iter(line) {
            let name = found.get(1).unwrap().as_str();
            if found.get(2).is_some() {
                package = name;
                continue;
            }
            let module = package.rsplit('/').next().unwrap();
            let path = format!("src/go/{module}.rs");
            let (_, text) = skeleton::RUNTIME_GO
                .iter()
                .find(|(p, _)| *p == path)
                .unwrap_or_else(|| panic!("no {path}"));
            let full = format!("{module}.{name}");
            let last = name.rsplit('.').next().unwrap();
            let snake = skeleton::names::snake_plain(last);
            let other = OTHER.iter().find(|(go, _)| *go == full);
            let snake = other.map_or(snake.as_str(), |(_, rust)| rust);
            let item = regex::Regex::new(&format!(
                r"\bfn (rt_)?{snake}\b|\b(struct|enum|trait|type) {last}\b|\bconst {}\b|\bpub {snake}: |\buse super::scan::\{{[^}}]*\b{snake}\b",
                snake.to_uppercase()
            ))
            .unwrap();
            checked += 1;
            if !item.is_match(text) {
                missing.push(full);
            }
        }
    }
    assert!(missing.is_empty(), "{missing:?}");
    assert!(checked > 250, "{checked}");
}

/// Issue #274: a name that thousands of functions and methods share in Rust
/// is numbered without counting up from 2 for each of them. 16,384 took 19
/// seconds.
#[test]
fn thousands_of_names_that_become_one_are_numbered_in_seconds() {
    let mut text = "package main\n\ntype s struct{ f func() }\n".to_string();
    for n in 0..1 << 13 {
        let name: String = ('b'..='n')
            .enumerate()
            .map(|(i, c)| format!("{}{c}", if n >> i & 1 == 1 { "__" } else { "_" }))
            .collect();
        text += &format!("\nfunc a{name}() {{}}\n\nfunc (*s) a{name}() {{}}\n");
    }
    text += "\nfunc main() {}\n";
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    write_project(&src, &[("main.go", &text)]);
    let program = extract_go(&src).unwrap();
    let started = std::time::Instant::now();
    let s = skeleton::generate(&program, "probe");
    let took = started.elapsed();
    let ids: BTreeSet<&str> = s.slots.iter().map(|slot| slot.id.as_str()).collect();
    assert_eq!(ids.len(), 2 * (1 << 13) + 1);
    for want in [
        "main_go::a_b_c_d_e_f_g_h_i_j_k_l_m_n",
        "main_go::a_b_c_d_e_f_g_h_i_j_k_l_m_n8192",
        "main_go::s_a_b_c_d_e_f_g_h_i_j_k_l_m_n8192",
    ] {
        assert!(ids.contains(want), "{want}");
    }
    assert!(took.as_secs() < 5, "{took:?}");
}
