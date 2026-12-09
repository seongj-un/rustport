use std::collections::BTreeSet;

use super::*;
use crate::ir::Program;
use crate::skeleton::{self, Skeleton};

/// `app.ts` with a constant, a function, a class with a method, and a
/// function that writes a file.
const PROGRAM: &str = r#"{
  "schema_version": 2, "lang": "typescript", "frontend": "typescript 6.0.3",
  "modules": [
    {"file": "app.ts", "imports": [], "statements": [], "items": [
      {"item": "function", "name": "total", "exported": true, "type_params": [],
       "params": [{"name": "xs", "ty": {"kind": "array", "element": {"kind": "number"}}, "optional": false, "rest": false, "default": null, "pattern": null, "mutated": false}],
       "returns": {"kind": "number"}, "generator": false, "is_async": false, "arrow": false, "throws": false,
       "snippet": {"span": {"line": 1, "column": 1, "end_line": 1}, "source": "function total(xs: number[]): number { return 0; }"}},
      {"item": "function", "name": "save", "exported": true, "type_params": [],
       "params": [{"name": "path", "ty": {"kind": "string"}, "optional": false, "rest": false, "default": null, "pattern": null, "mutated": false}],
       "returns": {"kind": "void"}, "generator": false, "is_async": false, "arrow": false, "throws": false,
       "snippet": {"span": {"line": 2, "column": 1, "end_line": 2}, "source": "function save(path: string): void { writeFileSync(path, \"x\"); }"}},
      {"item": "class", "name": "Counter", "exported": true, "type_params": [], "extends": null, "error_chain": [],
       "fields": [{"name": "n", "ty": {"kind": "number"}, "optional": false, "readonly": false, "is_static": false, "private": false, "initializer": "0"}],
       "constructor": null,
       "methods": [
         {"function": {"name": "bump", "exported": false, "type_params": [], "params": [],
           "returns": {"kind": "number"}, "generator": false, "is_async": false, "arrow": false, "throws": false,
           "snippet": {"span": {"line": 3, "column": 1, "end_line": 3}, "source": "bump(): number { return ++this.n; }"}},
          "is_static": false, "private": false, "mutates_this": true}
       ],
       "snippet": {"span": {"line": 3, "column": 1, "end_line": 4}, "source": "class Counter {}"}}
    ]}
  ],
  "unsupported": []
}"#;

fn skeleton() -> Skeleton {
    skeleton::generate(&Program::from_json(PROGRAM).unwrap(), "app")
}

fn read_with(s: &Skeleton, wanted: &[&str], text: &str) -> Answer {
    let wanted: BTreeSet<String> = wanted.iter().map(|w| w.to_string()).collect();
    read(
        &Ask {
            skeleton: s,
            default_module: Some("app"),
            wanted: &wanted,
            require_all: true,
        },
        text,
    )
}

