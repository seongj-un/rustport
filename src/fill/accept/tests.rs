use std::collections::BTreeSet;

use super::*;
use crate::ir::{self, Program};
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
       "file_modes": [{"call": "writeFileSync", "line": 2, "options": null, "mode": null}],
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

/// Issue #57: a slot whose Python code the frontend listed for the
/// runtime's `$` must call `py::re::search` or `py::re::match_`; other
/// slots need not.
#[test]
fn dollar_patterns_go_through_the_runtime_helpers() {
    let mut s = python_skeleton();
    let plain = "let re = regex::Regex::new(r\"^\\d+\\z\").unwrap(); let _ = re.is_match(\"1\"); unreachable!()";
    let answer = python_answer(&s, "util::total", plain);
    assert!(answer.problems.is_empty(), "{}", messages(&answer));
    for slot in s.slots.iter_mut().filter(|slot| slot.id == "util::total") {
        slot.regex_helper = true;
    }
    let answer = python_answer(&s, "util::total", plain);
    assert!(
        messages(&answer).contains("py::re::search(&re, text) or py::re::match_(&re, text)"),
        "{}",
        messages(&answer)
    );
    for body in [
        "let re = regex::Regex::new(r\"^\\d+\\z\").unwrap(); let _ = py::re::search(&re, \"1\"); unreachable!()",
        "if true { let _ = crate::py::re::match_(&RE, \"1\"); } unreachable!()",
    ] {
        let answer = python_answer(&s, "util::total", body);
        assert!(answer.problems.is_empty(), "{body}: {}", messages(&answer));
    }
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
        // Where the original writes, a runtime function is called where
        // it is named (issue #69: taken as a value, its calls and their
        // permission arguments are out of sight), and no `impl` block in
        // a body is for a type named by a path.
        let answer = python_answer(&s, "util::write", &format!("{form} unreachable!()"));
        let refused = if form.contains("let f = ") || form.contains("(py::TextIO::rt_open_write)(")
        {
            Some("파일을 바꾸는 런타임 함수는 이름을 쓴 그 자리에서 바로 불러야 합니다")
        } else if form.contains("impl Mk for py::TextIO") {
            Some("impl 블록을 둘 수 없습니다")
        } else {
            None
        };
        match refused {
            Some(message) => assert!(
                messages(&answer).contains(message),
                "{form}: {}",
                messages(&answer)
            ),
            None => assert!(answer.problems.is_empty(), "{form}: {}", messages(&answer)),
        }
    }
    // Issue #71: Python's permission argument is the runtime's to cap
    // (taken here whatever it is); a helper item still writes nothing.
    let answer = python_answer(
        &s,
        "util::write",
        "let _ = py::Path::new(\"d\").rt_mkdir(true, true, Some(0o700 | 0o002)); unreachable!()",
    );
    assert!(answer.problems.is_empty(), "{}", messages(&answer));
    let answer = read_with(
        &s,
        &[],
        "```rust\n// file: src/util.rs\nfn spill() {\n    let _ = py::TextIO::rt_open_write(\"x\", \"w\", None, None);\n}\n```\n",
    );
    assert!(
        messages(&answer).contains(
            "보조 함수, 보조 타입과 보조 메서드에서는 파일을 바꾸는 런타임 함수를 쓸 수 없습니다: rt_open_write"
        ),
        "{}",
        messages(&answer)
    );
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

