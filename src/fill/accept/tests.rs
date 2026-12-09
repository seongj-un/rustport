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
            "파일 시스템 모듈(std::fs, std::os::*::fs)은 쓸 수 없습니다",
        ),
        (
            "fn total(xs: &[f64]) -> f64 { js::rt_write_file(\"x\", \"y\").ok(); xs[0] }",
            "파일을 바꾸는 런타임 함수를 쓸 수 없습니다: rt_write_file",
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
        "```rust\nfn save(path: &str) {\n    if js::rt_write_file(path, \"x\").is_err() { std::process::exit(1); }\n}\n```",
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

/// Every way to a runtime function that changes files the reviews found,
/// now one name each: a path, a renamed or aliased type, an associated type
/// (PR #18 review), an `impl` on the runtime type, the function as a value
/// (PR #11 review), a method call and a call through the type.
const PY_WRITE_FORMS: &[(&str, &str)] = &[
    (
        "let _ = py::TextIO::rt_open_write(\"x\", \"w\", None, None);",
        "rt_open_write",
    ),
    (
        "let _ = py::TextIO::rt_open_write(\"x\", \"a\", None, None);",
        "rt_open_write",
    ),
    (
        "let _ = py::Path::new(\"x\").rt_write_text(\"y\", None);",
        "rt_write_text",
    ),
    (
        "let _ = py::Path::new(\"x\").rt_mkdir(true, true);",
        "rt_mkdir",
    ),
    (
        "let _ = py::Path::rt_write_text(&py::Path::new(\"x\"), \"y\", None);",
        "rt_write_text",
    ),
    (
        "trait H { type T; } impl H for () { type T = py::TextIO; } let _ = <() as H>::T::rt_open_write(\"x\", \"w\", None, None);",
        "rt_open_write",
    ),
    (
        "use crate::py::TextIO as T; let _ = T::rt_open_write(\"x\", \"w\", None, None);",
        "rt_open_write",
    ),
    (
        "use crate::py::{TextIO as T}; let _ = T::rt_open_write(\"x\", \"x\", None, None);",
        "rt_open_write",
    ),
    (
        "type T = py::TextIO; let _ = T::rt_open_write(\"x\", \"w\", None, None);",
        "rt_open_write",
    ),
    (
        "trait Mk { fn mk() -> Self; } impl Mk for py::TextIO { fn mk() -> Self { Self::rt_open_write(\"x\", \"w\", None, None).unwrap() } }",
        "rt_open_write",
    ),
    (
        "let f = py::TextIO::rt_open_write; let _ = f(\"x\", \"w\", None, None);",
        "rt_open_write",
    ),
    (
        "let _ = [\"x\"].iter().map(|p| (py::TextIO::rt_open_write)(p, \"w\", None, None));",
        "rt_open_write",
    ),
    (
        "let _ = <py::TextIO>::rt_open_write(\"x\", \"w\", None, None);",
        "rt_open_write",
    ),
];

/// In a function whose original changes no file, every runtime function
/// that changes files is refused by name, however it is reached; where the
/// original writes, all of them are taken.
#[test]
fn python_file_writes_follow_the_original() {
    let s = python_skeleton();
    let write = s
        .slots
        .iter()
        .find(|slot| slot.id == "util::write")
        .unwrap();
    assert!(write.writes_files);
    for (form, name) in PY_WRITE_FORMS {
        let answer = python_answer(&s, "util::total", &format!("{form} unreachable!()"));
        assert!(
            messages(&answer).contains(&format!(
                "원본 Python 함수가 파일을 바꾸지 않으므로 파일을 바꾸는 런타임 함수를 쓸 수 없습니다: {name}"
            )),
            "{form}: {}",
            messages(&answer)
        );
        assert!(answer.functions.is_empty(), "{form}");
        let answer = python_answer(&s, "util::write", &format!("{form} unreachable!()"));
        assert!(answer.problems.is_empty(), "{form}: {}", messages(&answer));
    }
    // Reading is fine anywhere: `open` only reads, so it is not checked.
    for body in [
        "let _ = py::TextIO::open(\"x\", Some(\"utf-8\"), None); unreachable!()",
        "let _ = <py::TextIO>::open(\"x\", None, Some(\"\")); unreachable!()",
        "let f = py::TextIO::open; let _ = f(\"x\", None, None); unreachable!()",
        "let _ = py::Path::new(\"x\").read_text(None); unreachable!()",
        "let _ = std::path::Path::new(\"x\").metadata(); unreachable!()",
    ] {
        let answer = python_answer(&s, "util::total", body);
        assert!(answer.problems.is_empty(), "{body}: {}", messages(&answer));
    }
}

/// The names of the other language's runtime, and the old runtime names,
/// are project names like any other: a Python helper `write_file`, a
/// `write_text` or `writeText` method (PR #18 review) are taken in
/// functions that change no file.
#[test]
fn runtime_write_names_are_per_language() {
    let s = python_skeleton();
    for body in [
        "fn write_file(x: &[f64]) -> i64 { x.len() as i64 } write_file(xs)",
        "struct W; impl W { fn write_text(&self) -> i64 { 1 } } W.write_text()",
        "let rt_append_file = 1; let rt_write_file = 2; rt_append_file + rt_write_file",
    ] {
        let answer = python_answer(&s, "util::total", body);
        assert!(answer.problems.is_empty(), "{body}: {}", messages(&answer));
    }
    let s = skeleton();
    for code in [
        "fn total(xs: &[f64]) -> f64 { struct W; impl W { fn write_text(&self) -> f64 { 1.0 } } W.write_text() + xs[0] }",
        "fn total(xs: &[f64]) -> f64 { let rt_open_write = 1.0; let rt_write_text = 2.0; rt_open_write + rt_write_text + xs[0] }",
    ] {
        let answer = read_with(&s, &["app::total"], &format!("```rust\n{code}\n```\n"));
        assert!(answer.problems.is_empty(), "{code}: {}", messages(&answer));
    }
}
/// A project method, call, field or local named `open` is taken: nothing
/// named `open` changes files (the runtime's `open` only reads).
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
}