fn messages(answer: &Answer) -> String {
    answer
        .problems
        .iter()
        .map(|p| format!("{}: {}", p.id.as_deref().unwrap_or("-"), p.message))
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn takes_functions_methods_helpers_and_uses() {
    let s = skeleton();
    let answer = read_with(
        &s,
        &["app::total", "app::Counter::bump"],
        "Here you go.\n\n```rust\nuse std::fmt::Write;\n\n/// Sum.\nfn total(xs: &[f64]) -> f64 {\n    xs.iter().map(|x| twice(*x) / 2.0).sum()\n}\n\nfn twice(x: f64) -> f64 {\n    x * 2.0\n}\n\nimpl Counter {\n    pub fn bump(&mut self) -> f64 {\n        self.n += 1.0;\n        self.n\n    }\n}\n```\n",
    );
    assert!(answer.problems.is_empty(), "{}", messages(&answer));
    assert_eq!(answer.functions.len(), 2);
    let (id, code) = &answer.functions[0];
    assert_eq!(id, "app::total");
    // `pub` is added, the doc comment kept, the text is the model's own.
    assert!(
        code.starts_with("/// Sum.\npub fn total(xs: &[f64]) -> f64 {"),
        "{code}"
    );
    assert!(code.ends_with('}'));
    assert_eq!(answer.items[0].1, "fn twice");
    assert_eq!(answer.uses[0].1, "use std::fmt::Write;");
    let mut filled = Filled::default();
    answer.apply(&mut filled);
    let rendered = s.render(&filled);
    let app = &rendered.files["src/app.rs"];
    assert!(app.contains("use std::fmt::Write;\n"), "{app}");
    assert!(
        app.contains("    pub fn bump(&mut self) -> f64 {\n        self.n += 1.0;"),
        "{app}"
    );
    // Placed functions cover their lines, the helper too.
    let twice = rendered
        .placed
        .iter()
        .find(|p| p.id == "app::fn twice")
        .unwrap();
    let lines: Vec<&str> = app.lines().collect();
    assert_eq!(lines[twice.first_line - 1], "fn twice(x: f64) -> f64 {");
}

#[test]
fn refuses_a_changed_signature() {
    let s = skeleton();
    let answer = read_with(
        &s,
        &["app::total"],
        "```rust\npub fn total(xs: Vec<f64>) -> f64 { xs.iter().sum() }\n```",
    );
    assert!(answer.functions.is_empty());
    let text = messages(&answer);
    assert!(
        text.contains("app::total: 시그니처가 뼈대와 다릅니다"),
        "{text}"
    );
    assert!(
        text.contains("뼈대: `pub fn total(xs: &[f64]) -> f64`"),
        "{text}"
    );
    assert!(
        text.contains("응답: `fn total(xs: Vec<f64>) -> f64`"),
        "{text}"
    );
    // A missing method receiver is a different signature too.
    let answer = read_with(
        &s,
        &["app::Counter::bump"],
        "```rust\nimpl Counter { pub fn bump(&self) -> f64 { self.n } }\n```",
    );
    assert!(messages(&answer).contains("시그니처가 뼈대와 다릅니다"));
}

#[test]
fn takes_signatures_that_differ_only_in_mut_commas_and_self() {
    let s = skeleton();
    // `mut` on a parameter and a trailing comma (rustfmt's multi-line form).
    let answer = read_with(
        &s,
        &["app::total"],
        "```rust\npub fn total(\n    mut xs: &[f64],\n) -> f64 {\n    xs = &xs[..];\n    xs[0]\n}\n```",
    );
    assert!(answer.problems.is_empty(), "{}", messages(&answer));
    assert_eq!(answer.functions.len(), 1);
    // `Self` and the owner's name are the same type inside its impl, and
    // `mut self` takes self by value like `self`.
    let sig = |code: &str| syn::parse_str::<syn::ItemFn>(code).unwrap().sig;
    let rule = "pub fn merge(self, other: &Self) -> Self";
    assert!(
        same_signature(
            rule,
            &sig("fn merge(mut self, other: &Counter) -> Counter {}"),
            Some("Counter")
        )
        .is_ok()
    );
    assert!(
        same_signature(
            rule,
            &sig("fn merge(self, other: &Counter) -> Counter {}"),
            None
        )
        .is_err()
    );
    // A reference stays a reference: `&mut self` is not `&self`.
    assert!(
        same_signature(
            "pub fn bump(&mut self) -> f64",
            &sig("fn bump(&self) -> f64 {}"),
            Some("Counter")
        )
        .is_err()
    );
    assert!(
        same_signature(
            "pub fn f(x: f64) -> f64",
            &sig("fn f(x: f64, y: f64) -> f64 {}"),
            None
        )
        .is_err()
    );
}

/// A shared constant whose type the model writes (a set of numbers has no
/// Rust type here): its function gets the thread-local's type from its
/// return type, so it must take no parameters and no generics. Such an
/// answer is refused for this one function, not left to stop the build.
#[test]
fn an_untyped_shared_constant_function_takes_no_parameters() {
    // The current schema version, so the test does not depend on it.
    let program = r#"{
  "schema_version": SCHEMA, "lang": "typescript", "frontend": "typescript 6.0.3",
  "modules": [
    {"file": "app.ts", "imports": [], "statements": [], "items": [
      {"item": "const", "name": "marks", "exported": true, "ty": {"kind": "set", "element": {"kind": "number"}},
       "literal": null, "mutated": true,
       "snippet": {"span": {"line": 1, "column": 1, "end_line": 1}, "source": "export const marks = new Set<number>();"}}
    ]}
  ],
  "unsupported": []
}"#
    .replace("SCHEMA", &crate::ir::SCHEMA_VERSION.to_string());
    let s = skeleton::generate(&Program::from_json(&program).unwrap(), "app");
    let slot = s.slots.iter().find(|s| s.id == "app::marks").unwrap();
    assert!(
        slot.kind == SlotKind::SharedConstant && slot.signature.is_none(),
        "{slot:?}"
    );
    for code in [
        "pub fn marks(n: usize) -> Vec<u64> { Vec::with_capacity(n) }",
        "pub fn marks<T>() -> Vec<T> { Vec::new() }",
    ] {
        let answer = read_with(&s, &["app::marks"], &format!("```rust\n{code}\n```"));
        assert!(answer.functions.is_empty(), "{code}");
        let text = messages(&answer);
        assert!(
            text.contains("app::marks: 공유 상수의 처음 값을 만드는 함수라 매개변수와 제네릭 없이")
                && text.contains("MARKS_STATE"),
            "{text}"
        );
    }
    let answer = read_with(
        &s,
        &["app::marks"],
        "```rust\npub fn marks() -> Vec<u64> { Vec::new() }\n```",
    );
    assert!(answer.problems.is_empty(), "{}", messages(&answer));
    assert_eq!(answer.functions.len(), 1);
}