/// TypeScript: a slot calls each runtime write function no more often than
/// the frontend recorded its original's calls (issue #69), and a mode the
/// frontend could not follow is refused (issue #43). Issue #71: the
/// permission argument itself is not read (the runtime's cap and compare
/// check the bits), so a missing mode, another literal, an operator or a
/// name of the answer's own is taken. `tests/ts_modes.rs` runs forms
/// through the real frontend.
#[test]
fn typescript_modes_are_compared_with_the_frontend_records() {
    let record = |call: &str, names: &[&str], literals: &[u64], parts: &[&str]| ir::FileMode {
        call: call.to_string(),
        line: 2,
        options: Some("opts".to_string()),
        mode: Some(ir::ModeSource {
            names: names.iter().map(|n| n.to_string()).collect(),
            literals: literals.to_vec(),
            parts: parts.iter().map(|n| n.to_string()).collect(),
            // The names are the function's locals.
            from: vec!["local".to_string()],
        }),
        in_function_literal: false,
        bound: None,
        target: None,
        folder: false,
    };
    let none = ir::FileMode {
        call: "writeFileSync".to_string(),
        line: 3,
        options: Some("enc".to_string()),
        mode: None,
        in_function_literal: false,
        bound: Some(0o666),
        target: None,
        folder: false,
    };
    let with = |records: Vec<ir::FileMode>| {
        let mut program = Program::from_json(PROGRAM).unwrap();
        for item in &mut program.modules[0].items {
            if let ir::Item::Function(f) = item
                && f.name == "save"
            {
                f.file_modes = records.clone();
            }
        }
        skeleton::generate(&program, "app")
    };
    // Issue #71: every permission argument is taken; the runtime's cap
    // and compare check the bits.
    let cases: &[(Vec<ir::FileMode>, &str)] = &[
        (
            vec![none.clone()],
            "js::rt_write_file(path, \"x\", None).ok();",
        ),
        (
            vec![record("writeFileSync", &[], &[0o600], &[])],
            "js::rt_write_file(path, \"x\", None).ok();",
        ),
        (
            vec![record("writeFileSync", &[], &[0o600], &[])],
            "js::rt_write_file(path, \"x\", Some(0x180)).ok();",
        ),
        (
            vec![record("mkdirSync", &["dirMode"], &[0o700], &[])],
            "let dir_mode = 0o755; js::rt_mkdir(path, false, Some(dir_mode)).ok();",
        ),
        (
            vec![record("mkdirSync", &["perm"], &[], &[])],
            "let perm = u32::from_str_radix(path, 8).unwrap(); js::rt_mkdir(path, false, Some(perm)).ok();",
        ),
        // Momus's review of PR #70: an optional `f64` mode converted.
        (
            vec![record("mkdirSync", &["opts"], &[0o700], &["secret"])],
            "let mode: Option<f64> = Some(0o700 as f64); js::rt_mkdir(path, false, mode.map(|m| m as u32)).ok();",
        ),
        (
            vec![record("mkdirSync", &["opts"], &[0o700], &["secret"])],
            "let mode: Option<f64> = None; js::rt_mkdir(path, false, match mode { Some(m) => Some(m as u32), None => None }).ok();",
        ),
        (
            vec![
                record("writeFileSync", &[], &[0o600], &[]),
                record("mkdirSync", &[], &[0o700], &[]),
                none.clone(),
            ],
            "js::rt_write_file(path, \"x\", None).ok(); js::rt_mkdir(path, false, None).ok();",
        ),
    ];
    let file_mode = || record("writeFileSync", &["FILE_MODE"], &[0o600], &[]);
    for body in [
        "js::rt_write_file(path, \"x\", Some(FILE_MODE | 0o002)).ok();",
        "js::rt_write_file(path, \"x\", Some(FILE_MODE | FILE_MODE)).ok();",
        "js::rt_write_file(path, \"x\", if path.is_empty() { Some(FILE_MODE) } else { Some(OTHER_MODE) }).ok();",
    ] {
        let answer = read_with(
            &with(vec![file_mode()]),
            &["app::save"],
            &format!("```rust\nfn save(path: &str) {{ {body} }}\n```\n"),
        );
        assert!(answer.problems.is_empty(), "{body}: {}", messages(&answer));
    }
    // Issue #69: a slot calls each runtime function no more often than
    // the original calls its counterpart.
    for (records, body, message) in [
        (
            vec![file_mode()],
            "js::rt_write_file(path, \"x\", Some(FILE_MODE)).ok(); js::rt_append_file(path, \"y\", Some(FILE_MODE)).ok();",
            "원본 TypeScript 함수의 writeFileSync, appendFileSync 호출은 1번인데 응답은 한 실행 경로에서 rt_write_file, rt_append_file를 2번 부릅니다",
        ),
        (
            vec![file_mode()],
            "match path { \"a\" => {} _ => { js::rt_write_file(path, \"x\", Some(FILE_MODE)).ok(); js::rt_write_file(path, \"y\", Some(FILE_MODE)).ok(); } }",
            "writeFileSync, appendFileSync 호출은 1번인데 응답은 한 실행 경로에서 rt_write_file, rt_append_file를 2번 부릅니다",
        ),
        (
            vec![file_mode()],
            "js::rt_write_file(path, \"x\", Some(FILE_MODE)).ok(); js::rt_mkdir(path, true, Some(0o600)).ok();",
            "원본 TypeScript 함수의 mkdirSync 호출은 0번인데 응답은 한 실행 경로에서 rt_mkdir를 1번 부릅니다",
        ),
    ] {
        let answer = read_with(
            &with(records),
            &["app::save"],
            &format!("```rust\nfn save(path: &str) {{ {body} }}\n```\n"),
        );
        assert!(
            messages(&answer).contains(message),
            "{body}: {}",
            messages(&answer)
        );
    }
    // One call on each way through, as the original's one call with a
    // chosen flag (`append ? { flag: "a" } : ..`).
    let answer = read_with(
        &with(vec![file_mode()]),
        &["app::save"],
        "```rust\nfn save(path: &str) { if path.is_empty() { js::rt_append_file(path, \"x\", Some(FILE_MODE)).ok(); } else { js::rt_write_file(path, \"x\", Some(FILE_MODE)).ok(); } }\n```\n",
    );
    assert!(answer.problems.is_empty(), "{}", messages(&answer));
    for (records, body) in cases {
        let answer = read_with(
            &with(records.clone()),
            &["app::save"],
            &format!("```rust\nfn save(path: &str) {{ {body} }}\n```\n"),
        );
        assert!(answer.problems.is_empty(), "{body}: {}", messages(&answer));
    }
    // A mode the frontend could not follow: nothing meets it (issue #43).
    let unknown = ir::FileMode {
        call: "mkdirSync".to_string(),
        line: 2,
        options: Some("process.argv[3]!".to_string()),
        mode: Some(ir::ModeSource {
            names: vec![],
            literals: vec![],
            parts: vec![],
            from: vec!["unknown".to_string()],
        }),
        in_function_literal: false,
        bound: None,
        target: None,
        folder: false,
    };
    let answer = read_with(
        &with(vec![unknown]),
        &["app::save"],
        "```rust\nfn save(path: &str) { js::rt_mkdir(path, false, Some(0o700)).ok(); }\n```\n",
    );
    assert_eq!(
        messages(&answer),
        "app::save: 원본 TypeScript 함수의 mkdirSync(2번째 줄)가 권한을 `process.argv[3]!`로 주는데 프런트엔드가 그 권한이 어디서 오는지 알아내지 못했습니다. 권한을 확인할 수 없어 이 응답을 받지 않습니다"
    );
}

