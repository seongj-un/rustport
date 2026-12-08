//! The Python frontend (`frontends/python/extract.py`) on small fixtures
//! (`tests/fixtures/py/<name>/src`): the intermediate representation must
//! equal the stored snapshot (`ir.json` next to `src/`).
//! `RUSTPORT_UPDATE_SNAPSHOTS=1` rewrites the snapshots instead; review the
//! diff before committing it. The snapshots leave out the `frontend` field
//! (the Python version), so CI's Python and this server's give the same
//! text.
//!
//! The type observer (`frontends/python/observe.py`) on a small sample
//! (`tests/fixtures/py-observe`): types of functions without hints come
//! from the cases, and no value from the inputs or the expected results
//! reaches the record or the intermediate representation.

use std::fs;
use std::path::{Path, PathBuf};

use rustport::frontend::{self, extract_py};
use rustport::ir::{Function, Item, Program, Type};

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/py")
        .join(name)
}

fn check_snapshot(name: &str) -> Program {
    let dir = fixture(name);
    let mut program = extract_py(&dir.join("src"), None).unwrap_or_else(|e| panic!("{e:?}"));
    assert!(
        program.frontend.starts_with("python 3."),
        "{}",
        program.frontend
    );
    program.frontend = "python".into();
    let text = serde_json::to_string_pretty(&program).unwrap() + "\n";
    let snapshot = dir.join("ir.json");
    if std::env::var_os("RUSTPORT_UPDATE_SNAPSHOTS").is_some() {
        fs::write(&snapshot, &text).unwrap();
    }
    let stored = fs::read_to_string(&snapshot).unwrap_or_default();
    assert!(
        stored == text,
        "{name}: the intermediate representation differs from {} (RUSTPORT_UPDATE_SNAPSHOTS=1 rewrites it)",
        snapshot.display()
    );
    program
}

fn function<'a>(program: &'a Program, file: &str, name: &str) -> &'a Function {
    match program.item(file, name) {
        Some(Item::Function(f)) => f,
        other => panic!("{file}: {name} is not a function: {other:?}"),
    }
}

#[test]
fn hinted_types_match_their_snapshot() {
    let program = check_snapshot("types");
    assert!(program.unsupported.is_empty(), "{:?}", program.unsupported);
    let area = function(&program, "shapes.py", "area");
    assert_eq!(area.params[0].ty, Type::Float);
    assert_eq!(area.params[1].default.as_deref(), Some("1.0"));
    let pick = function(&program, "shapes.py", "pick");
    assert_eq!(
        pick.returns,
        Type::Union {
            types: vec![Type::Int, Type::Null]
        }
    );
    let total = function(&program, "shapes.py", "total");
    assert!(total.params[0].rest);
    assert!(total.params[1].keywords);
    assert!(function(&program, "shapes.py", "countdown").generator);
    assert_eq!(
        function(&program, "shapes.py", "nothing").returns,
        Type::Void
    );
    let Some(Item::Enum(level)) = program.item("shapes.py", "Level") else {
        panic!("no Level")
    };
    assert_eq!(level.base, "IntEnum");
    assert_eq!(level.members[1].value, Some(serde_json::json!(2)));
}

#[test]
fn classes_match_their_snapshot() {
    let program = check_snapshot("classes");
    assert!(program.unsupported.is_empty(), "{:?}", program.unsupported);
    let class = |name: &str| match program.item("shop.py", name) {
        Some(Item::Class(c)) => c.clone(),
        other => panic!("{name}: {other:?}"),
    };
    assert_eq!(
        class("NotFound").error_chain,
        ["NotFound", "AppError", "Exception"]
    );
    assert_eq!(class("BadPrice").error_chain, ["BadPrice", "ValueError"]);
    // The dataclass constructor takes the fields, defaults included.
    let item = class("Item");
    assert_eq!(item.decorators, ["dataclass"]);
    let ctor = item.constructor.expect("dataclass constructor");
    let params: Vec<(&str, bool)> = ctor
        .params
        .iter()
        .map(|p| (p.name.as_str(), p.optional))
        .collect();
    assert_eq!(
        params,
        [
            ("name", false),
            ("price", false),
            ("tags", true),
            ("stock", true),
            ("note", true)
        ]
    );
    let shop = class("Shop");
    let facts: Vec<(&str, bool, bool)> = shop
        .methods
        .iter()
        .map(|m| (m.function.name.as_str(), m.mutates_this, m.function.throws))
        .collect();
    assert_eq!(
        facts,
        [
            ("add", true, true),
            ("get", false, true),
            ("sell", true, true),
            // `self.get(name).tags.append(tag)` changes an item it holds.
            ("tag", true, true),
            ("size", false, false),
            ("parse_price", false, true),
            ("empty", false, false)
        ]
    );
    assert_eq!(shop.methods[4].decorators, ["property"]);
    assert!(shop.methods[5].is_static && shop.methods[6].is_static);
    // `except AppError` catches NotFound.
    assert!(!function(&program, "shop.py", "safe_get").throws);
}