#[test]
fn refuses_unsafe_and_unknown_crates() {
    let s = skeleton();
    for (code, expect) in [
        (
            "fn total(xs: &[f64]) -> f64 { unsafe { *xs.as_ptr() } }",
            "unsafe를 쓸 수 없습니다",
        ),
        (
            "fn total(xs: &[f64]) -> f64 { rand::random::<f64>() + xs[0] }",
            "허용 목록 밖의 크레이트나 모르는 모듈을 쓸 수 없습니다: rand::random",
        ),
        (
            "fn total(xs: &[f64]) -> f64 { ::libc::rand() as f64 + xs[0] }",
            "허용 목록 밖의 크레이트를 쓸 수 없습니다: ::libc",
        ),
        (
            "use reqwest::blocking::get;\nfn total(xs: &[f64]) -> f64 { xs[0] }",
            "허용 목록 밖의 크레이트나 모르는 모듈을 쓸 수 없습니다: reqwest::blocking::get",
        ),
        (
            "extern crate libc;\nfn total(xs: &[f64]) -> f64 { xs[0] }",
            "extern crate",
        ),
    ] {
        let answer = read_with(&s, &["app::total"], &format!("```rust\n{code}\n```"));
        let text = messages(&answer);
        assert!(text.contains(expect), "{code}\n{text}");
    }
    // The allowed crates, std, primitives and the crate's own modules pass.
    let answer = read_with(
        &s,
        &["app::total"],
        "```rust\nfn total(xs: &[f64]) -> f64 {\n    let _ = regex::Regex::new(\"a\");\n    let _ = serde_json::json!({});\n    let _: indexmap::IndexMap<String, f64> = IndexMap::new();\n    let _ = std::cmp::Ordering::Less;\n    let _ = f64::from(1u8) + crate::js::parse_number(\"1\") + js::parse_number(\"2\") + app::total(&[]);\n    xs[0]\n}\n```",
    );
    assert!(answer.problems.is_empty(), "{}", messages(&answer));
}