/// Python's lambda and nested def are function literals; a def alone is
/// not.
#[test]
fn python_function_literals() {
    assert!(python_function_literal(
        "def f(xs):\n    xs.sort(key=lambda x: x)\n"
    ));
    assert!(python_function_literal(
        "def f():\n    def g():\n        pass\n    g()\n"
    ));
    assert!(!python_function_literal("@cache\ndef f():\n    return 1\n"));
}

/// Issue #71: a Python slot's permission argument is not read; the
/// runtime's cap and compare check the bits. A default applied to an
/// `Option<i64>` (Momus's review of PR #70: refused before), a name the
/// answer binds and another literal are all taken; a `let` in a macro
/// argument that is no expression is not.
#[test]
fn python_permission_arguments_are_left_to_the_runtime() {
    let mut s = python_skeleton();
    let slot = s
        .slots
        .iter_mut()
        .find(|slot| slot.id == "util::write")
        .unwrap();
    slot.ts_source = "def write(path: Path, text: str) -> None:\n    mode = PERM\n    path.mkdir(mode=mode)\n    print(text)\n".to_string();
    for body in [
        "let mode: Option<i64> = None; let _ = py::Path::new(\"d\").rt_mkdir(true, true, Some(mode.unwrap_or(0o750) as u32)); unreachable!()",
        "let PERM = 0o777; let _ = py::Path::new(\"d\").rt_mkdir(true, true, Some(PERM)); unreachable!()",
        "let _ = py::Path::new(\"d\").rt_mkdir(true, true, Some(if true { 0o700 } else { 0o750 })); unreachable!()",
    ] {
        let answer = python_answer(&s, "util::write", body);
        assert!(answer.problems.is_empty(), "{body}: {}", messages(&answer));
    }
    let answer = python_answer(
        &s,
        "util::write",
        "let modes = vec![{ let m = 0o777; m }; 1]; let _ = py::Path::new(\"d\").rt_mkdir(true, true, Some(modes[0])); unreachable!()",
    );
    assert!(
        messages(&answer)
            .contains("식으로 읽히지 않는 매크로 인자(`vec!`) 안에 let을 둘 수 없습니다"),
        "{}",
        messages(&answer)
    );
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
/// `Ledger::open` and `Self::open` in a project type's `impl` are taken in
/// functions that write nothing, and so is a type alias of the project
/// class `File`. The module function `open` is `storage::open2`: a module-
/// level name the partial core check refuses is never given (issue #99).
#[test]
fn python_open_of_a_project_type_or_module_is_taken() {
    let s = opens_skeleton();
    for (module, id, class, body) in [
        (
            "main_py",
            "main_py::load",
            None,
            "let book = Ledger::open(path); let other = storage::open2(path); (book.entries.len() + other.reopen().entries.len()) as i64",
        ),
        ("storage", "storage::open2", None, "Ledger::open(path)"),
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
            "let g: &File = f; g.name.clone()",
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

/// One class with static methods: `plain` changes no file, each of the
/// others has the records of `records` and its name.
fn java_skeleton(records: &[(&str, &[&str], bool)]) -> Skeleton {
    let function = |name: &str, calls: &[&str], in_function_literal: bool| {
        let modes: Vec<serde_json::Value> = calls
            .iter()
            .map(|call| {
                let folder = call.contains("irector") || call.contains("mkdir");
                serde_json::json!({
                    "call": call, "line": 3, "options": null, "mode": null,
                    "in_function_literal": in_function_literal,
                    "bound": if folder { 0o777 } else { 0o666 },
                    "target": "name", "folder": folder,
                })
            })
            .collect();
        serde_json::json!({
            "function": {
                "name": name, "exported": true, "type_params": [],
                "params": [{"name": "n", "ty": {"kind": "jvm_int", "bits": 32}, "optional": false,
                            "rest": false, "default": null, "pattern": null, "mutated": false}],
                "returns": {"kind": "jvm_int", "bits": 32},
                "generator": false, "is_async": false, "arrow": false, "throws": true,
                "file_modes": modes,
                "jvm": {"signature": format!("{name}(int)"), "modifiers": ["static"],
                        "declared_throws": ["java.io.IOException"]},
                "snippet": {"span": {"line": 2, "column": 1, "end_line": 4},
                            "source": format!("static int {name}(int n) throws IOException {{ return n; }}")},
            },
            "is_static": true, "private": false, "mutates_this": false,
        })
    };
    let mut methods = vec![function("plain", &[], false)];
    methods.extend(
        records
            .iter()
            .map(|(name, calls, lit)| function(name, calls, *lit)),
    );
    let program = serde_json::json!({
        "schema_version": 2, "lang": "java", "frontend": "javac 25.0.5.1",
        "modules": [{"file": "App.java", "imports": [], "statements": [], "items": [
            {"item": "class", "name": "App", "exported": true, "type_params": [], "extends": null,
             "error_chain": [], "fields": [], "constructor": null, "methods": methods,
             "jvm": {"kind": "class", "binary_name": "App", "modifiers": []},
             "snippet": {"span": {"line": 1, "column": 1, "end_line": 9}, "source": "class App { }"}}
        ]}],
        "unsupported": [],
        "main_class": {"name": "App", "file": "App.java"},
    });
    let s = skeleton::generate(&Program::from_json(&program.to_string()).unwrap(), "app");
    assert!(s.is_java());
    s
}

/// The answer for the method `name` of `App`: its signature with `body`.
fn java_answer(s: &Skeleton, name: &str, body: &str) -> Answer {
    let slot = s
        .slots
        .iter()
        .find(|slot| slot.id.ends_with(&format!("::{name}")))
        .unwrap_or_else(|| {
            panic!(
                "{name}: {:?}",
                s.slots.iter().map(|s| &s.id).collect::<Vec<_>>()
            )
        });
    let signature = slot.signature.as_deref().unwrap();
    let function = format!("{signature} {{\n    {body}\n}}");
    let code = match &slot.owner {
        Some(owner) => format!("impl {owner} {{\n{function}\n}}"),
        None => function,
    };
    let wanted: BTreeSet<String> = [slot.id.clone()].into();
    read(
        &Ask {
            skeleton: s,
            default_module: slot.id.split("::").next(),
            wanted: &wanted,
            require_all: true,
        },
        &format!("```rust\n{code}\n```\n"),
    )
}

/// The skeleton gives a class with type parameters `impl<T: ..> Held<T>`, and
/// an answer that repeats that head gives the bodies of its slots. The rules
/// write no such head for `App`, so there it stays an own type of the answer.
#[test]
fn a_java_class_with_type_parameters_takes_its_impl_block() {
    let named = |name: &str| serde_json::json!({"kind": "type_param", "name": name});
    let method = |name: &str, ty: serde_json::Value, is_static: bool| {
        serde_json::json!({
            "function": {
                "name": name, "exported": true, "type_params": [],
                "params": [{"name": "x", "ty": ty, "optional": false, "rest": false,
                            "default": null, "pattern": null, "mutated": false}],
                "returns": {"kind": "jvm_int", "bits": 32},
                "generator": false, "is_async": false, "arrow": false, "throws": false,
                "file_modes": [],
                "jvm": {"signature": format!("{name}(x)"),
                        "modifiers": if is_static { vec!["static"] } else { vec![] },
                        "declared_throws": []},
                "snippet": {"span": {"line": 2, "column": 1, "end_line": 4},
                            "source": format!("int {name}(..) {{ return 1; }}")},
            },
            "is_static": is_static, "private": false, "mutates_this": false,
        })
    };
    let class = |name: &str, params: &[&str], methods: Vec<serde_json::Value>| {
        serde_json::json!({
            "item": "class", "name": name, "exported": true, "type_params": params,
            "extends": null, "error_chain": [], "fields": [], "constructor": null,
            "methods": methods,
            "jvm": {"kind": "class", "binary_name": name, "modifiers": []},
            "snippet": {"span": {"line": 1, "column": 1, "end_line": 9},
                        "source": format!("class {name} {{ }}")},
        })
    };
    let int = serde_json::json!({"kind": "jvm_int", "bits": 32});
    let program = serde_json::json!({
        "schema_version": 2, "lang": "java", "frontend": "javac 25.0.5.1",
        "modules": [{"file": "App.java", "imports": [], "statements": [], "items": [
            class("App", &[], vec![method("plain", int, true)]),
            class("Held", &["T"], vec![method("count", named("T"), false)]),
        ]}],
        "unsupported": [],
        "main_class": {"name": "App", "file": "App.java"},
    });
    let s = skeleton::generate(&Program::from_json(&program.to_string()).unwrap(), "app");
    let slot = |name: &str| {
        let end = format!("::{name}");
        s.slots.iter().find(|slot| slot.id.ends_with(&end)).unwrap()
    };
    let ask = |name: &str, head: &str| {
        let slot = slot(name);
        let wanted: BTreeSet<String> = [slot.id.clone()].into();
        let signature = slot.signature.as_deref().unwrap();
        read(
            &Ask {
                skeleton: &s,
                default_module: slot.id.split("::").next(),
                wanted: &wanted,
                require_all: true,
            },
            &format!("```rust\n{head} {{\n{signature} {{ 1 }}\n}}\n```\n"),
        )
    };
    let written = s.modules.iter().any(|m| m.header.contains("Held<T"));
    assert!(written, "the class has its type parameter in the skeleton");
    for head in ["impl<T: jvm::Object> Held<T>", "impl Held"] {
        let answer = ask("count", head);
        assert_eq!(messages(&answer), "", "{head}");
        assert_eq!(answer.functions.len(), 1, "{head}");
    }
    let answer = ask("plain", "impl<T> App<T>");
    assert_eq!(answer.functions.len(), 0);
    assert!(!answer.problems.is_empty());
}

/// Every runtime name with the record it stands for (`docs/convert-java.md`).
const JAVA_WRITES: &[(&str, &str)] = &[
    (
        "let _ = jvm::FileOutputStream::rt_open(\"a\")?;",
        "java.io.FileOutputStream.new(String)",
    ),
    (
        "let _ = jvm::FileOutputStream::rt_open_with(\"a\", true)?;",
        "java.io.FileOutputStream.new(File,boolean)",
    ),
    (
        "let _ = jvm::FileWriter::rt_open(\"a\")?;",
        "java.io.FileWriter.new(File)",
    ),
    (
        "let _ = jvm::FileWriter::rt_open_with(\"a\", false)?;",
        "java.io.FileWriter.new(String,boolean)",
    ),
    (
        "let _ = jvm::PrintWriter::rt_open(\"a\")?;",
        "java.io.PrintWriter.new(String)",
    ),
    (
        "let _ = jvm::File::new(\"a\").rt_create_new_file()?;",
        "java.io.File.createNewFile()",
    ),
    (
        "let _ = jvm::File::new(\"a\").rt_mkdir();",
        "java.io.File.mkdir()",
    ),
    (
        "let _ = jvm::File::new(\"a\").rt_mkdirs();",
        "java.io.File.mkdirs()",
    ),
    (
        "jvm::files::rt_write(&jvm::Path::of(\"a\"), &bytes, &[])?;",
        "java.nio.file.Files.write(Path,byte[],OpenOption[])",
    ),
    (
        "jvm::files::rt_write_lines(&jvm::Path::of(\"a\"), &lines, &[])?;",
        "java.nio.file.Files.write(Path,Iterable,Charset,OpenOption[])",
    ),
    (
        "jvm::files::rt_write_string(&jvm::Path::of(\"a\"), \"b\", &[])?;",
        "java.nio.file.Files.writeString(Path,CharSequence,OpenOption[])",
    ),
    (
        "let _ = jvm::files::rt_new_buffered_writer(&jvm::Path::of(\"a\"), &[])?;",
        "java.nio.file.Files.newBufferedWriter(Path,Charset,OpenOption[])",
    ),
    (
        "jvm::files::rt_create_file(&jvm::Path::of(\"a\"))?;",
        "java.nio.file.Files.createFile(Path,FileAttribute[])",
    ),
    (
        "jvm::files::rt_create_directory(&jvm::Path::of(\"a\"))?;",
        "java.nio.file.Files.createDirectory(Path,FileAttribute[])",
    ),
    (
        "jvm::files::rt_create_directories(&jvm::Path::of(\"a\"))?;",
        "java.nio.file.Files.createDirectories(Path,FileAttribute[])",
    ),
];

/// Each of the runtime's functions that change files: refused where the
/// method changes none, taken once for one record of its member, refused
/// the second time and where the record is of another member.
#[test]
fn java_file_writes_follow_the_records() {
    let name = |body: &str| {
        let start = body.find("rt_").unwrap();
        let rest = &body[start..];
        rest[..rest.find('(').unwrap()].to_string()
    };
    // The table above has every name an answer can reach.
    let tried: BTreeSet<String> = JAVA_WRITES.iter().map(|(body, _)| name(body)).collect();
    let listed: BTreeSet<String> = RUNTIME_JVM_WRITES
        .iter()
        .filter(|n| **n != "rt_open_path")
        .map(|n| n.to_string())
        .collect();
    assert_eq!(tried, listed);
    let known: BTreeSet<String> = JAVA_WRITE_CALLS
        .iter()
        .map(|c| c.runtime.to_string())
        .collect();
    assert_eq!(known, listed);

    for (body, call) in JAVA_WRITES {
        let name = name(body);
        let other = if call.contains("mkdirs") {
            "java.io.File.createNewFile()"
        } else {
            "java.io.File.mkdirs()"
        };
        let s = java_skeleton(&[("save", &[call], false), ("other", &[other], false)]);
        let answer = java_answer(&s, "plain", &format!("{body} Ok(n)"));
        assert!(
            messages(&answer).contains(&format!(
                "원본 Java 함수가 파일을 바꾸지 않으므로 파일을 바꾸는 런타임 함수를 쓸 수 없습니다: {name}"
            )),
            "{body}: {}",
            messages(&answer)
        );
        assert!(answer.functions.is_empty(), "{body}");

        let answer = java_answer(&s, "save", &format!("{body} Ok(n)"));
        assert!(answer.problems.is_empty(), "{body}: {}", messages(&answer));
        assert_eq!(answer.functions.len(), 1, "{body}");

        let answer = java_answer(&s, "save", &format!("{body} {body} Ok(n)"));
        assert!(
            messages(&answer).contains("호출은 1번인데 응답은 한 실행 경로에서"),
            "{body}: {}",
            messages(&answer)
        );
        let answer = java_answer(&s, "other", &format!("{body} Ok(n)"));
        assert!(
            messages(&answer).contains("호출은 0번인데 응답은 한 실행 경로에서"),
            "{body}: {}",
            messages(&answer)
        );
    }
}

/// `new FileWriter(..)`, `new FileOutputStream(..)` and `new PrintWriter(..)`
/// count together, and so do the two functions of `Files.write`; the arms of
/// an `if` count as the larger one.
#[test]
fn java_writes_of_one_member_count_together() {
    let s = java_skeleton(&[(
        "save",
        &[
            "java.io.FileWriter.new(String,boolean)",
            "java.io.PrintWriter.new(String)",
            "java.nio.file.Files.write(Path,byte[],OpenOption[])",
        ],
        false,
    )]);
    for body in [
        "let a = jvm::FileWriter::rt_open_with(\"a\", n > 1)?; let b = jvm::PrintWriter::rt_open(\"b\")?; Ok(n)",
        "if n > 1 { jvm::FileWriter::rt_open_with(\"a\", true)?; } else { jvm::FileWriter::rt_open(\"a\")?; } jvm::PrintWriter::rt_open(\"b\")?; Ok(n)",
        "for i in 0..n { jvm::files::rt_write(&p, &bytes, &[])?; } Ok(n)",
        "jvm::files::rt_write_lines(&p, &lines, &[jvm::StandardOpenOption::Append])?; Ok(n)",
    ] {
        let answer = java_answer(&s, "save", body);
        assert!(answer.problems.is_empty(), "{body}: {}", messages(&answer));
    }
    for (body, expected) in [
        (
            "jvm::FileWriter::rt_open(\"a\")?; jvm::FileOutputStream::rt_open(\"b\")?; jvm::PrintWriter::rt_open(\"c\")?; Ok(n)",
            "원본 Java 함수의 new FileOutputStream·FileWriter·PrintWriter 호출은 2번인데 응답은 한 실행 경로에서 rt_open, rt_open_with를 3번 부릅니다",
        ),
        (
            "jvm::files::rt_write(&p, &bytes, &[])?; jvm::files::rt_write_lines(&p, &lines, &[])?; Ok(n)",
            "원본 Java 함수의 write 호출은 1번인데 응답은 한 실행 경로에서 rt_write, rt_write_lines를 2번 부릅니다",
        ),
    ] {
        let answer = java_answer(&s, "save", body);
        assert!(
            messages(&answer).contains(expected),
            "{body}: {}",
            messages(&answer)
        );
    }
}

/// The body of a `try` is the closure of `jvm::attempt`, which runs once
/// where it stands: a write there is one of the method's own. In any other
/// closure or nested function a write is taken only where the original's is
/// in a lambda.
#[test]
fn a_java_try_is_no_function_literal() {
    let call: &[&str] = &["java.io.FileWriter.new(String)"];
    let s = java_skeleton(&[("save", call, false), ("later", call, true)]);
    let write = "let w = jvm::FileWriter::rt_open(\"a\")?;";
    for body in [
        format!("jvm::attempt(|| {{ {write} Ok(n) }})"),
        format!("let r = crate::jvm::attempt(|| {{ {write} Ok(n) }}); r"),
        format!("jvm::attempt(move || {{ jvm::attempt(|| {{ {write} Ok(1) }})?; Ok(n) }})"),
        format!(
            "match jvm::attempt(|| {{ {write} Ok(n) }}) {{ Ok(v) => Ok(v), Err(e) => Err(e) }}"
        ),
    ] {
        let answer = java_answer(&s, "save", &body);
        assert!(answer.problems.is_empty(), "{body}: {}", messages(&answer));
        assert_eq!(answer.functions.len(), 1, "{body}");
    }
    let refused = "원본 Java 함수의 파일 쓰기는 함수 리터럴(클로저) 안에 있지 않으므로";
    for body in [
        format!("let f = || {{ {write} Ok(n) }}; f()"),
        format!("fn inner(n: i32) -> Result<i32, jvm::Throwable> {{ {write} Ok(n) }} inner(n)"),
        // A closure in a `try`, a `try` in a closure.
        format!("jvm::attempt(|| {{ let f = || {{ {write} Ok(n) }}; f() }})"),
        format!("let f = || jvm::attempt(|| {{ {write} Ok(n) }}); f()"),
        // Not the runtime's function, or not a closure written there.
        format!("attempt(|| {{ {write} Ok(n) }})"),
        format!("other::attempt(|| {{ {write} Ok(n) }})"),
        format!("let body = || {{ {write} Ok(n) }}; jvm::attempt(body)"),
        format!("struct jvm; jvm::attempt(|| {{ {write} Ok(n) }})"),
    ] {
        let answer = java_answer(&s, "save", &body);
        assert!(
            messages(&answer).contains(refused),
            "{body}: {}",
            messages(&answer)
        );
        assert!(answer.functions.is_empty(), "{body}");
        let answer = java_answer(&s, "later", &body);
        assert!(!messages(&answer).contains(refused), "{body}");
    }
    // The name given a second time: refused, and told why.
    let again = format!("use crate::jvm; jvm::attempt(|| {{ {write} Ok(n) }})");
    let answer = java_answer(&s, "save", &again);
    assert!(
        messages(&answer).contains(refused)
            && messages(&answer).contains("jvm::로 쓰지 않은 jvm이 있으면(use crate::jvm; 포함)"),
        "{}",
        messages(&answer)
    );
    // A write in a `try` is counted like any other.
    let twice =
        format!("jvm::attempt(|| {{ {write} Ok(n) }})?; jvm::attempt(|| {{ {write} Ok(n) }})");
    let answer = java_answer(&s, "save", &twice);
    assert!(
        messages(&answer).contains("rt_open, rt_open_with를 2번 부릅니다"),
        "{}",
        messages(&answer)
    );
}

/// Streams, `std::process` and `std::fs` only through the runtime.
#[test]
fn java_answers_reach_streams_processes_and_files_only_through_the_runtime() {
    let s = java_skeleton(&[]);
    let streams = "Java 변환에서는 표준 입출력을 런타임으로만 씁니다";
    for (body, expected) in [
        ("println!(\"{}\", 1); Ok(n)", streams),
        ("std::eprint!(\"x\"); Ok(n)", streams),
        ("dbg!(n); Ok(n)", streams),
        ("jvm::println!(\"x\"); Ok(n)", streams),
        ("let _ = std::io::stdin(); Ok(n)", streams),
        (
            "use std::io::{Write, stderr}; let _ = stderr(); Ok(n)",
            streams,
        ),
        (
            "use std::io as sio; Ok(n)",
            "Java 변환에서는 std::io 모듈을 다른 이름으로",
        ),
        (
            "std::process::exit(1)",
            "Java 변환에서는 std::process를 쓸 수 없습니다",
        ),
        (
            "use std::process; process::exit(1)",
            "Java 변환에서는 std::process를 쓸 수 없습니다",
        ),
        ("let _ = std::fs::read(\"x\"); Ok(n)", "rt_write_string"),
    ] {
        let answer = java_answer(&s, "plain", body);
        assert!(
            messages(&answer).contains(expected),
            "{body}: {}",
            messages(&answer)
        );
        assert!(answer.functions.is_empty(), "{body}");
    }
    for body in [
        "jvm::system::out_println(\"x\"); jvm::printf!(\"%d%n\", n)?; Ok(n)",
        "jvm::system::err_println(\"x\"); jvm::eprintf!(\"%d%n\", n)?; Ok(n)",
        "let mut r = jvm::BufferedReader::new(jvm::system::input()); Ok(n)",
        "jvm::system::exit(3)",
        // Reading, and writing to a writer that is open already.
        "let t = jvm::files::read_string(&jvm::Path::of(\"a\"))?; let r = jvm::FileReader::open(\"a\")?; Ok(n)",
        "let w = jvm::StringWriter::new(); w.write(\"a\")?; w.flush()?; Ok(n)",
        // The names of the other languages' functions are ordinary ones.
        "let rt_open_file = 1; let rt_append_file = n; Ok(rt_open_file + rt_append_file)",
    ] {
        let answer = java_answer(&s, "plain", body);
        assert!(answer.problems.is_empty(), "{body}: {}", messages(&answer));
        assert_eq!(answer.functions.len(), 1, "{body}");
    }
}

/// A helper of the answer changes no file, whatever the method does.
#[test]
fn a_java_helper_changes_no_file() {
    let s = java_skeleton(&[("save", &["java.io.FileWriter.new(String)"], false)]);
    let module = s.slots[0].id.split("::").next().unwrap().to_string();
    let wanted = BTreeSet::new();
    let answer = read(
        &Ask {
            skeleton: &s,
            default_module: Some(&module),
            wanted: &wanted,
            require_all: true,
        },
        "```rust\nfn spill() {\n    let _ = jvm::FileWriter::rt_open(\"x\");\n}\n```\n",
    );
    assert!(
        messages(&answer).contains(
            "보조 함수, 보조 타입과 보조 메서드에서는 파일을 바꾸는 런타임 함수를 쓸 수 없습니다: rt_open"
        ),
        "{}",
        messages(&answer)
    );
}