#[test]
fn typescript_problems_still_name_typescript() {
    let s = skeleton();
    let answer = read_with(
        &s,
        &["app::total"],
        "```rust\nfn total(xs: &[f64]) -> f64 { js::rt_write_file(\"x\", \"y\").ok(); xs[0] }\n```\n",
    );
    assert!(
        messages(&answer).contains("원본 TypeScript 함수가 파일을 바꾸지 않으므로"),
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

const FS_REFUSED: &str = "파일 시스템 모듈(std::fs, std::os::*::fs)은 쓸 수 없습니다";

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

#[test]
fn typescript_runtime_writes_follow_the_original() {
    let s = skeleton();
    for (code, name) in [
        (
            "fn total(xs: &[f64]) -> f64 { js::rt_write_file(\"x\", \"y\").ok(); xs[0] }",
            "rt_write_file",
        ),
        (
            "fn total(xs: &[f64]) -> f64 { js::rt_append_file(\"x\", \"y\").ok(); xs[0] }",
            "rt_append_file",
        ),
        (
            "fn total(xs: &[f64]) -> f64 { js::rt_mkdir(\"x\", true).ok(); xs[0] }",
            "rt_mkdir",
        ),
        (
            "fn total(xs: &[f64]) -> f64 { use crate::js::rt_write_file as w; w(\"x\", \"y\").ok(); xs[0] }",
            "rt_write_file",
        ),
        (
            "fn total(xs: &[f64]) -> f64 { use crate::js::*; rt_mkdir(\"x\", false).ok(); xs[0] }",
            "rt_mkdir",
        ),
        (
            "fn total(xs: &[f64]) -> f64 { let f = js::rt_append_file; f(\"x\", \"y\").ok(); xs[0] }",
            "rt_append_file",
        ),
    ] {
        let answer = read_with(&s, &["app::total"], &format!("```rust\n{code}\n```\n"));
        assert!(
            messages(&answer).contains(&format!(
                "원본 TypeScript 함수가 파일을 바꾸지 않으므로 파일을 바꾸는 런타임 함수를 쓸 수 없습니다: {name}"
            )),
            "{code}: {}",
            messages(&answer)
        );
    }
}

/// `fs.writeSync` to standard output or error writes no file (issue #29):
/// a function whose original only does that may not use the `rt_`
/// functions either.
#[test]
fn write_sync_to_standard_streams_writes_no_file() {
    let program = PROGRAM.replace(
        "function total(xs: number[]): number { return 0; }",
        "function total(xs: number[]): number { writeSync(1, String(xs)); writeSync(process.stderr.fd, String(xs)); return 0; }",
    );
    assert_ne!(program, PROGRAM);
    let s = skeleton::generate(&Program::from_json(&program).unwrap(), "app");
    let slot = s.slots.iter().find(|slot| slot.id == "app::total").unwrap();
    assert!(!slot.writes_files);
    let answer = read_with(
        &s,
        &["app::total"],
        "```rust\nfn total(xs: &[f64]) -> f64 { js::rt_write_file(\"x\", \"y\", None).ok(); xs[0] }\n```\n",
    );
    assert!(
        messages(&answer).contains(
            "원본 TypeScript 함수가 파일을 바꾸지 않으므로 파일을 바꾸는 런타임 함수를 쓸 수 없습니다: rt_write_file"
        ),
        "{}",
        messages(&answer)
    );
    // Standard output itself is taken.
    let answer = read_with(
        &s,
        &["app::total"],
        "```rust\nfn total(xs: &[f64]) -> f64 { js::stdout_write(\"x\"); js::stderr_write(\"y\"); xs[0] }\n```\n",
    );
    assert!(answer.problems.is_empty(), "{}", messages(&answer));
}

/// The permission bits the original gives must be in the answer, in any
/// base (issue #29); where the original gives none, `None` is fine.
#[test]
fn the_original_mode_reaches_the_rt_call() {
    let program = PROGRAM.replace(
        "writeFileSync(path, \\\"x\\\"); }",
        "writeFileSync(path, \\\"x\\\", { mode: 0o600 }); mkdirSync(path + \\\"d\\\", { mode: 448 }); }",
    );
    assert_ne!(program, PROGRAM);
    let s = skeleton::generate(&Program::from_json(&program).unwrap(), "app");
    for (body, missing) in [
        (
            "js::rt_write_file(path, \"x\", None).ok(); js::rt_mkdir(&format!(\"{path}d\"), false, None).ok();",
            vec!["0o600", "0o700"],
        ),
        (
            "js::rt_write_file(path, \"x\", Some(0o600)).ok(); js::rt_mkdir(&format!(\"{path}d\"), false, None).ok();",
            vec!["0o700"],
        ),
        (
            "js::rt_write_file(path, \"x\", Some(384)).ok(); js::rt_mkdir(&format!(\"{path}d\"), false, Some(0x1c0_u32)).ok();",
            vec![],
        ),
    ] {
        let answer = read_with(
            &s,
            &["app::save"],
            &format!("```rust\nfn save(path: &str) {{ {body} }}\n```\n"),
        );
        let text = messages(&answer);
        let refused: Vec<&str> = ["0o600", "0o700"]
            .into_iter()
            .filter(|m| text.contains(&format!("권한 {m}를 주는데 응답에 그 값이 없습니다")))
            .collect();
        assert_eq!(refused, missing, "{body}: {text}");
    }
    // Issue #31: the value counts only as an `rt_` call's argument, not
    // anywhere in the function.
    let answer = read_with(
        &s,
        &["app::save"],
        "```rust\nfn save(path: &str) { let unused = (0o600, 448); js::rt_write_file(path, \"x\", None).ok(); js::rt_mkdir(&format!(\"{path}d\"), false, None).ok(); }\n```\n",
    );
    let text = messages(&answer);
    assert!(
        text.contains("권한 0o600를 주는데") && text.contains("권한 0o700를 주는데"),
        "{text}"
    );
    // The fixture's `save` without a mode: no mode is asked for.
    let answer = read_with(
        &skeleton(),
        &["app::save"],
        "```rust\nfn save(path: &str) { js::rt_write_file(path, \"x\", None).ok(); }\n```\n",
    );
    assert!(answer.problems.is_empty(), "{}", messages(&answer));
}

/// Issue #31: a mode the original gives by a constant's name needs that
/// name among the `rt_` call's arguments.
#[test]
fn a_mode_given_by_a_constant_needs_the_constant() {
    let program = PROGRAM.replace(
        "writeFileSync(path, \\\"x\\\"); }",
        "writeFileSync(path, \\\"x\\\", { mode: FILE_MODE }); }",
    );
    assert_ne!(program, PROGRAM);
    let s = skeleton::generate(&Program::from_json(&program).unwrap(), "app");
    for (body, refused) in [
        ("js::rt_write_file(path, \"x\", None).ok();", true),
        (
            "let m = FILE_MODE; js::rt_write_file(path, \"x\", None).ok(); let _ = m;",
            true,
        ),
        (
            "js::rt_write_file(path, \"x\", Some(FILE_MODE)).ok();",
            false,
        ),
        (
            "js::rt_write_file(path, \"x\", Some(crate::perm::FILE_MODE)).ok();",
            false,
        ),
    ] {
        let answer = read_with(
            &s,
            &["app::save"],
            &format!("```rust\nfn save(path: &str) {{ {body} }}\n```\n"),
        );
        let text = messages(&answer);
        assert_eq!(
            text.contains("권한을 FILE_MODE로 주는데 응답의 rt_ 호출 인자에 FILE_MODE가 없습니다"),
            refused,
            "{body}: {text}"
        );
    }
    let names = |s: &str| {
        original_mode_requirements(s, true)
            .1
            .into_iter()
            .collect::<Vec<_>>()
    };
    let py_names = |s: &str| {
        original_mode_requirements(s, false)
            .1
            .into_iter()
            .collect::<Vec<_>>()
    };
    assert_eq!(
        names("writeFileSync(p, d, { mode: FILE_MODE })"),
        ["FILE_MODE"]
    );
    assert_eq!(py_names("p.mkdir(mode=perm.DIR_MODE_2)"), ["DIR_MODE_2"]);
    // A type, an open mode in a variable, a number: no name.
    assert!(names("function f(mode: number, m: Mode, n: fs.Mode) {}").is_empty());
    assert!(py_names("open(p, mode=how)").is_empty());
    assert!(names("mkdirSync(d, { mode: 0o700 })").is_empty());
    // Digits alone are a number (`original_modes` reads it), not a name.
    assert!(names("writeFileSync(p, d, { mode: 384 })").is_empty());
    // Issue #35: TypeScript's camelCase name and shorthand.
    assert_eq!(
        names("writeFileSync(p, d, { mode: fileMode, flag: \"w\" })"),
        ["fileMode"]
    );
    assert_eq!(
        names("writeFileSync(p, d, { flag: \"w\", mode })"),
        ["mode"]
    );
    assert_eq!(names("mkdirSync(d, { mode, recursive: true })"), ["mode"]);
    assert_eq!(
        names("writeFileSync(p, d, { mode: opts.dirMode })"),
        ["dirMode"]
    );
    // Not a shorthand: a property read, a word that ends in `mode`.
    assert!(names("const m = o.mode, n = { encoding };").is_empty());
    assert!(names("{ filemode }").is_empty());
}

/// Issue #35 (Argus on PR #33): TypeScript gives a mode by a camelCase
/// name or the shorthand `{ mode }`, compared with the answer's names
/// without case or `_`; an options object passed whole needs its name or
/// every mode it gives.
#[test]
fn a_mode_by_a_camel_case_name_a_shorthand_or_an_options_object() {
    for (call, body, refused) in [
        (
            "{ mode: fileMode }",
            "js::rt_write_file(path, \"x\", Some(file_mode)).ok();",
            false,
        ),
        (
            "{ mode: fileMode }",
            "js::rt_write_file(path, \"x\", Some(0o600)).ok();",
            true,
        ),
        (
            "{ mode }",
            "js::rt_write_file(path, \"x\", Some(mode)).ok();",
            false,
        ),
        (
            "{ mode }",
            "js::rt_write_file(path, \"x\", None).ok();",
            true,
        ),
    ] {
        let program = PROGRAM.replace(
            "writeFileSync(path, \\\"x\\\"); }",
            &format!("writeFileSync(path, \\\"x\\\", {call}); }}"),
        );
        assert_ne!(program, PROGRAM);
        let s = skeleton::generate(&Program::from_json(&program).unwrap(), "app");
        let answer = read_with(
            &s,
            &["app::save"],
            &format!("```rust\nfn save(path: &str) {{ {body} }}\n```\n"),
        );
        let text = messages(&answer);
        assert_eq!(
            text.contains("응답의 rt_ 호출 인자에"),
            refused,
            "{call} {body}: {text}"
        );
    }
    // `OPTS` passed whole, defined outside the function.
    let program = PROGRAM
        .replace(
            "writeFileSync(path, \\\"x\\\"); }",
            "writeFileSync(path, \\\"x\\\", OPTS); }",
        )
        .replace(
            "\"items\": [\n",
            "\"items\": [\n      {\"item\": \"const\", \"name\": \"OPTS\", \"exported\": false, \"ty\": {\"kind\": \"object\", \"fields\": []}, \"literal\": null, \"mutated\": false,\n       \"snippet\": {\"span\": {\"line\": 9, \"column\": 1, \"end_line\": 9}, \"source\": \"const OPTS = { mode: 0o640 };\"}},\n",
        );
    let s = skeleton::generate(&Program::from_json(&program).unwrap(), "app");
    assert!(
        s.slots
            .iter()
            .any(|x| x.ts_name == "OPTS" && x.kind == SlotKind::Constant),
        "{:?}",
        s.slots
    );
    for (body, refused) in [
        ("js::rt_write_file(path, \"x\", None).ok();", true),
        ("js::rt_write_file(path, \"x\", Some(0o640)).ok();", false),
        (
            "js::rt_write_file(path, \"x\", Some(crate::app::opts().mode)).ok();",
            false,
        ),
    ] {
        let answer = read_with(
            &s,
            &["app::save"],
            &format!("```rust\nfn save(path: &str) {{ {body} }}\n```\n"),
        );
        let text = messages(&answer);
        assert_eq!(
            text.contains("넘기는 옵션 OPTS가 권한 0o640를 주는데"),
            refused,
            "{body}: {text}"
        );
    }
}

/// Issue #37 (Momus on PR #36): a mode name bound to a literal in the
/// original (`const mode = 0o600; ... { mode }`) is met by the literal or
/// by an answer name bound to it; a `mode` that is no option of a call
/// that makes a file (`const mode = append ? "a" : "w"`, `log({ mode })`)
/// asks for nothing; a local options object passed whole still does.
#[test]
fn a_mode_name_bound_to_a_literal_and_modes_that_are_no_permission() {
    for (code, body, refused) in [
        (
            "const mode = 0o600; writeFileSync(path, \\\"x\\\", { mode }); }",
            "js::rt_write_file(path, \"x\", Some(0o600)).ok();",
            false,
        ),
        (
            "const mode = 0o600; writeFileSync(path, \\\"x\\\", { mode }); }",
            "let mode = 0o600; js::rt_write_file(path, \"x\", Some(mode)).ok();",
            false,
        ),
        (
            "const mode = 0o600; writeFileSync(path, \\\"x\\\", { mode }); }",
            "let mode: u32 = 0o600; js::rt_write_file(path, \"x\", Some(mode)).ok();",
            false,
        ),
        (
            "const mode = 0o600; writeFileSync(path, \\\"x\\\", { mode }); }",
            "js::rt_write_file(path, \"x\", None).ok();",
            true,
        ),
        (
            "const mode = 0o600; writeFileSync(path, \\\"x\\\", { mode }); }",
            "let mode = 0o644; js::rt_write_file(path, \"x\", Some(mode)).ok();",
            true,
        ),
        (
            "const fileMode = PERM_FILE; writeFileSync(path, \\\"x\\\", { mode: fileMode }); }",
            "js::rt_write_file(path, \"x\", Some(PERM_FILE)).ok();",
            false,
        ),
        (
            "const append = path.endsWith(\\\".log\\\"); const mode = append ? \\\"a\\\" : \\\"w\\\"; writeFileSync(path, \\\"x\\\", { flag: mode }); }",
            "js::rt_write_file(path, \"x\", None).ok();",
            false,
        ),
        (
            "const mode = \\\"fast\\\"; log({ mode }); writeFileSync(path, \\\"x\\\"); }",
            "js::rt_write_file(path, \"x\", None).ok();",
            false,
        ),
        (
            "const opts = { mode: fileMode }; writeFileSync(path, \\\"x\\\", opts); }",
            "js::rt_write_file(path, \"x\", None).ok();",
            true,
        ),
        (
            "const opts = { mode: fileMode }; writeFileSync(path, \\\"x\\\", opts); }",
            "js::rt_write_file(path, \"x\", Some(file_mode)).ok();",
            false,
        ),
        // The original gives the literal itself; the answer binds it to a
        // name first.
        (
            "writeFileSync(path, \\\"x\\\", { mode: 0o600 }); }",
            "let m = 0o600; js::rt_write_file(path, \"x\", Some(m)).ok();",
            false,
        ),
        (
            "writeFileSync(path, \\\"x\\\", { mode: 0o600 }); }",
            "let m = 0o644; js::rt_write_file(path, \"x\", Some(m)).ok();",
            true,
        ),
    ] {
        let program = PROGRAM.replace("writeFileSync(path, \\\"x\\\"); }", code);
        assert_ne!(program, PROGRAM);
        let s = skeleton::generate(&Program::from_json(&program).unwrap(), "app");
        let answer = read_with(
            &s,
            &["app::save"],
            &format!("```rust\nfn save(path: &str) {{ {body} }}\n```\n"),
        );
        let text = messages(&answer);
        assert_eq!(
            text.contains("권한") && text.contains("응답"),
            refused,
            "{code} {body}: {text}"
        );
    }
    let names = |s: &str| {
        original_mode_requirements(s, true)
            .1
            .into_iter()
            .collect::<Vec<_>>()
    };
    assert!(
        names("const mode = append ? \"a\" : \"w\"; writeFileSync(p, d, { flag: mode })")
            .is_empty()
    );
    assert!(names("log({ mode }); writeFileSync(p, d)").is_empty());
    assert!(names("const m = { mode: fileMode }; writeFileSync(p, d)").is_empty());
    assert_eq!(
        names("const opts: Options = { mode: fileMode }; writeFileSync(p, d, opts)"),
        ["fileMode"]
    );
    assert_eq!(
        names("fs.mkdirSync(d, { recursive: true, mode })"),
        ["mode"]
    );
    // A module constant named `mode` that is no permission: its source
    // binds it (`mode = ...`), which gives no name to ask for.
    let program = PROGRAM
        .replace(
            "writeFileSync(path, \\\"x\\\"); }",
            "writeFileSync(path, \\\"x\\\", { flag: mode }); }",
        )
        .replace(
            "\"items\": [\n",
            "\"items\": [\n      {\"item\": \"const\", \"name\": \"mode\", \"exported\": false, \"ty\": {\"kind\": \"string\"}, \"literal\": null, \"mutated\": false,\n       \"snippet\": {\"span\": {\"line\": 9, \"column\": 1, \"end_line\": 9}, \"source\": \"const mode = useAppend ? \\\"a\\\" : \\\"w\\\";\"}},\n",
        );
    let s = skeleton::generate(&Program::from_json(&program).unwrap(), "app");
    assert!(
        s.slots
            .iter()
            .any(|x| x.ts_name == "mode" && x.kind == SlotKind::Constant),
        "{:?}",
        s.slots
    );
    let answer = read_with(
        &s,
        &["app::save"],
        "```rust\nfn save(path: &str) { js::rt_write_file(path, \"x\", None).ok(); }\n```\n",
    );
    assert!(answer.problems.is_empty(), "{}", messages(&answer));
}

/// PR #38 review (Momus): a local options object with the shorthand
/// `{ mode }`, alone or last, still asks for `mode`; a name bound to an
/// expression (`secret ? 0o600 : 0o644`) is met by the name or by every
/// literal and name in it; a `mode` outside the options argument (the
/// data, a state variable) asks for nothing.
#[test]
fn modes_in_local_objects_conditional_bindings_and_other_arguments() {
    for (code, body, refused) in [
        (
            "const opts = { mode }; writeFileSync(path, \\\"x\\\", opts); }",
            "js::rt_write_file(path, \"x\", None).ok();",
            true,
        ),
        (
            "const opts = { mode }; writeFileSync(path, \\\"x\\\", opts); }",
            "js::rt_write_file(path, \"x\", Some(mode)).ok();",
            false,
        ),
        (
            "const opts = { encoding: \\\"utf8\\\", mode }; writeFileSync(path, \\\"x\\\", opts); }",
            "js::rt_write_file(path, \"x\", None).ok();",
            true,
        ),
        (
            "const mode = secret ? 0o600 : 0o644; writeFileSync(path, \\\"x\\\", { mode }); }",
            "let mode = if secret { 0o600 } else { 0o644 }; js::rt_write_file(path, \"x\", Some(mode)).ok();",
            false,
        ),
        (
            "const mode = secret ? 0o600 : 0o644; writeFileSync(path, \\\"x\\\", { mode }); }",
            "js::rt_write_file(path, \"x\", Some(if secret { 0o600 } else { 0o644 })).ok();",
            false,
        ),
        (
            "const mode = secret ? 0o600 : 0o644; writeFileSync(path, \\\"x\\\", { mode }); }",
            "js::rt_write_file(path, \"x\", Some(0o600)).ok();",
            true,
        ),
        (
            "const mode = secret ? 0o600 : 0o644; writeFileSync(path, \\\"x\\\", { mode }); }",
            "let mode = 0o640; js::rt_write_file(path, \"x\", Some(mode)).ok();",
            true,
        ),
        (
            "const mode = secret ? 0o600 : 0o644; writeFileSync(path, \\\"x\\\", { mode }); }",
            "js::rt_write_file(path, \"x\", None).ok();",
            true,
        ),
        (
            "writeFileSync(path, JSON.stringify({ mode, count })); }",
            "js::rt_write_file(path, \"x\", None).ok();",
            false,
        ),
        (
            "let mode = 0; mode = 1; writeFileSync(path, \\\"x\\\"); }",
            "js::rt_write_file(path, \"x\", None).ok();",
            false,
        ),
        (
            "mkdirSync(path, 0o700); }",
            "js::rt_write_file(path, \"x\", None).ok();",
            true,
        ),
    ] {
        let program = PROGRAM.replace("writeFileSync(path, \\\"x\\\"); }", code);
        assert_ne!(program, PROGRAM);
        let s = skeleton::generate(&Program::from_json(&program).unwrap(), "app");
        let answer = read_with(
            &s,
            &["app::save"],
            &format!("```rust\nfn save(path: &str) {{ {body} }}\n```\n"),
        );
        let text = messages(&answer);
        assert_eq!(
            text.contains("권한") && text.contains("응답"),
            refused,
            "{code} {body}: {text}"
        );
    }
    let names = |s: &str| {
        original_mode_requirements(s, true)
            .1
            .into_iter()
            .collect::<Vec<_>>()
    };
    assert_eq!(
        names("const opts = { mode }; writeFileSync(p, d, opts)"),
        ["mode"]
    );
    assert_eq!(
        names("const opts = { encoding: \"utf8\", mode }; appendFileSync(p, d, opts)"),
        ["mode"]
    );
    assert!(names("writeFileSync(p, render({ mode: viewMode }))").is_empty());
    assert!(names("writeFileSync(p, JSON.stringify({ mode, count }), \"utf8\")").is_empty());
    let modes = |s: &str| {
        original_mode_requirements(s, true)
            .0
            .into_iter()
            .collect::<Vec<_>>()
    };
    assert!(modes("let mode = 0; writeFileSync(p, d); mode = 0o600;").is_empty());
    assert_eq!(modes("mkdirSync(d, 0o700)"), [0o700]);
    assert_eq!(
        modes("writeFileSync(p, \"0o777\", { mode: 0o640 })"),
        [0o640]
    );
    // What a name is bound to: every literal and name, strings skipped.
    let bound =
        mode_bindings("const mode = secret ? 0o600 : 0o644; const label = \"0o777\" + x.y;");
    assert_eq!(
        bound["mode"],
        Binding {
            literals: [0o600, 0o644].into(),
            names: ["secret".to_string()].into(),
        }
    );
    assert!(bound["label"].literals.is_empty());
    assert_eq!(bound["label"].names, ["y".to_string()].into());
}

/// Issue #39 (Momus and Argus on PR #38): a variable in the options place
/// that is bound to no object literal gives the mode by its name: a local
/// bound to a number or another expression (met by the name or by every
/// literal and name of the expression), and a parameter (met by the name
/// only). An encoding (`const enc = "utf8"`, `enc: BufferEncoding`),
/// `undefined` and a project constant (checked as an options constant)
/// ask for no name.
#[test]
fn option_variables_bound_to_no_object_literal() {
    let refused_text = |answer: &Answer| {
        let text = messages(answer);
        (text.contains("권한") && text.contains("응답"), text)
    };
    let local = |code: &str| {
        let program = PROGRAM.replace(r#"writeFileSync(path, \"x\"); }"#, code);
        assert_ne!(program, PROGRAM);
        skeleton::generate(&Program::from_json(&program).unwrap(), "app")
    };
    for (code, body, refused) in [
        (
            "const dirMode = 0o700; mkdirSync(path, dirMode); }",
            "js::rt_mkdir(path, None).ok();",
            true,
        ),
        (
            "const dirMode = 0o700; mkdirSync(path, dirMode); }",
            "js::rt_mkdir(path, Some(0o755)).ok();",
            true,
        ),
        (
            "const dirMode = 0o700; mkdirSync(path, dirMode); }",
            "js::rt_mkdir(path, Some(0o700)).ok();",
            false,
        ),
        (
            "const dirMode = 0o700; mkdirSync(path, dirMode); }",
            "let dir_mode = 0o700; js::rt_mkdir(path, Some(dir_mode)).ok();",
            false,
        ),
        (
            "const dirMode = 0o700; mkdirSync(path, dirMode); }",
            "let dir_mode = 0o755; js::rt_mkdir(path, Some(dir_mode)).ok();",
            true,
        ),
        (
            "const opts = secret ? { mode: 0o700 } : {}; mkdirSync(path, opts); }",
            "js::rt_mkdir(path, None).ok();",
            true,
        ),
        (
            "const opts = secret ? { mode: 0o700 } : {}; mkdirSync(path, opts); }",
            "js::rt_mkdir(path, if secret { Some(0o755) } else { None }).ok();",
            true,
        ),
        (
            "const opts = secret ? { mode: 0o700 } : {}; mkdirSync(path, opts); }",
            "js::rt_mkdir(path, if secret { Some(0o700) } else { None }).ok();",
            false,
        ),
        (
            "const opts = secret ? { mode: 0o700 } : {}; mkdirSync(path, opts); }",
            "let opts = if secret { Some(0o700) } else { None }; js::rt_mkdir(path, opts).ok();",
            false,
        ),
        // The condition is part of the mode: always 0o700 is no copy.
        (
            "const opts = secret ? { mode: 0o700 } : {}; mkdirSync(path, opts); }",
            "js::rt_mkdir(path, Some(0o700)).ok();",
            true,
        ),
        (
            r#"const opts = secret ? { mode: 0o600 } : {}; writeFileSync(path, \"x\", opts); }"#,
            "js::rt_write_file(path, \"x\", None).ok();",
            true,
        ),
        (
            r#"const opts = secret ? { mode: 0o600 } : {}; writeFileSync(path, \"x\", opts); }"#,
            "js::rt_write_file(path, \"x\", if secret { Some(0o600) } else { None }).ok();",
            false,
        ),
        (
            r#"const enc = \"utf8\"; writeFileSync(path, \"x\", enc); }"#,
            "js::rt_write_file(path, \"x\", None).ok();",
            false,
        ),
        (
            r#"writeFileSync(path, \"x\", undefined); }"#,
            "js::rt_write_file(path, \"x\", None).ok();",
            false,
        ),
        (
            "const opts = { recursive: true }; mkdirSync(path, opts); }",
            "js::rt_mkdir(path, None).ok();",
            false,
        ),
    ] {
        let answer = read_with(
            &local(code),
            &["app::save"],
            &format!("```rust\nfn save(path: &str) {{ {body} }}\n```\n"),
        );
        let (seen, text) = refused_text(&answer);
        assert_eq!(seen, refused, "{code} {body}: {text}");
    }
    // A parameter in the options place: `perm: number`, `enc: BufferEncoding`.
    let with_param = |param: &str, ty: &str, ts_ty: &str, call: &str| {
        let program = PROGRAM
            .replace(
                r#"{"name": "path", "ty": {"kind": "string"}, "optional": false, "rest": false, "default": null, "pattern": null, "mutated": false}]"#,
                &format!(
                    r#"{{"name": "path", "ty": {{"kind": "string"}}, "optional": false, "rest": false, "default": null, "pattern": null, "mutated": false}}, {{"name": "{param}", "ty": {{"kind": "{ty}"}}, "optional": false, "rest": false, "default": null, "pattern": null, "mutated": false}}]"#
                ),
            )
            .replace(
                r#"function save(path: string): void { writeFileSync(path, \"x\"); }"#,
                &format!("function save(path: string, {param}: {ts_ty}): void {{ {call}; }}"),
            );
        assert_eq!(program.matches(param).count(), 3, "{program}");
        skeleton::generate(&Program::from_json(&program).unwrap(), "app")
    };
    let perm = with_param("perm", "number", "number", "mkdirSync(path, perm)");
    for (body, refused) in [
        ("js::rt_mkdir(path, None).ok();", true),
        ("js::rt_mkdir(path, Some(0o755)).ok();", true),
        ("js::rt_mkdir(path, Some(0o700)).ok();", true),
        ("js::rt_mkdir(path, Some(perm as u32)).ok();", false),
    ] {
        let answer = read_with(
            &perm,
            &["app::save"],
            &format!("```rust\nfn save(path: &str, perm: f64) {{ {body} }}\n```\n"),
        );
        let (seen, text) = refused_text(&answer);
        assert_eq!(seen, refused, "perm {body}: {text}");
    }
    let enc = with_param(
        "enc",
        "string",
        "BufferEncoding",
        r#"writeFileSync(path, \"x\", enc)"#,
    );
    let answer = read_with(
        &enc,
        &["app::save"],
        "```rust\nfn save(path: &str, enc: &str) { js::rt_write_file(path, \"x\", None).ok(); }\n```\n",
    );
    let (seen, text) = refused_text(&answer);
    assert!(!seen, "enc: {text}");
    // A project constant passed whole is an options constant: its mode
    // alone meets it, with no other mode problem.
    let program = local(r#"writeFileSync(path, \"x\", OPTS); }"#);
    let constants = PROGRAM
        .replace(
            r#"writeFileSync(path, \"x\"); }"#,
            r#"writeFileSync(path, \"x\", OPTS); }"#,
        )
        .replace(
            "\"items\": [\n",
            "\"items\": [\n      {\"item\": \"const\", \"name\": \"OPTS\", \"exported\": false, \"ty\": {\"kind\": \"object\", \"fields\": []}, \"literal\": null, \"mutated\": false,\n       \"snippet\": {\"span\": {\"line\": 9, \"column\": 1, \"end_line\": 9}, \"source\": \"const OPTS = { mode: 0o640 };\"}},\n",
        );
    let with_constant = skeleton::generate(&Program::from_json(&constants).unwrap(), "app");
    for (s, refused) in [(&program, true), (&with_constant, false)] {
        let answer = read_with(
            s,
            &["app::save"],
            "```rust\nfn save(path: &str) { js::rt_write_file(path, \"x\", Some(0o640)).ok(); }\n```\n",
        );
        let (seen, text) = refused_text(&answer);
        assert_eq!(seen, refused, "OPTS: {text}");
    }
    // The variables and what they are bound to.
    let variables = |s: &str| {
        ts_option_variables(s)
            .into_iter()
            .map(|(name, values)| format!("{name}={}", values.join("|")))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        variables("const dirMode = 0o700; mkdirSync(d, dirMode)"),
        ["dirMode=0o700"]
    );
    // A statement may end at the line end, without `;`.
    assert_eq!(
        variables("let dirMode = 0o700\n  mkdirSync(d, dirMode)"),
        ["dirMode=0o700"]
    );
    assert_eq!(
        variables("const opts = secret ? { mode: 0o700 } : {};\nwriteFileSync(p, d, opts)"),
        ["opts=secret ? { mode: 0o700 } : {}"]
    );
    assert_eq!(
        variables("function f(d: string, perm: number) { mkdirSync(d, perm); mkdirSync(d, perm) }"),
        ["perm="]
    );
    // `mkdirSync` reads a string as a mode; a write call as an encoding.
    assert_eq!(
        variables("function f(d: string, m: string) { mkdirSync(d, m) }"),
        ["m="]
    );
    assert!(
        variables("function f(p: string, enc?: BufferEncoding) { appendFileSync(p, d, enc) }")
            .is_empty()
    );
    assert!(
        variables(
            "const o = { mode }; writeFileSync(p, d, o); writeFileSync(p, d, \"utf8\"); writeFileSync(p, d, undefined); const e = 'utf8'; writeFileSync(p, d, e)"
        )
        .is_empty()
    );
    assert_eq!(
        expression_binding("secret ? { mode: 0o700, flag: 1 } : {}"),
        Binding {
            literals: [0o700].into(),
            names: ["secret".to_string()].into(),
        }
    );
    assert_eq!(
        expression_binding("cond ? { mode: fileMode } : base"),
        Binding {
            literals: BTreeSet::new(),
            names: ["base", "cond", "fileMode"].map(String::from).into(),
        }
    );
}

#[test]
fn modes_are_read_from_the_original() {
    let modes = |s: &str| original_modes(s).into_iter().collect::<Vec<_>>();
    assert_eq!(modes("writeFileSync(p, d, { mode: 0o600 })"), [0o600]);
    assert_eq!(modes("p.mkdir(mode=0O700, parents=True)"), [0o700]);
    assert_eq!(modes("mkdirSync(d, { mode: 493 })"), [493]);
    assert_eq!(modes("mkdirSync(d, 0o755)"), [0o755]);
    assert!(modes("open(p, mode=\"w\")").is_empty());
    assert!(modes("if (mode == 3) {} const x = a.mode; mode: number").is_empty());
    assert_eq!(int_value("0o600u32"), Some(0o600));
    assert_eq!(int_value("0x1_C0"), Some(0x1c0));
    assert_eq!(int_value("384usize"), Some(384));
    assert_eq!(int_value("\"0o600\""), None);
    assert_eq!(int_value("1.5"), None);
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