#[test]
fn refuses_processes_network_and_file_writes_the_original_does_not_do() {
    let s = skeleton();
    for (code, expect) in [
        (
            "fn total(xs: &[f64]) -> f64 { std::process::Command::new(\"node\").status().ok(); xs[0] }",
            "process::Command",
        ),
        (
            "fn total(xs: &[f64]) -> f64 { let _ = std::net::TcpStream::connect(\"1.1.1.1:80\"); xs[0] }",
            "네트워크",
        ),
        // Unix sockets: not under std::net, and binding one makes a file.
        (
            "fn total(xs: &[f64]) -> f64 { let _ = std::os::unix::net::UnixListener::bind(\"x\"); xs[0] }",
            "네트워크를 쓸 수 없습니다: UnixListener",
        ),
        (
            "fn total(xs: &[f64]) -> f64 { use std::os::unix::net::UnixDatagram as D; let _ = D::bind(\"x\"); xs[0] }",
            "네트워크를 쓸 수 없습니다: UnixDatagram",
        ),
        (
            "fn total(xs: &[f64]) -> f64 { let _ = std::os::unix::net::UnixStream::connect(\"x\"); xs[0] }",
            "네트워크를 쓸 수 없습니다: UnixStream",
        ),
        (
            "fn total(xs: &[f64]) -> f64 { std::fs::write(\"x\", \"y\").ok(); xs[0] }",
            "파일 시스템(std::fs, std::os::*::fs)은 쓸 수 없습니다",
        ),
        (
            "fn total(xs: &[f64]) -> f64 { js::write_file(\"x\", \"y\").ok(); xs[0] }",
            "파일을 쓸 수 없습니다: write_file",
        ),
        // A macro that builds the path from its arguments, with upper and
        // lower case variables: no path names `process::Command`.
        (
            "fn total(xs: &[f64]) -> f64 {\n    macro_rules! start { ($M:ident, $C:ident) => { std::$M::$C::new(\"node\") }; }\n    start!(process, Command).status().ok();\n    xs[0]\n}",
            "매크로를 정의할 수 없습니다",
        ),
        (
            "fn total(xs: &[f64]) -> f64 {\n    macro_rules! start { ($m:ident, $c:ident) => { std::$m::$c::new(\"node\") }; }\n    start!(process, Command).status().ok();\n    xs[0]\n}",
            "매크로를 정의할 수 없습니다",
        ),
        (
            "fn total(xs: &[f64]) -> f64 { use std::process as p; p::exit(1) }",
            "process as",
        ),
        // `use` inside a body gets the same `use` rules as a top-level line;
        // an upper case alias also passes the unknown-module check.
        (
            "fn total(xs: &[f64]) -> f64 {\n    use std::process::{self as P};\n    P::Command::new(\"node\").status().ok();\n    xs[0]\n}",
            "모듈을 다른 이름으로 가져올 수 없습니다: process::{self as P}",
        ),
        (
            "fn total(xs: &[f64]) -> f64 {\n    use std::process::{self as p};\n    p::Command::new(\"node\").status().ok();\n    xs[0]\n}",
            "모듈을 다른 이름으로 가져올 수 없습니다: process::{self as p}",
        ),
        (
            "fn total(xs: &[f64]) -> f64 {\n    use std::process::{Command as C};\n    C::new(\"node\").status().ok();\n    xs[0]\n}",
            "std::process 항목은 쓸 수 없습니다: Command",
        ),
        // A raw identifier is the same name, in paths and in `use` trees.
        (
            "fn total(xs: &[f64]) -> f64 { std::r#process::Command::new(\"node\").status().ok(); xs[0] }",
            "process::Command",
        ),
        (
            "fn total(xs: &[f64]) -> f64 {\n    use std::r#process::{self as P};\n    P::Command::new(\"node\").status().ok();\n    xs[0]\n}",
            "모듈을 다른 이름으로 가져올 수 없습니다: process::{self as P}",
        ),
        (
            "fn total(xs: &[f64]) -> f64 {\n    use std::r#process::{r#Command as C};\n    C::new(\"node\").status().ok();\n    xs[0]\n}",
            "std::process 항목은 쓸 수 없습니다: Command",
        ),
        // The crate check would refuse this before the build and stop the
        // whole conversion; here only the function is asked again.
        (
            "fn total(xs: &[f64]) -> f64 { println!(\"{}\", process(xs)); xs[0] }",
            "process라는 이름을 매크로 인자로 쓸 수 없습니다",
        ),
        // A body left for later is not a translation.
        (
            "fn total(xs: &[f64]) -> f64 { todo!() }",
            "todo!로 남긴 본문",
        ),
        (
            "fn total(xs: &[f64]) -> f64 { if xs.is_empty() { unimplemented!(\"empty\") } xs[0] }",
            "unimplemented!로 남긴 본문",
        ),
    ] {
        let answer = read_with(&s, &["app::total"], &format!("```rust\n{code}\n```"));
        assert!(answer.functions.is_empty(), "{code}");
        let text = messages(&answer);
        assert!(text.contains(expect), "{code}\n{text}");
    }
    // `use` lines are refused on their own.
    for (code, expect) in [
        (
            "use std::process::Command;",
            "std::process 항목은 쓸 수 없습니다: Command",
        ),
        (
            "use std::process::{exit, Stdio};",
            "std::process 항목은 쓸 수 없습니다: Stdio",
        ),
        ("use std::process::*;", "std::process::*는 쓸 수 없습니다"),
        // The crate check refuses a renamed module too; the answer check
        // agrees, so no call is spent on a crate that cannot build.
        ("use std::process as p;", "process as"),
        (
            "use std::process::{self as P};",
            "모듈을 다른 이름으로 가져올 수 없습니다: process::{self as P}",
        ),
    ] {
        let answer = read_with(
            &s,
            &["app::total"],
            &format!("```rust\n{code}\nfn total(xs: &[f64]) -> f64 {{ xs[0] }}\n```"),
        );
        assert!(answer.uses.is_empty(), "{code}");
        let text = messages(&answer);
        assert!(text.contains(expect), "{code}\n{text}");
    }
    // `save` comes from TypeScript that writes a file: it may write, and
    // exiting is allowed anywhere.
    let answer = read_with(
        &s,
        &["app::save"],
        "```rust\nfn save(path: &str) {\n    if js::write_file(path, \"x\").is_err() { std::process::exit(1); }\n}\n```",
    );
    assert!(answer.problems.is_empty(), "{}", messages(&answer));
    // A method's body is checked the same way.
    let answer = read_with(
        &s,
        &["app::Counter::bump"],
        "```rust\nimpl Counter {\n    pub fn bump(&mut self) -> f64 {\n        use std::process::{self as P};\n        P::Command::new(\"node\").status().ok();\n        self.n\n    }\n}\n```",
    );
    assert!(answer.functions.is_empty());
    let text = messages(&answer);
    assert!(
        text.contains("app::Counter::bump: std::process 모듈을 다른 이름으로"),
        "{text}"
    );
    // Not refused: `process::{self}` keeps the module's name, and a
    // variable called `process` in a negation `!(...)` is not a macro
    // argument.
    for code in [
        "use std::process::{self};\nfn total(xs: &[f64]) -> f64 {\n    if xs.is_empty() { process::exit(1) }\n    xs[0]\n}",
        "fn total(xs: &[f64]) -> f64 {\n    let process = xs[0];\n    if !(process > 0.0) { return 0.0 }\n    process\n}",
    ] {
        let answer = read_with(&s, &["app::total"], &format!("```rust\n{code}\n```"));
        assert!(answer.problems.is_empty(), "{code}\n{}", messages(&answer));
        assert_eq!(answer.functions.len(), 1, "{code}");
    }
}

#[test]
fn reports_missing_and_unasked_functions_and_other_items() {
    let s = skeleton();
    let answer = read_with(
        &s,
        &["app::total", "app::Counter::bump"],
        "```rust\nfn total(xs: &[f64]) -> f64 { xs[0] }\nimpl Counter { pub fn new() -> Self { Counter { n: 1.0 } } }\nmod sneaky {}\n```",
    );
    let text = messages(&answer);
    assert!(
        text.contains("app::Counter::bump: 응답에 이 함수가 없습니다"),
        "{text}"
    );
    assert!(
        text.contains("app::Counter::new: 규칙이 쓴 함수라 바꿀 수 없습니다"),
        "{text}"
    );
    assert!(text.contains("받지 않습니다: mod"), "{text}");
    assert_eq!(answer.functions.len(), 1);
    let answer = read_with(&s, &["app::total"], "no code at all");
    assert!(messages(&answer).contains("Rust로 읽지 못했습니다"));
    let answer = read_with(
        &s,
        &["app::total"],
        "```rust\nfn total(xs: &[f64]) -> f64 {\n```",
    );
    assert!(messages(&answer).contains("Rust로 읽지 못했습니다"));
}