#[test]
fn flow_matches_its_snapshot() {
    let program = check_snapshot("flow");
    assert!(program.unsupported.is_empty(), "{:?}", program.unsupported);
    let f = |name: &str| function(&program, "util.py", name).clone();
    let load = f("load");
    assert_eq!(load.raises, ["OSError", "json.JSONDecodeError"]);
    assert_eq!(
        load.throws_because,
        [
            "open() raises OSError (line 12)",
            "json.load() raises json.JSONDecodeError (line 13)"
        ]
    );
    // JSONDecodeError is a ValueError: the handler keeps both in.
    assert!(!f("safe_load").throws);
    assert_eq!(f("strict").raises, ["ValueError"]);
    assert_eq!(f("only_os").raises, ["json.JSONDecodeError"]);
    assert_eq!(f("write").raises, ["OSError"]);
    assert!(f("fill").params[0].mutated && f("rename").params[0].mutated);
    // A sorted copy and the pieces of a split string are new values.
    assert!(!f("total").params[0].mutated && !f("first_word").params[0].mutated);
    let mutated = |name: &str| match program.item("util.py", name) {
        Some(Item::Const(c)) => c.mutated,
        other => panic!("{name}: {other:?}"),
    };
    // SEEN by a method call, HISTORY through another name; ORDER is only
    // shadowed by a local.
    assert!(mutated("SEEN") && mutated("HISTORY") && !mutated("ORDER"));
    let main = program.module("main.py").unwrap();
    assert_eq!(main.statements.len(), 1);
    assert!(main.main_guard.is_some());
    assert_eq!(main.imports[1].file.as_deref(), Some("util.py"));
    assert!(function(&program, "main.py", "run").throws);
}

#[test]
fn unsupported_constructs_are_listed_not_dropped() {
    let program = check_snapshot("unsupported");
    let found: Vec<&str> = program
        .unsupported
        .iter()
        .map(|u| u.construct.as_str())
        .collect();
    for construct in [
        "import of a standard module outside the v1 range (datetime)",
        "import from a package (numpy)",
        "star import",
        "metaclass",
        "nested class",
        "multiple inheritance",
        "decorator trace",
        "eval()",
        "async function",
        "top-level destructuring",
    ] {
        assert!(found.contains(&construct), "{construct}: {found:?}");
    }
}

#[test]
fn syntax_errors_stop_the_frontend() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("bad.py"), "def f(:\n    pass\n").unwrap();
    let err = extract_py(dir.path(), None).unwrap_err();
    assert!(
        err.message()
            .contains("Python 프런트엔드가 소스를 읽지 못했습니다"),
        "{}",
        err.message()
    );
    assert!(
        err.log().unwrap_or_default().contains("bad.py:1"),
        "{:?}",
        err.log()
    );
}

#[test]
fn the_frontend_reads_nothing_outside_the_source_folder() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    fs::create_dir(&src).unwrap();
    fs::write(
        dir.path().join("outside.py"),
        "SECRET_MARKER_7f3a = \"leak\"\n",
    )
    .unwrap();
    fs::write(
        src.join("main.py"),
        "from outside import SECRET_MARKER_7f3a\n\ncopy = SECRET_MARKER_7f3a\n",
    )
    .unwrap();
    let program = extract_py(&src, None).unwrap_or_else(|e| panic!("{e:?}"));
    let text = serde_json::to_string(&program).unwrap();
    assert!(!text.contains("leak"), "{text}");
    assert!(
        program
            .unsupported
            .iter()
            .any(|u| u.construct == "import from a package (outside)"),
        "{:?}",
        program.unsupported
    );
}

/// A link to a file or a folder stops the frontend, as in the TypeScript
/// one; the file it points to is never read into the program.
#[test]
fn links_in_the_source_folder_stop_the_frontend() {
    let dir = tempfile::tempdir().unwrap();
    let outside = dir.path().join("outside");
    fs::create_dir(&outside).unwrap();
    fs::write(outside.join("other.py"), "LINK_MARKER_3e9b = 1\n").unwrap();
    for (name, target) in [
        ("other.py", outside.join("other.py")),
        ("pkg", outside.clone()),
    ] {
        let src = dir.path().join(format!("src-{name}"));
        fs::create_dir(&src).unwrap();
        fs::write(src.join("main.py"), "x = 1\n").unwrap();
        std::os::unix::fs::symlink(&target, src.join(name)).unwrap();
        let err = extract_py(&src, None).unwrap_err();
        let log = err.log().unwrap_or_default();
        assert!(
            log.contains(&format!("links are not supported: {name}")),
            "{log}"
        );
        assert!(!log.contains("LINK_MARKER_3e9b"), "{log}");
    }
}