#[test]
fn blocks_name_their_module() {
    let s = skeleton();
    let wanted: BTreeSet<String> = ["app::total".to_string()].into();
    let ask = Ask {
        skeleton: &s,
        default_module: None,
        wanted: &wanted,
        require_all: false,
    };
    let answer = read(
        &ask,
        "```rust\n// file: src/app.rs\nfn total(xs: &[f64]) -> f64 { xs[1] }\n```\n```rust\n// file: src/other.rs\nfn x() {}\n```\n```rust\nfn y() {}\n```",
    );
    assert_eq!(answer.functions.len(), 1);
    let text = messages(&answer);
    assert!(
        text.contains("크레이트에 없는 모듈입니다: src/other.rs"),
        "{text}"
    );
    assert!(
        text.contains("`// file: src/<모듈>.rs`가 없습니다"),
        "{text}"
    );
    assert_eq!(
        blocks("a\n```ts\nx\n```\n```rs\ny\n```"),
        vec![Block {
            module: None,
            code: "y\n".into()
        }]
    );
}

/// The skeleton of the Python fixture `flow`: `util::write` writes a file
/// (`path.write_text`), `util::total` does not.
fn python_skeleton() -> Skeleton {
    let ir = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/py/flow/ir.json"),
    )
    .unwrap();
    let s = skeleton::generate(&Program::from_json(&ir).unwrap(), "flow");
    assert!(s.is_python());
    s
}

/// The answer for one Python slot: its signature with `body`.
fn python_answer(s: &Skeleton, id: &str, body: &str) -> Answer {
    let slot = s.slots.iter().find(|slot| slot.id == id).unwrap();
    let signature = slot.signature.as_deref().unwrap();
    let wanted: BTreeSet<String> = [id.to_string()].into();
    read(
        &Ask {
            skeleton: s,
            default_module: Some("util"),
            wanted: &wanted,
            require_all: true,
        },
        &format!("```rust\n{signature} {{\n    {body}\n}}\n```\n"),
    )
}

#[test]
fn python_answers_use_no_std_process_at_all() {
    let s = python_skeleton();
    for body in [
        "std::process::exit(1)",
        "use std::process; process::exit(1)",
        "use std::process::exit; exit(1)",
        "use std::{process}; process::abort()",
        "::std::process::exit(2)",
        // Not an exit item: TypeScript's rule refuses it too, but the
        // Python rule must name it as well.
        "let _ = std::process::id(); unreachable!()",
    ] {
        let answer = python_answer(&s, "util::total", body);
        assert!(
            messages(&answer).contains("Python 변환에서는 std::process를 쓸 수 없습니다"),
            "{body}: {}",
            messages(&answer)
        );
        assert!(answer.functions.is_empty(), "{body}");
    }
    // The runtime's exit, and `py` as a path root, are fine.
    let answer = python_answer(&s, "util::total", "py::sys::exit(1)");
    assert!(answer.problems.is_empty(), "{}", messages(&answer));
    assert_eq!(answer.functions.len(), 1);
}

#[test]
fn python_file_writes_follow_the_original() {
    let s = python_skeleton();
    for (body, expect) in [
        (
            "let _ = py::Path::new(\"x\").write_text(\"y\", None); unreachable!()",
            "원본 Python 함수가 파일을 쓰지 않으므로 파일을 쓸 수 없습니다: write_text",
        ),
        (
            "let _ = py::TextIO::open(\"x\", \"w\", None, None); unreachable!()",
            "읽기 전용으로 확인되지 않는 open은 쓸 수 없습니다",
        ),
        (
            "let _ = py::TextIO::open(\"x\", \"a+\", None, None); unreachable!()",
            "읽기 전용으로 확인되지 않는 open은 쓸 수 없습니다",
        ),
        (
            "std::fs::write(\"x\", \"y\").ok(); unreachable!()",
            "파일 시스템(std::fs, std::os::*::fs)은 쓸 수 없습니다",
        ),
    ] {
        let answer = python_answer(&s, "util::total", body);
        assert!(
            messages(&answer).contains(expect),
            "{body}: {}",
            messages(&answer)
        );
    }
    // Reading is fine anywhere; writing where the original writes.
    let answer = python_answer(
        &s,
        "util::total",
        "let _ = py::TextIO::open(\"x\", \"r\", Some(\"utf-8\"), None); unreachable!()",
    );
    assert!(answer.problems.is_empty(), "{}", messages(&answer));
    let write = s
        .slots
        .iter()
        .find(|slot| slot.id == "util::write")
        .unwrap();
    assert!(write.writes_files);
    let answer = python_answer(&s, "util::write", "unreachable!()");
    assert!(answer.problems.is_empty(), "{}", messages(&answer));
    let answer = python_answer(
        &s,
        "util::write",
        "let _ = py::Path::new(\"x\").write_text(\"y\", Some(\"utf-8\")); unreachable!()",
    );
    assert!(answer.problems.is_empty(), "{}", messages(&answer));
}