/// Markers the record must never hold: a value given as an argument, the
/// expected output (never read), and a number from an input file.
const MARKERS: &[&str] = &["MARKER_UNIT_7c1e", "EXPECTED_MARKER_5d2f", "1.5", "2.5"];

#[test]
fn types_without_hints_come_from_the_cases_and_values_do_not() {
    let sample = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/py-observe");
    let input = rustport::convert::read_input(&sample, None).unwrap_or_else(|e| panic!("{e:?}"));
    let observed = input.observed.expect("a Python sample is observed");
    assert_eq!(observed.cases, 2, "{:?}", observed.missing);
    assert!(observed.missing.is_empty(), "{:?}", observed.missing);
    assert!(
        observed
            .python
            .as_deref()
            .is_some_and(|v| v.starts_with("3.")),
        "{:?}",
        observed.python
    );
    let record = observed.json.to_string();
    let ir = serde_json::to_string(&input.program).unwrap();
    for marker in MARKERS {
        assert!(!record.contains(marker), "{marker} in the record: {record}");
        assert!(!ir.contains(marker), "{marker} in the IR: {ir}");
    }
    let program = &input.program;
    // An empty list and a list of floats merge into a list of floats; the
    // int 0 and the float mean into a number that is sometimes either.
    let mean = function(program, "calc.py", "mean");
    assert_eq!(
        mean.params[0].ty,
        Type::Array {
            element: Box::new(Type::Float)
        }
    );
    assert_eq!(mean.returns, Type::Num);
    assert_eq!(mean.observed_returns, ["float", "int"]);
    let scale = function(program, "calc.py", "scale");
    assert_eq!(scale.params[1].ty, Type::Int);
    let main = function(program, "main.py", "main");
    assert_eq!(
        main.params[0].ty,
        Type::Array {
            element: Box::new(Type::String)
        }
    );
    assert_eq!(main.returns, Type::Int);
    assert_eq!(
        function(program, "main.py", "describe").returns,
        Type::String
    );
    assert!(program.notes.is_empty(), "{:?}", program.notes);
}

#[test]
fn a_hint_the_run_contradicts_is_kept_and_reported() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    fs::create_dir(&src).unwrap();
    fs::write(
        src.join("main.py"),
        "def half(n: int) -> int:\n    return n / 2\n\n\ndef rate(x: float) -> float:\n    return x\n",
    )
    .unwrap();
    let observed = frontend::Observations {
        json: serde_json::json!({
            "functions": {
                "main.py:half": {"params": {"n": ["int"]}, "returns": ["float"]},
                "main.py:rate": {"params": {"x": ["float", "int"]}, "returns": ["float", "int"]}
            },
            "classes": {}
        }),
        python: None,
        python_path: None,
        cases: 1,
        missing: vec![],
    };
    let program = extract_py(&src, Some(&observed)).unwrap_or_else(|e| panic!("{e:?}"));
    let half = function(&program, "main.py", "half");
    assert_eq!(half.returns, Type::Int, "the hint wins");
    // int and float both seen where float is hinted: the number type.
    let rate = function(&program, "main.py", "rate");
    assert_eq!(rate.params[0].ty, Type::Num);
    assert_eq!(rate.returns, Type::Num);
    assert!(
        program
            .notes
            .iter()
            .any(|n| n.contains("half") && n.contains("반환 힌트")),
        "{:?}",
        program.notes
    );
}

#[test]
fn observations_that_fit_the_hint_are_not_reported() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    fs::create_dir(&src).unwrap();
    fs::write(
        src.join("main.py"),
        "import argparse\n\n\nclass Parser(argparse.ArgumentParser):\n    pass\n\n\ndef build() -> argparse.ArgumentParser:\n    return Parser()\n\n\ndef pick(x: str | None) -> str | None:\n    return x\n",
    )
    .unwrap();
    // `None` and `str` both fit `str | None`; the subclass fits the class
    // it extends.
    let observed = frontend::Observations {
        json: serde_json::json!({
            "functions": {
                "main.py:build": {"params": {}, "returns": ["main.Parser"]},
                "main.py:pick": {"params": {"x": ["None", "str"]}, "returns": ["None", "str"]}
            },
            "classes": {}
        }),
        python: None,
        python_path: None,
        cases: 1,
        missing: vec![],
    };
    let program = extract_py(&src, Some(&observed)).unwrap_or_else(|e| panic!("{e:?}"));
    assert!(program.notes.is_empty(), "{:?}", program.notes);
}