/// A project method, call, field or local named `open` is not the
/// runtime's `open`: only a path segment `::open` reaches it.
#[test]
fn python_open_that_is_not_the_runtime_is_taken() {
    let s = python_skeleton();
    for (id, body) in [
        ("util::Shop::open", "self.opened += 1;"),
        ("util::open_twice", "shop.open(); shop.open(); shop.opened"),
        (
            "util::total",
            "let open = xs.len() as i64; struct Door { open: bool } let d = Door { open: open > 0 }; if d.open { open } else { 0 }",
        ),
    ] {
        let slot = s.slots.iter().find(|slot| slot.id == id).unwrap();
        assert!(!slot.writes_files, "{id}");
        let answer = if id == "util::Shop::open" {
            // A method: its signature inside the class's impl block.
            let signature = slot.signature.as_deref().unwrap();
            let wanted: BTreeSet<String> = [id.to_string()].into();
            read(
                &Ask {
                    skeleton: &s,
                    default_module: Some("util"),
                    wanted: &wanted,
                    require_all: true,
                },
                &format!(
                    "```rust\nimpl Shop {{\n    {signature} {{\n        {body}\n    }}\n}}\n```\n"
                ),
            )
        } else {
            python_answer(&s, id, body)
        };
        assert!(answer.problems.is_empty(), "{id}: {}", messages(&answer));
    }
    // Every way to the runtime's open still goes through `TextIO::open`
    // (a renamed `TextIO` is refused on its own).
    for body in [
        "let m = \"w\"; let _ = py::TextIO::open(\"x\", m, None, None); unreachable!()",
        "let f = py::TextIO::open; let _ = f(\"x\", \"w\", None, None); unreachable!()",
        "let _ = <py::TextIO>::open(\"x\", \"w\", None, None); unreachable!()",
    ] {
        let answer = python_answer(&s, "util::total", body);
        assert!(
            messages(&answer).contains("읽기 전용으로 확인되지 않는 open은 쓸 수 없습니다"),
            "{body}: {}",
            messages(&answer)
        );
    }
}

#[test]
fn typescript_problems_still_name_typescript() {
    let s = skeleton();
    let answer = read_with(
        &s,
        &["app::total"],
        "```rust\nfn total(xs: &[f64]) -> f64 { js::write_file(\"x\", \"y\").ok(); xs[0] }\n```\n",
    );
    assert!(
        messages(&answer).contains("원본 TypeScript 함수가 파일을 쓰지 않으므로"),
        "{}",
        messages(&answer)
    );
    // `std::process::exit` stays allowed for TypeScript.
    let answer = read_with(
        &s,
        &["app::total"],
        "```rust\nfn total(xs: &[f64]) -> f64 { if xs.is_empty() { std::process::exit(1) } xs[0] }\n```\n",
    );
    assert!(answer.problems.is_empty(), "{}", messages(&answer));
}

#[test]
fn python_answers_keep_the_signature_and_leave_no_todo() {
    let s = python_skeleton();
    let slot = s
        .slots
        .iter()
        .find(|slot| slot.id == "util::total")
        .unwrap();
    let signature = slot.signature.as_deref().unwrap();
    // The same function with a parameter type of its own.
    let changed = signature.replacen("(xs: &[i64])", "(xs: Vec<i64>)", 1);
    assert_ne!(changed, signature, "{signature}");
    let wanted: BTreeSet<String> = ["util::total".to_string()].into();
    let answer = read(
        &Ask {
            skeleton: &s,
            default_module: Some("util"),
            wanted: &wanted,
            require_all: true,
        },
        &format!("```rust\n{changed} {{\n    0\n}}\n```\n"),
    );
    assert!(answer.functions.is_empty());
    assert!(
        messages(&answer).contains("util::total: 시그니처가 뼈대와 다릅니다"),
        "{}",
        messages(&answer)
    );
    let answer = python_answer(&s, "util::total", "todo!()");
    assert!(answer.functions.is_empty());
    assert!(
        messages(&answer).contains("todo!로 남긴 본문은 받지 않습니다"),
        "{}",
        messages(&answer)
    );
}

/// The forms that passed the literal-only check: the mode in a variable,
/// a raw literal, `open` as a value, a built string, `concat!`, an escaped
/// literal; and the runtime's write functions by name.
#[test]
fn python_file_writes_are_refused_by_name_whatever_the_mode() {
    let s = python_skeleton();
    for body in [
        "let m = \"w\"; let _ = py::TextIO::open(\"x\", m, None, None); unreachable!()",
        "let _ = py::TextIO::open(\"x\", r\"w\", None, None); unreachable!()",
        "let _ = py::TextIO::open(\"x\", r#\"a\"#, None, None); unreachable!()",
        "let f = py::TextIO::open; let _ = f(\"x\", \"w\", None, None); unreachable!()",
        "let _ = [\"x\"].iter().map(|p| (py::TextIO::open)(p, \"r\", None, None)); unreachable!()",
        "let _ = py::TextIO::open(\"x\", &\"w\".to_string(), None, None); unreachable!()",
        "let _ = py::TextIO::open(\"x\", concat!(\"w\"), None, None); unreachable!()",
        "let _ = py::TextIO::open(\"x\", \"\\x77\", None, None); unreachable!()",
        "let _ = py::TextIO::open(\"x\"); unreachable!()",
    ] {
        let answer = python_answer(&s, "util::total", body);
        assert!(
            messages(&answer).contains("읽기 전용으로 확인되지 않는 open은 쓸 수 없습니다"),
            "{body}: {}",
            messages(&answer)
        );
        assert!(answer.functions.is_empty(), "{body}");
    }
    let answer = python_answer(
        &s,
        "util::total",
        "let _ = py::Path::new(\"x\").write_bytes(b\"y\"); unreachable!()",
    );
    assert!(
        messages(&answer).contains("파일을 쓸 수 없습니다: write_bytes"),
        "{}",
        messages(&answer)
    );
    // A read-only mode literal, plain or raw, is fine.
    for body in [
        "let _ = py::TextIO::open(\"x\", \"r\", Some(\"utf-8\"), None); unreachable!()",
        "let _ = py::TextIO::open(\"x\", r\"rt\", None, Some(\"\")); unreachable!()",
    ] {
        let answer = python_answer(&s, "util::total", body);
        assert!(answer.problems.is_empty(), "{body}: {}", messages(&answer));
    }
}

/// Every way into the file system the reviews found (PR #11, #13, #14 and
/// #16), reads included, and the other spellings of the same paths. Model
/// code may not use `std::fs` or `std::os::*::fs` at all: files go
/// through the runtime.
const FS_FORMS: &[&str] = &[
    // PR #13 review: renamed imports.
    "use std::fs::File as F; let _ = F::create(\"x\");",
    "use std::fs::{write as w}; let _ = w(\"x\", \"y\");",
    "use std::fs::File as F; let _ = F::options().write(true).create(true).open(\"x\");",
    // The PR #14 list: module renames, globs, groups, aliases.
    "use std::fs::{self as Fs}; let _ = Fs::write(\"x\", \"y\");",
    "use std::fs as Fs; let _ = Fs::write(\"x\", \"y\");",
    "use std::fs::*; let _ = write(\"x\", \"y\");",
    "use std::fs::{rename, copy}; let _ = rename(\"x\", \"y\"); let _ = copy(\"x\", \"y\");",
    "type F = std::fs::File; let _ = F::create(\"x\");",
    "let _ = <std::fs::File>::create(\"x\");",
    // PR #16 review: a builder and a trait impl on File.
    "let _ = std::fs::DirBuilder::new().recursive(true).create(\"x\");",
    "trait Mk { fn mk(p: &str) -> Self; } impl Mk for std::fs::File { fn mk(p: &str) -> Self { Self::create(p).unwrap() } } let _ = <std::fs::File as Mk>::mk(\"x\");",
    // Plain paths, reads included.
    "std::fs::write(\"x\", \"y\").ok();",
    "let _ = std::fs::read_to_string(\"x\");",
    "let _ = std::fs::File::open(\"x\");",
    "use std::fs::File; let _ = File::open(\"x\");",
    "use std::fs::read_to_string as read; let _ = read(\"x\");",
    // Other spellings of the same module.
    "use std::fs;",
    "use std::{fs}; let _ = fs::write(\"x\", \"y\");",
    "use std::{fs as f}; let _ = f::write(\"x\", \"y\");",
    "use std::{self as s}; let _ = s::fs::write(\"x\", \"y\");",
    "let _ = ::std::fs::write(\"x\", \"y\");",
    "let _ = std::r#fs::write(\"x\", \"y\");",
    "let _ = std::os::unix::fs::symlink(\"x\", \"y\");",
    "use std::os::unix::fs::OpenOptionsExt as _;",
    "let _ = format!(\"{:?}\", std::fs::read(\"x\"));",
];

const FS_REFUSED: &str = "파일 시스템(std::fs, std::os::*::fs)은 쓸 수 없습니다";

#[test]
fn python_answers_use_no_file_system_even_where_the_original_writes() {
    let s = python_skeleton();
    for id in ["util::total", "util::write"] {
        for form in FS_FORMS {
            let answer = python_answer(&s, id, &format!("{form} unreachable!()"));
            assert!(
                messages(&answer).contains(FS_REFUSED),
                "{id}: {form}: {}",
                messages(&answer)
            );
            assert!(answer.functions.is_empty(), "{id}: {form}");
        }
    }
}

#[test]
fn typescript_answers_use_no_file_system_either() {
    let s = skeleton();
    for form in FS_FORMS {
        let answer = read_with(
            &s,
            &["app::total"],
            &format!("```rust\nfn total(xs: &[f64]) -> f64 {{ {form} xs[0] }}\n```\n"),
        );
        assert!(
            messages(&answer).contains(FS_REFUSED),
            "{form}: {}",
            messages(&answer)
        );
    }
}

/// In a function whose original writes no file, the runtime's writes are
/// refused, and so is every way to give `TextIO` another name (whose
/// `::open` the check would then not see): `use ... as`, `type`, an `impl`
/// on it (`Self::open`). A function whose original writes keeps them.
#[test]
fn python_runtime_writes_and_textio_renames_follow_the_original() {
    let s = python_skeleton();
    for (body, expect) in [
        (
            "let _ = py::Path::new(\"x\").write_text(\"y\", None);",
            "파일을 쓸 수 없습니다: write_text",
        ),
        (
            "let _ = py::Path::new(\"x\").write_bytes(b\"y\");",
            "파일을 쓸 수 없습니다: write_bytes",
        ),
        (
            "let _ = <py::TextIO>::open(\"x\", \"w\", None, None);",
            "읽기 전용으로 확인되지 않는 open",
        ),
        (
            "let _ = <py::TextIO as Clone>::open(\"x\", \"w\", None, None);",
            "읽기 전용으로 확인되지 않는 open",
        ),
        (
            "use crate::py::TextIO as T; let _ = T::open(\"x\", \"r\", None, None);",
            "TextIO를 다른 이름으로",
        ),
        (
            "use crate::py::{TextIO as T}; let _ = T::open(\"x\", \"r\", None, None);",
            "TextIO를 다른 이름으로",
        ),
        (
            "type T = py::TextIO; let _ = T::open(\"x\", \"r\", None, None);",
            "TextIO를 다른 이름으로",
        ),
        (
            "trait Mk { fn mk() -> Self; } impl Mk for py::TextIO { fn mk() -> Self { Self::open(\"x\", \"w\", None, None).unwrap() } }",
            "TextIO를 다른 이름으로",
        ),
    ] {
        let answer = python_answer(&s, "util::total", &format!("{body} unreachable!()"));
        assert!(
            messages(&answer).contains(expect),
            "{body}: {}",
            messages(&answer)
        );
        let answer = python_answer(&s, "util::write", &format!("{body} unreachable!()"));
        assert!(answer.problems.is_empty(), "{body}: {}", messages(&answer));
    }
}

#[test]
fn typescript_runtime_writes_follow_the_original() {
    let s = skeleton();
    for code in [
        "fn total(xs: &[f64]) -> f64 { js::write_file(\"x\", \"y\").ok(); xs[0] }",
        "fn total(xs: &[f64]) -> f64 { use crate::js::write_file as w; w(\"x\", \"y\").ok(); xs[0] }",
        "fn total(xs: &[f64]) -> f64 { let f = js::write_file; f(\"x\", \"y\").ok(); xs[0] }",
    ] {
        let answer = read_with(&s, &["app::total"], &format!("```rust\n{code}\n```\n"));
        assert!(
            messages(&answer).contains(
                "원본 TypeScript 함수가 파일을 쓰지 않으므로 파일을 쓸 수 없습니다: write_file"
            ),
            "{code}: {}",
            messages(&answer)
        );
    }
}

/// The skeleton of the Python fixture `opens`: a classmethod `open`, a
/// module function `open` and a project class `File`, none of which
/// writes a file.
fn opens_skeleton() -> Skeleton {
    let ir = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/py/opens/ir.json"),
    )
    .unwrap();
    skeleton::generate(&Program::from_json(&ir).unwrap(), "opens")
}

/// The answer for one slot of `module`: its signature with `body`, inside
/// `impl <class>` for a method.
fn slot_answer(s: &Skeleton, module: &str, id: &str, class: Option<&str>, body: &str) -> Answer {
    let slot = s.slots.iter().find(|slot| slot.id == id).unwrap();
    assert!(!slot.writes_files, "{id}");
    let signature = slot.signature.as_deref().unwrap();
    let wanted: BTreeSet<String> = [id.to_string()].into();
    let function = format!("{signature} {{\n    {body}\n}}");
    let code = match class {
        Some(class) => format!("impl {class} {{\n{function}\n}}"),
        None => function,
    };
    read(
        &Ask {
            skeleton: s,
            default_module: Some(module),
            wanted: &wanted,
            require_all: true,
        },
        &format!("```rust\n{code}\n```\n"),
    )
}

/// Only an `open` after `TextIO` is the runtime's: a classmethod
/// `Ledger::open`, a module function `storage::open` and `Self::open` in a
/// project type's `impl` are taken in functions that write nothing, and so
/// is a type alias of the project class `File`.
#[test]
fn python_open_of_a_project_type_or_module_is_taken() {
    let s = opens_skeleton();
    for (module, id, class, body) in [
        (
            "main_py",
            "main_py::load",
            None,
            "let book = Ledger::open(path); let other = storage::open(path); (book.entries.len() + other.reopen().entries.len()) as i64",
        ),
        ("storage", "storage::open", None, "Ledger::open(path)"),
        (
            "ledger",
            "ledger::Ledger::reopen",
            Some("Ledger"),
            "Self::open(&self.path)",
        ),
        (
            "storage",
            "storage::label",
            None,
            "type F = File; let g: &F = f; g.name.clone()",
        ),
        // A module, function and parameter named `fs` are renamed, so
        // calling them is no `fs::` path.
        ("fs_py", "fs_py::fs_", None, "fs_.to_uppercase()"),
        (
            "main_py",
            "main_py::main",
            None,
            "let _ = crate::fs_py::fs_(\"b\"); 0",
        ),
    ] {
        let answer = slot_answer(&s, module, id, class, body);
        assert!(answer.problems.is_empty(), "{id}: {}", messages(&answer));
        assert_eq!(answer.functions.len(), 1, "{id}");
    }
}
