use super::*;
use crate::ir::Program;

/// A small program in the intermediate representation: a string-literal
/// union, an interface with optional and nullable fields, a tagged union,
/// a class with a changing method, an error class, constants and a generic
/// function.
const PROGRAM: &str = r#"{
  "schema_version": 2, "lang": "typescript", "frontend": "typescript 6.0.3",
  "modules": [
    {"file": "a.ts", "imports": [], "statements": [], "items": [
      {"item": "type_alias", "name": "Kind", "exported": true, "type_params": [],
       "ty": {"kind": "union", "types": [{"kind": "literal", "value": "in"}, {"kind": "literal", "value": "out"}]},
       "snippet": {"span": {"line": 1, "column": 1, "end_line": 1}, "source": "type Kind = \"in\" | \"out\";"}},
      {"item": "interface", "name": "Entry", "exported": true, "type_params": [],
       "fields": [
         {"name": "lastDate", "ty": {"kind": "string"}, "optional": false, "readonly": false},
         {"name": "note", "ty": {"kind": "string"}, "optional": true, "readonly": false},
         {"name": "kind", "ty": {"kind": "named", "name": "Kind", "file": "a.ts", "args": []}, "optional": false, "readonly": false},
         {"name": "span", "ty": {"kind": "union", "types": [
            {"kind": "object", "fields": [{"name": "from", "ty": {"kind": "number"}, "optional": false, "readonly": false}]},
            {"kind": "null"}]}, "optional": false, "readonly": false}
       ],
       "snippet": {"span": {"line": 2, "column": 1, "end_line": 2}, "source": "interface Entry {}"}},
      {"item": "type_alias", "name": "Result", "exported": true, "type_params": [],
       "ty": {"kind": "union", "types": [
         {"kind": "object", "fields": [{"name": "kind", "ty": {"kind": "literal", "value": "in"}, "optional": false, "readonly": false},
                                       {"name": "count", "ty": {"kind": "number"}, "optional": false, "readonly": false}]},
         {"kind": "object", "fields": [{"name": "kind", "ty": {"kind": "literal", "value": "out"}, "optional": false, "readonly": false},
                                       {"name": "count", "ty": {"kind": "number"}, "optional": false, "readonly": false},
                                       {"name": "to", "ty": {"kind": "string"}, "optional": false, "readonly": false}]}]},
       "snippet": {"span": {"line": 3, "column": 1, "end_line": 3}, "source": "type Result = ..."}},
      {"item": "class", "name": "Oops", "exported": true, "type_params": [], "extends": {"kind": "error"},
       "error_chain": ["Oops", "Error"], "fields": [], "constructor": null, "methods": [],
       "snippet": {"span": {"line": 4, "column": 1, "end_line": 4}, "source": "class Oops extends Error {}"}},
      {"item": "class", "name": "Book", "exported": true, "type_params": [], "extends": null, "error_chain": [],
       "fields": [
         {"name": "items", "ty": {"kind": "array", "element": {"kind": "named", "name": "Entry", "file": "a.ts", "args": []}},
          "optional": false, "readonly": true, "is_static": false, "private": false, "initializer": "[]"},
         {"name": "byName", "ty": {"kind": "map", "key": {"kind": "string"}, "value": {"kind": "named", "name": "Book", "file": "a.ts", "args": []}},
          "optional": false, "readonly": true, "is_static": false, "private": true, "initializer": "new Map<string, Book>()"},
         {"name": "total", "ty": {"kind": "number"}, "optional": false, "readonly": false, "is_static": false, "private": false, "initializer": "0"}
       ],
       "constructor": null,
       "methods": [
         {"function": {"name": "child", "exported": false, "type_params": [],
           "params": [{"name": "name", "ty": {"kind": "string"}, "optional": false, "rest": false, "default": null, "pattern": null, "mutated": false}],
           "returns": {"kind": "named", "name": "Book", "file": "a.ts", "args": []},
           "generator": false, "is_async": false, "arrow": false, "throws": false,
           "snippet": {"span": {"line": 5, "column": 1, "end_line": 5}, "source": "child(name: string): Book {}"}},
          "is_static": false, "private": true, "mutates_this": true},
         {"function": {"name": "load", "exported": false, "type_params": [],
           "params": [{"name": "text", "ty": {"kind": "string"}, "optional": false, "rest": false, "default": null, "pattern": null, "mutated": false}],
           "returns": {"kind": "named", "name": "Book", "file": "a.ts", "args": []},
           "generator": false, "is_async": false, "arrow": false, "throws": true,
           "snippet": {"span": {"line": 6, "column": 1, "end_line": 6}, "source": "static load(text: string): Book {}"}},
          "is_static": true, "private": false, "mutates_this": false}
       ],
       "snippet": {"span": {"line": 5, "column": 1, "end_line": 7}, "source": "class Book { readonly titles = []; readonly #byName = new Map<string, Book>(); total = 0; }"}},
      {"item": "const", "name": "LIMIT", "exported": true, "ty": {"kind": "literal", "value": 5}, "literal": 5,
       "snippet": {"span": {"line": 8, "column": 1, "end_line": 8}, "source": "const LIMIT = 5;"}},
      {"item": "const", "name": "NAMES", "exported": true, "ty": {"kind": "map", "key": {"kind": "string"}, "value": {"kind": "named", "name": "Kind", "file": "a.ts", "args": []}}, "literal": null,
       "snippet": {"span": {"line": 9, "column": 1, "end_line": 9}, "source": "const NAMES = new Map(...);"}},
      {"item": "function", "name": "pick", "exported": true, "type_params": ["T"],
       "params": [{"name": "xs", "ty": {"kind": "array", "element": {"kind": "type_param", "name": "T"}}, "optional": false, "rest": false, "default": null, "pattern": null, "mutated": false}],
       "returns": {"kind": "type_param", "name": "T"}, "generator": false, "is_async": false, "arrow": false, "throws": false,
       "snippet": {"span": {"line": 10, "column": 1, "end_line": 10}, "source": "function pick<T>(xs: T[]): T {}"}},
      {"item": "function", "name": "describe", "exported": true, "type_params": [],
       "params": [
         {"name": "entry", "ty": {"kind": "named", "name": "Entry", "file": "a.ts", "args": []}, "optional": false, "rest": false, "default": null, "pattern": null, "mutated": false},
         {"name": "only", "ty": {"kind": "union", "types": [{"kind": "string"}, {"kind": "null"}]}, "optional": false, "rest": false, "default": null, "pattern": null, "mutated": false},
         {"name": "width", "ty": {"kind": "number"}, "optional": true, "rest": false, "default": null, "pattern": null, "mutated": false},
         {"name": "value", "ty": {"kind": "unknown"}, "optional": false, "rest": false, "default": null, "pattern": null, "mutated": false}
       ],
       "returns": {"kind": "array", "element": {"kind": "string"}}, "generator": false, "is_async": false, "arrow": false, "throws": true,
       "snippet": {"span": {"line": 11, "column": 1, "end_line": 11}, "source": "function describe(...) {}"}}
    ]},
    {"file": "main.ts", "statements": [{"span": {"line": 3, "column": 1, "end_line": 3}, "source": "run();"}],
     "imports": [{"from": "./a.ts", "file": "a.ts", "names": [
        {"name": "describe", "alias": "describe", "type_only": false},
        {"name": "Entry", "alias": "Row", "type_only": true},
        {"name": "LIMIT", "alias": "LIMIT", "type_only": false}]}],
     "items": [
      {"item": "function", "name": "run", "exported": false, "type_params": [], "params": [],
       "returns": {"kind": "void"}, "generator": false, "is_async": false, "arrow": false, "throws": false,
       "snippet": {"span": {"line": 1, "column": 1, "end_line": 2}, "source": "function run(): void {}"}}
    ]}
  ],
  "unsupported": []
}"#;

fn skeleton() -> Skeleton {
    generate(&Program::from_json(PROGRAM).unwrap(), "demo")
}

/// The fixture above, written out with `todo!()` bodies, must compile:
/// comparing text alone let a skeleton that hid Rust's `Result` pass.
#[test]
fn the_fixture_skeleton_passes_cargo_check() {
    let (passed, report) = cargo_check(&skeleton());
    assert!(passed, "{report}");
}

/// Writes a skeleton out with `todo!()` bodies and runs `cargo check` on
/// it as `--skeleton-only` does: whether it passed, and the report.
fn cargo_check(skeleton: &Skeleton) -> (bool, String) {
    let dir = tempfile::tempdir().unwrap();
    let options = crate::convert::ConvertOptions {
        project: dir.path().to_path_buf(),
        out: dir.path().join("out"),
        lang: None,
        model: "none".into(),
        record_llm: None,
        replay: None,
        target_dir: Some(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("target/tests/skeleton-unit"),
        ),
        skeleton_only: true,
    };
    let isolation = crate::convert::isolation().unwrap();
    crate::convert::prepare_out(&options.out).unwrap();
    let passed =
        crate::convert::check_skeleton(skeleton, &options, isolation, serde_json::json!({}))
            .unwrap();
    let report = std::fs::read_to_string(options.out.join("rustport-report.json")).unwrap();
    (passed, report)
}

fn signature(s: &Skeleton, id: &str) -> Option<String> {
    s.slot(id)
        .unwrap_or_else(|| panic!("no slot {id}"))
        .signature
        .clone()
}

/// `Map<number, T>` is `IndexMap<js::NumKey, T>` in a signature and in a
/// field, and compiles (issue #94; an `f64` key has no `Hash`). A `Set`
/// of numbers still has no Rust type.
#[test]
fn number_keyed_maps_take_the_runtime_key() {
    let program = r#"{
  "schema_version": 2, "lang": "typescript", "frontend": "typescript 6.0.3",
  "modules": [
    {"file": "a.ts", "imports": [], "statements": [], "items": [
      {"item": "interface", "name": "Seen", "exported": true, "type_params": [],
       "fields": [
         {"name": "byId", "ty": {"kind": "map", "key": {"kind": "number"}, "value": {"kind": "string"}}, "optional": false, "readonly": false}
       ],
       "snippet": {"span": {"line": 1, "column": 1, "end_line": 1}, "source": "interface Seen {}"}},
      {"item": "function", "name": "tally", "exported": true, "type_params": [],
       "params": [{"name": "m", "ty": {"kind": "map", "key": {"kind": "number"}, "value": {"kind": "string"}}, "optional": false, "rest": false, "default": null, "pattern": null, "mutated": false}],
       "returns": {"kind": "map", "key": {"kind": "number"}, "value": {"kind": "number"}}, "generator": false, "is_async": false, "arrow": false, "throws": false,
       "snippet": {"span": {"line": 2, "column": 1, "end_line": 2}, "source": "function tally(m: Map<number, string>): Map<number, number> {}"}},
      {"item": "function", "name": "ids", "exported": true, "type_params": [],
       "params": [{"name": "s", "ty": {"kind": "set", "element": {"kind": "number"}}, "optional": false, "rest": false, "default": null, "pattern": null, "mutated": false}],
       "returns": {"kind": "number"}, "generator": false, "is_async": false, "arrow": false, "throws": false,
       "snippet": {"span": {"line": 3, "column": 1, "end_line": 3}, "source": "function ids(s: Set<number>): number {}"}}
    ]}
  ],
  "unsupported": []
}"#;
    let s = generate(&Program::from_json(program).unwrap(), "demo");
    let tally = signature(&s, "a::tally").unwrap();
    assert!(
        tally.contains("m: &IndexMap<js::NumKey, String>")
            && tally.ends_with("-> IndexMap<js::NumKey, f64>"),
        "{tally}"
    );
    let a = &s.modules.iter().find(|m| m.name == "a").unwrap().header;
    assert!(a.contains("IndexMap<js::NumKey, String>,"), "{a}");
    assert!(signature(&s, "a::ids").is_none());
    let (passed, report) = cargo_check(&s);
    assert!(passed, "{report}");
}

#[test]
fn types_map_to_rust_declarations() {
    let s = skeleton();
    let a = &s.modules.iter().find(|m| m.name == "a").unwrap().header;
    // The string-literal union is a Copy enum with its strings.
    assert!(
        a.contains("pub enum Kind {\n    #[serde(rename = \"in\")]\n    In,"),
        "{a}"
    );
    assert!(a.contains("pub fn as_str(self) -> &'static str"), "{a}");
    // Renamed, optional and nullable fields; the anonymous object is named
    // after its place.
    assert!(
        a.contains("    #[serde(rename = \"lastDate\")]\n    pub last_date: String,"),
        "{a}"
    );
    assert!(
        a.contains(
            "    #[serde(skip_serializing_if = \"Option::is_none\")]\n    pub note: Option<String>,"
        ),
        "{a}"
    );
    assert!(a.contains("    pub span: Option<EntrySpan>,"), "{a}");
    assert!(
        a.contains("pub struct EntrySpan {\n    pub from: f64,\n}"),
        "{a}"
    );
    // The tagged union is an enum told apart by `kind`, with accessors.
    assert!(
        // `Result` would hide Rust's `Result` in the same module.
        a.contains("#[serde(tag = \"kind\")]\npub enum Result2 {"),
        "{a}"
    );
    assert!(a.contains("    In {\n        count: f64,\n    },"), "{a}");
    assert!(a.contains("    pub fn kind(&self) -> Kind {"), "{a}");
    assert!(a.contains("    pub fn count(&self) -> f64 {"), "{a}");
    // The class is a struct; its #private field is left out of JSON.
    assert!(a.contains("    #[serde(skip)]\n    #[serde(rename = \"byName\")]\n    pub by_name: IndexMap<String, Book>,") || a.contains("    #[serde(skip)]\n    pub by_name: IndexMap<String, Book>,"), "{a}");
    // Constants: a literal is a const, anything else a function.
    assert!(a.contains("pub const LIMIT: f64 = 5.0;"), "{a}");
    assert_eq!(
        signature(&s, "a::names").as_deref(),
        Some("pub fn names() -> IndexMap<String, Kind>")
    );
}

#[test]
fn signatures_borrow_and_return_owned_values() {
    let s = skeleton();
    assert_eq!(
        signature(&s, "a::describe").as_deref(),
        Some(
            "pub fn describe(entry: &Entry, only: Option<&str>, width: Option<f64>, value: &impl serde::Serialize) -> Result<Vec<String>, Exception>"
        )
    );
    // A changing method returning a stored class instance hands it out.
    assert_eq!(
        signature(&s, "a::Book::child").as_deref(),
        Some("pub fn child(&mut self, name: &str) -> &mut Book")
    );
    assert_eq!(
        signature(&s, "a::Book::load").as_deref(),
        Some("pub fn load(text: &str) -> Result<Book, Exception>")
    );
    // A class without a constructor gets `new()` from its initializers.
    let new = s.slot("a::Book::new").unwrap();
    assert_eq!(new.signature.as_deref(), Some("pub fn new() -> Self"));
    let body = new.rule_body.as_deref().unwrap();
    assert!(
        body.contains("items: Vec::new()")
            && body.contains("by_name: IndexMap::new()")
            && body.contains("total: 0.0"),
        "{body}"
    );
    // An error class without a constructor keeps the inherited name.
    let oops = s.slot("a::Oops::new").unwrap();
    assert_eq!(
        oops.signature.as_deref(),
        Some("pub fn new(message: &str) -> Self")
    );
    assert!(
        oops.rule_body
            .as_deref()
            .unwrap()
            .contains("name: \"Error\".to_string()")
    );
    // A generic function is left to the model, with the reason.
    let pick = s.slot("a::pick").unwrap();
    assert!(pick.signature.is_none());
    assert!(pick.unmapped.as_deref().unwrap().contains("제네릭"));
    assert!(s.notes.iter().any(|n| n.contains("pick")));
}

#[test]
fn modules_import_entry_runs_last_and_exceptions_cover_error_classes() {
    let s = skeleton();
    // `main.ts` is `main_ts` and comes after the module it imports.
    let names: Vec<&str> = s.modules.iter().map(|m| m.name.as_str()).collect();
    assert_eq!(names, ["a", "main_ts"]);
    let main_ts = &s.modules[1].header;
    assert!(
        main_ts.contains("use crate::a::{Entry as Row, LIMIT, describe};"),
        "{main_ts}"
    );
    assert!(s.slot("main_ts::module_init").is_some());
    let main = s.main_rs();
    assert!(main.contains("#![forbid(unsafe_code)]"));
    assert!(
        main.contains("    main_ts::module_init();\n    js::exit(js::exit_code());"),
        "{main}"
    );
    let rendered = s.render(&Filled::default());
    let thrown = &rendered.files["src/thrown.rs"];
    assert!(thrown.contains("    Oops(crate::a::Oops),"), "{thrown}");
    assert!(rendered.files["Cargo.toml"].contains("name = \"demo\""));
    // Every stub is placed, and the generic function (no signature yet) is not.
    let a = &rendered.files["src/a.rs"];
    assert!(a.contains("pub fn describe("));
    assert!(!a.contains("fn pick"));
    let placed = rendered
        .placed
        .iter()
        .find(|p| p.id == "a::describe")
        .unwrap();
    let lines: Vec<&str> = a.lines().collect();
    assert!(lines[placed.first_line - 1].starts_with("pub fn describe("));
    assert_eq!(lines[placed.last_line - 1], "}");
}

#[test]
fn signature_text_comes_from_the_code() {
    assert_eq!(
        signature_of("/// doc\n#[inline]\npub fn by<T: Clone>(\n    key: &dyn Fn(&T) -> f64,\n) -> Rc<dyn Fn(&T, &T) -> f64> {\n    todo!()\n}").as_deref(),
        Some("pub fn by<T: Clone>( key: &dyn Fn(&T) -> f64, ) -> Rc<dyn Fn(&T, &T) -> f64>")
    );
    assert_eq!(signature_of("fn a() {}").as_deref(), Some("fn a()"));
    assert!(signature_of("struct A;").is_none());
}

#[test]
fn an_untyped_shared_constant_gets_its_state_from_the_models_return_type() {
    assert_eq!(
        return_type_of("pub fn marks() -> IndexSet<u64> {\n    IndexSet::new()\n}").as_deref(),
        Some("IndexSet<u64>")
    );
    assert_eq!(return_type_of("pub fn marks() {}").as_deref(), Some("()"));
    // Not a constant's function: no state from it.
    assert!(return_type_of("pub fn marks(x: f64) -> f64 { x }").is_none());
    assert!(return_type_of("pub fn marks<T>() -> Vec<T> { vec![] }").is_none());
    let slot = Slot {
        id: "a::marks".into(),
        module: "a".into(),
        ts_file: "a.ts".into(),
        owner: None,
        name: "marks".into(),
        ts_name: "marks".into(),
        kind: SlotKind::SharedConstant,
        signature: None,
        unmapped: Some("Set<number>".into()),
        ts_source: String::new(),
        writes_files: false,
        file_modes: Vec::new(),
        rule_body: None,
        regex_helper: false,
    };
    let state = slot
        .state_after("pub fn marks() -> IndexSet<u64> {\n    IndexSet::new()\n}")
        .unwrap();
    assert!(
        state.contains("pub static MARKS_STATE: std::cell::RefCell<IndexSet<u64>> = std::cell::RefCell::new(marks());"),
        "{state}"
    );
    // A typed shared constant has its state in the module header instead.
    let typed = Slot {
        signature: Some("pub fn marks() -> IndexSet<String>".into()),
        unmapped: None,
        ..slot.clone()
    };
    assert!(
        typed
            .state_after("pub fn marks() -> IndexSet<String> { todo!() }")
            .is_none()
    );
    let described = crate::fill::prompt::describe_slot(&slot);
    assert!(
        described.contains("the rules declare right after this function")
            && described.contains("MARKS_STATE.with_borrow_mut"),
        "{described}"
    );
}

/// A Python fixture's IR snapshot (`tests/fixtures/py/<name>/ir.json`,
/// which `tests/frontend_py.rs` writes without the Python version).
fn python_fixture(name: &str) -> Program {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/py")
        .join(name)
        .join("ir.json");
    let mut value: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    value["frontend"] = "python 3".into();
    Program::from_json(&value.to_string()).unwrap()
}

#[test]
fn python_fixture_skeletons_pass_cargo_check() {
    for name in [
        "types",
        "classes",
        "flow",
        "unsupported",
        "review",
        "commands",
        "followup",
        "opens",
        "records",
    ] {
        let (passed, report) = cargo_check(&generate(&python_fixture(name), "demo"));
        assert!(passed, "{name}: {report}");
    }
}

/// Commands (`tests/fixtures/py/commands`): the functions that add
/// arguments or commands take the parser to change, and the subparsers
/// object is that parser.
#[test]
fn python_command_shapes() {
    let s = generate(&python_fixture("commands"), "demo");
    for (id, signature) in [
        (
            "notes_cli::add_common",
            "pub fn add_common(parser: &mut py::argparse::ArgumentParser)",
        ),
        (
            "notes_cli::add_commands",
            "pub fn add_commands(sub: &mut py::argparse::ArgumentParser)",
        ),
        (
            "notes_cli::add_clear",
            "pub fn add_clear(sub: &mut py::argparse::ArgumentParser)",
        ),
        (
            "notes_cli::build_parser",
            "pub fn build_parser() -> py::argparse::ArgumentParser",
        ),
    ] {
        let slot = s.slots.iter().find(|s| s.id == id).unwrap();
        assert_eq!(slot.signature.as_deref(), Some(signature), "{id}");
    }
}

/// Shapes from the PR #10 and #11 reviews (`tests/fixtures/py/followup`):
/// a module and a field named `process` get other Rust names (the safety
/// checks read a bare `process` as `std::process`), and a dataclass with
/// `__post_init__` takes only its declared fields.
#[test]
fn python_followup_shapes() {
    let s = generate(&python_fixture("followup"), "demo");
    let files = s.render_alone().files;
    assert!(
        files.contains_key("src/process_py.rs"),
        "{:?}",
        files.keys()
    );
    assert!(!files.contains_key("src/process.rs"));
    let main = &files["src/main_py.rs"];
    assert!(main.contains("use crate::process_py::{"), "{main}");
    let jobs = &files["src/process_py.rs"];
    assert!(
        jobs.contains("    #[serde(rename = \"process\")]\n    pub process_: String,"),
        "{jobs}"
    );
    // A parameter named `process` too (a macro call using it was refused).
    let describe = s
        .slots
        .iter()
        .find(|s| s.id == "process_py::describe")
        .unwrap();
    assert_eq!(
        describe.signature.as_deref(),
        Some("pub fn describe(process_: &str) -> String")
    );
    let order = s
        .slots
        .iter()
        .find(|s| s.id == "store::Order::new")
        .unwrap();
    assert_eq!(
        order.signature.as_deref(),
        Some("pub fn new(qty: i64, price: f64) -> Self")
    );
    assert!(order.rule_body.is_none());
}

/// Shapes from the PR #7 review (`tests/fixtures/py/review`): constants
/// the program reassigns are shared state, a dataclass with
/// `__post_init__` or its own `__init__` leaves its constructor to the
/// model, and classes holding runtime values keep a `Debug` for the
/// exception type.
#[test]
fn python_review_shapes() {
    let s = generate(&python_fixture("review"), "demo");
    let files = s.render_alone().files;
    let main = &files["src/main_py.rs"];
    for line in [
        "pub static VERBOSE_STATE: std::cell::RefCell<bool> = std::cell::RefCell::new(verbose());",
        "pub static COUNT_STATE: std::cell::RefCell<i64> = std::cell::RefCell::new(count());",
        "pub const LIMIT: i64 = 3;",
    ] {
        assert!(main.contains(line), "{line}\n{main}");
    }
    // The rules write the first value of a reassigned literal.
    let verbose = s.slots.iter().find(|s| s.id == "main_py::verbose").unwrap();
    assert_eq!(verbose.rule_body.as_deref(), Some("{\n    false\n}"));
    let store = &files["src/store.rs"];
    assert!(
        store.contains("impl std::fmt::Debug for InputError"),
        "{store}"
    );
    for (id, signature) in [
        (
            "store::Line::new",
            "pub fn new(qty: i64, price: f64) -> Result<Self, Exception>",
        ),
        // Only a check in __post_init__: the parameters are the fields,
        // but the rules cannot run it.
        (
            "store::Qty::new",
            "pub fn new(n: i64) -> Result<Self, Exception>",
        ),
        ("store::Pair::new", "pub fn new(both: &str) -> Self"),
    ] {
        let slot = s.slots.iter().find(|s| s.id == id).unwrap();
        assert!(slot.rule_body.is_none(), "{id}");
        assert_eq!(slot.signature.as_deref(), Some(signature), "{id}");
    }
}

#[test]
fn python_types_map_to_rust() {
    let s = generate(&python_fixture("types"), "demo");
    let files = s.render_alone().files;
    assert!(files.contains_key("src/py.rs") && files.contains_key("src/py/argparse.rs"));
    assert!(!files.contains_key("src/js.rs"));
    let shapes = &files["src/shapes.rs"];
    for line in [
        "use crate::py;",
        "pub const LIMIT: i64 = 3;",
        "pub const RATE: f64 = 0.5;",
        "pub type Table = IndexMap<String, Vec<i64>>;",
        // `IntEnum` members are numbers in JSON; a plain `Enum` is not
        // serializable, as in Python.
        "pub fn value(self) -> i64",
        "impl serde::Serialize for Level",
        // Python orders strings by code point, not by UTF-16 unit.
        "self.as_str().cmp(other.as_str())",
    ] {
        assert!(shapes.contains(line), "{line}\n{shapes}");
    }
    assert!(
        !shapes.contains("impl serde::Serialize for Kind"),
        "{shapes}"
    );
    for (id, sig) in [
        (
            "shapes::area",
            "pub fn area(width: f64, height: Option<f64>) -> f64",
        ),
        (
            "shapes::count_words",
            "pub fn count_words(words: &[String]) -> py::Counter<String, i64>",
        ),
        (
            "shapes::group",
            "pub fn group(rows: &[(String, i64)]) -> py::DefaultDict<String, Vec<i64>>",
        ),
        (
            "shapes::apply",
            "pub fn apply(f: &dyn Fn(i64) -> String, x: i64) -> String",
        ),
        (
            "shapes::unique",
            "pub fn unique(xs: &[String]) -> IndexSet<String>",
        ),
        ("shapes::nothing", "pub fn nothing()"),
    ] {
        assert_eq!(signature(&s, id).as_deref(), Some(sig), "{id}");
    }
}

#[test]
fn python_classes_dataclasses_and_exceptions() {
    let s = generate(&python_fixture("classes"), "demo");
    assert_eq!(
        signature(&s, "shop::Item::new").as_deref(),
        Some(
            "pub fn new(name: String, price: f64, tags: Option<Vec<String>>, stock: Option<i64>, note: Option<String>) -> Self"
        )
    );
    let body = s
        .slot("shop::Item::new")
        .unwrap()
        .rule_body
        .clone()
        .unwrap();
    assert!(
        body.contains("tags: tags.unwrap_or_else(|| Vec::new())"),
        "{body}"
    );
    assert!(body.contains("stock: stock.unwrap_or_else(|| 0)"), "{body}");
    assert_eq!(
        signature(&s, "shop::Shop::sell").as_deref(),
        Some("pub fn sell(&mut self, name: &str) -> Result<f64, Exception>")
    );
    let files = s.render_alone().files;
    assert!(
        files["src/shop.rs"].contains("pub const CURRENCY: &'static str = \"EUR\";"),
        "{}",
        files["src/shop.rs"]
    );
    let thrown = &files["src/thrown.rs"];
    assert!(
        thrown.contains(
            r#"Exception::NotFound(_) => ["NotFound", "AppError", "Exception"].contains(&class)"#
        ),
        "{thrown}"
    );
    assert!(
        thrown.contains(r#"crate::py::is_subclass("ValueError", class)"#),
        "{thrown}"
    );
}

/// A NamedTuple is a struct the rules construct like a dataclass, which
/// `json.dumps` writes as a list; the methods of a frozen dataclass take
/// `&self`, its static and class methods no receiver.
#[test]
fn python_named_tuples_and_record_methods() {
    let s = generate(&python_fixture("records"), "demo");
    assert_eq!(
        signature(&s, "geom::Pair::new").as_deref(),
        Some("pub fn new(i: i64, j: i64, d2: Option<f64>) -> Self")
    );
    let body = s
        .slot("geom::Pair::new")
        .unwrap()
        .rule_body
        .clone()
        .unwrap();
    assert!(body.contains("d2: d2.unwrap_or_else(|| 0.0)"), "{body}");
    let files = s.render_alone().files;
    let geom = &files["src/geom.rs"];
    assert!(
        geom.contains("#[derive(Debug, Clone, PartialEq)]\npub struct Pair {\n    pub i: i64,\n    pub j: i64,\n    pub d2: f64,\n}\n"),
        "{geom}"
    );
    assert!(
        geom.contains(
            "let mut items = s.serialize_tuple(3)?;\n        items.serialize_element(&self.i)?;"
        ),
        "{geom}"
    );
    assert!(
        geom.contains("#[derive(Debug, Clone, PartialEq, serde::Serialize)]\npub struct Point {"),
        "{geom}"
    );
    for (slot, expected) in [
        (
            "geom::Point::dist2",
            "pub fn dist2(&self, other: &Point) -> f64",
        ),
        ("geom::Point::norm2", "pub fn norm2(&self) -> f64"),
        ("geom::Point::origin", "pub fn origin() -> Point"),
        ("geom::Cloud::add", "pub fn add(&mut self, p: &Point)"),
    ] {
        assert_eq!(signature(&s, slot).as_deref(), Some(expected), "{slot}");
    }
}

#[test]
fn python_main_runs_loaded_modules_then_the_main_guard() {
    let s = generate(&python_fixture("flow"), "demo");
    let main = s.main_rs();
    assert!(main.contains("mod py;\nmod thrown;"), "{main}");
    let at = |text: &str| {
        main.find(text)
            .unwrap_or_else(|| panic!("{text} is not in\n{main}"))
    };
    assert!(at("py::sys::set_script(\"main.py\");") < at("main_py::module_init();"));
    assert!(at("main_py::module_init();") < at("main_py::main_guard();"));
    assert!(at("main_py::main_guard();") < at("py::sys::exit(0);"));
    assert_eq!(
        s.slot("main_py::main_guard").unwrap().kind,
        SlotKind::EntryPoint
    );
}

#[test]
fn python_rule_helpers() {
    assert_eq!(python_method_name("__str__"), "py_str");
    assert_eq!(python_method_name("_helper"), "helper");
    assert_eq!(python_method_name("process"), "process_");
    assert!(writes_files("with open(p, \"w\") as f:"));
    assert!(writes_files("open(p, mode='a+')"));
    assert!(writes_files("out.write_text(text)"));
    assert!(!writes_files(
        "open(p, newline=\"\", encoding=\"utf-8-sig\")"
    ));
    assert!(!writes_files("open(p, \"r\")"));
    assert!(!writes_files("text.replace('a', 'b')"));
    let counter = types::RTy::Counter(Box::new(types::RTy::Str), Box::new(types::RTy::I64));
    assert_eq!(
        rule_initializer_py(&counter, Some("field(default_factory=Counter)")).as_deref(),
        Some("py::Counter::new()")
    );
    assert_eq!(
        rule_initializer_py(&types::RTy::I64, Some("1_000")).as_deref(),
        Some("1000")
    );
    assert_eq!(
        rule_initializer_py(&types::RTy::F64, Some("0")).as_deref(),
        Some("0.0")
    );
    assert_eq!(rule_initializer_py(&types::RTy::F64, Some("inf")), None);
    assert_eq!(
        rule_initializer_py(&types::RTy::Bool, Some("True")).as_deref(),
        Some("true")
    );
}

/// TypeScript method names go through `names::value` like the other value
/// names, so a method `fs` or `rtMkdir` cannot read as the module or a
/// runtime write function.
#[test]
fn typescript_method_names_are_renamed_like_values() {
    assert_eq!(ts_method_name("fs"), "fs_");
    assert_eq!(ts_method_name("rtMkdir"), "rt_mkdir_");
    assert_eq!(ts_method_name("process"), "process_");
    assert_eq!(ts_method_name("addEntry"), "add_entry");
}

/// Every runtime function that changes files (its body opens for writing,
/// makes, removes, renames, copies or links) has an `rt_` name, is public,
/// and is on the list the answer check refuses; every `rt_` function is
/// on it; and no other function calls an `rt_` function, so a function
/// without the name cannot change files through one. For the JavaScript,
/// Python, C and Go runtimes.
#[test]
fn runtime_functions_that_change_files_are_the_listed_rt_names() {
    let py: Vec<&str> = RUNTIME_PY.iter().map(|(_, text)| *text).collect();
    let go: Vec<&str> = RUNTIME_GO.iter().map(|(_, text)| *text).collect();
    for (sources, list) in [
        (vec![RUNTIME_JS], RUNTIME_JS_WRITES),
        (py, RUNTIME_PY_WRITES),
        (vec![RUNTIME_C], RUNTIME_C_WRITES),
        (go, RUNTIME_GO_WRITES),
    ] {
        let (problems, rt) = rt_invariant(&sources);
        assert!(problems.is_empty(), "{problems:?}");
        assert_eq!(
            rt,
            list.iter().map(|s| s.to_string()).collect::<BTreeSet<_>>()
        );
    }
}

/// The top-level module of every runtime file (`src/js.rs`, `src/py.rs`,
/// `src/c.rs`, `src/go.rs`; not `src/py/csv.rs`) is a reserved module name,
/// so no project module of any language is written at a runtime file's
/// path (issue #99, Momus on PR #100), whichever runtimes come later.
#[test]
fn every_runtime_module_name_is_reserved() {
    let paths: Vec<&str> = [RUNTIME_JS_PATH, RUNTIME_C_PATH]
        .into_iter()
        .chain(RUNTIME_PY.iter().map(|(path, _)| *path))
        .chain(RUNTIME_GO.iter().map(|(path, _)| *path))
        .collect();
    let mut top = Vec::new();
    for path in paths {
        let module = path
            .strip_prefix("src/")
            .unwrap()
            .strip_suffix(".rs")
            .unwrap();
        if !module.contains('/') {
            top.push(module);
            assert!(RESERVED_MODULES.contains(&module), "{path}");
        }
    }
    top.sort();
    assert_eq!(top, ["c", "go", "js", "py"]);
}

/// A project module named like any language's runtime module takes the
/// language's suffix in each of the four generators: `c.ts` is `c_ts`,
/// `go.py` is `go_py`, `py.c` is `py_c`, a package `js` is `js_go`.
#[test]
fn modules_named_like_a_runtime_take_another_name() {
    let module = |file: &str, package: Option<&str>| {
        let mut m = serde_json::json!({"file": file, "imports": [], "statements": [], "items": []});
        if let Some(dir) = package {
            m["package"] =
                serde_json::json!({"dir": dir, "name": dir, "path": format!("demo/{dir}")});
        }
        m
    };
    for (lang, frontend, ext, suffix) in [
        ("typescript", "typescript 6.0.3", "ts", "_ts"),
        ("python", "python 3.12.3", "py", "_py"),
        ("c", "clang 18.1.3, c2rust 0.22.1", "c", "_c"),
        ("go", "go 1.27.5", "go", "_go"),
    ] {
        let go = lang == "go";
        let modules: Vec<serde_json::Value> = ["js", "py", "c", "go"]
            .iter()
            .map(|name| {
                if go {
                    module(&format!("{name}/a.go"), Some(name))
                } else {
                    module(&format!("{name}.{ext}"), None)
                }
            })
            .collect();
        let program = serde_json::json!({
            "schema_version": 2, "lang": lang, "frontend": frontend,
            "modules": modules, "unsupported": []
        });
        let s = generate(&Program::from_json(&program.to_string()).unwrap(), "demo");
        let names: BTreeSet<&str> = s.modules.iter().map(|m| m.name.as_str()).collect();
        for runtime in ["js", "py", "c", "go"] {
            assert!(!names.contains(runtime), "{lang}: {names:?}");
            assert!(
                names.contains(format!("{runtime}{suffix}").as_str()),
                "{lang}: {names:?}"
            );
        }
    }
}

/// The invariant check finds each form it lists in a function without the
/// `rt_` name, a private `rt_` function, and an `rt_` call from a function
/// without the name (public or private).
#[test]
fn the_rt_invariant_sees_every_listed_form() {
    for (code, want) in [
        (
            "pub fn a(p: &str) { let _ = std::fs::File::options().write(true).open(p); }",
            "a changes files",
        ),
        (
            "pub fn a(p: &str) { let _ = std::fs::DirBuilder::new().create(p); }",
            "a changes files",
        ),
        (
            "pub fn a(p: &str) { let _ = std::fs::hard_link(p, \"b\"); }",
            "a changes files",
        ),
        (
            "pub fn a(p: &str) { let _ = std::os::unix::fs::symlink(p, \"b\"); }",
            "a changes files",
        ),
        (
            "pub fn a(p: &str) { let _ = std::fs::OpenOptions::new().append(true).open(p); }",
            "a changes files",
        ),
        ("fn rt_a(p: &str) {}", "rt_a is not public"),
        (
            "pub fn rt_w(p: &str) {} pub fn a(p: &str) { rt_w(p) }",
            "a calls an rt_ function",
        ),
        (
            "pub fn rt_w(p: &str) {} fn helper(p: &str) { rt_w(p) } pub fn a(p: &str) { helper(p) }",
            "helper calls an rt_ function",
        ),
        (
            "pub struct F; impl F { pub fn rt_w(&self) {} pub fn a(&self) { self.rt_w() } }",
            "a calls an rt_ function",
        ),
    ] {
        let (problems, _) = rt_invariant(&[code]);
        assert!(problems.iter().any(|p| p == want), "{code}: {problems:?}");
    }
    let (problems, rt) =
        rt_invariant(&["pub fn rt_w(p: &str) { let _ = std::fs::File::create(p); } pub fn a() {}"]);
    assert!(problems.is_empty(), "{problems:?}");
    assert_eq!(rt, BTreeSet::from(["rt_w".to_string()]));
}

/// What is wrong with the `rt_` rule in runtime sources, and the `rt_`
/// functions they have. Test modules are not looked at.
fn rt_invariant(sources: &[&str]) -> (Vec<String>, BTreeSet<String>) {
    use quote::ToTokens;
    use syn::visit::Visit;
    struct Fns(Vec<(String, bool, String)>);
    impl<'ast> Visit<'ast> for Fns {
        fn visit_item_mod(&mut self, m: &'ast syn::ItemMod) {
            let test = m
                .attrs
                .iter()
                .any(|a| a.to_token_stream().to_string().contains("test"));
            if !test {
                syn::visit::visit_item_mod(self, m);
            }
        }
        fn visit_item_fn(&mut self, f: &'ast syn::ItemFn) {
            let public = matches!(f.vis, syn::Visibility::Public(_));
            let body = f.block.to_token_stream().to_string();
            self.0.push((f.sig.ident.to_string(), public, body));
        }
        fn visit_impl_item_fn(&mut self, f: &'ast syn::ImplItemFn) {
            let public = matches!(f.vis, syn::Visibility::Public(_));
            let body = f.block.to_token_stream().to_string();
            self.0.push((f.sig.ident.to_string(), public, body));
        }
    }
    const CHANGES: &[&str] = &[
        "OpenOptions",
        "fs :: write",
        "File :: create",
        "create_dir",
        "remove_file",
        "remove_dir",
        "fs :: rename",
        "fs :: copy",
        "set_permissions",
        "File :: options",
        "DirBuilder",
        "hard_link",
        "symlink",
    ];
    let mut fns = Fns(Vec::new());
    for text in sources {
        fns.visit_file(&syn::parse_file(text).unwrap());
    }
    assert!(!fns.0.is_empty());
    let mut problems = Vec::new();
    let mut rt = BTreeSet::new();
    for (name, public, body) in &fns.0 {
        if CHANGES.iter().any(|c| body.contains(c)) && !name.starts_with("rt_") {
            problems.push(format!("{name} changes files"));
        }
        if name.starts_with("rt_") {
            if !public {
                problems.push(format!("{name} is not public"));
            }
            rt.insert(name.clone());
        } else if body
            .split(|c: char| !(c.is_alphanumeric() || c == '_'))
            .any(|word| word.starts_with("rt_"))
        {
            // Public or not: a private helper calling an `rt_` function
            // would let a public one reach it.
            problems.push(format!("{name} calls an rt_ function"));
        }
    }
    (problems, rt)
}

/// `n` types `E0`..`E<n-1>` in one file, every one named before its
/// declaration. `"chain"`: each holds the next one, the last a number;
/// `"cycle"`: the last holds the first; `"fan"`: a first type `Hub` holds
/// all of them, a field each. Interfaces for TypeScript, classes for
/// Python.
fn forward_types(lang: &str, n: usize, shape: &str) -> Program {
    let python = lang == "python";
    let file = if python { "chain.py" } else { "chain.ts" };
    let named = |i: usize| serde_json::json!({"kind": "named", "name": format!("E{i}"), "file": file, "args": []});
    let number = || {
        if python {
            serde_json::json!({"kind": "float"})
        } else {
            serde_json::json!({"kind": "number"})
        }
    };
    let declare = |name: String, line: usize, fields: Vec<(String, serde_json::Value)>| {
        let snippet = serde_json::json!({
            "span": {"line": line, "column": 1, "end_line": line}, "source": name
        });
        if python {
            let fields: Vec<serde_json::Value> = fields
                .into_iter()
                .map(|(name, ty)| {
                    serde_json::json!({"name": name, "ty": ty, "optional": false, "readonly": false,
                        "is_static": false, "private": false, "initializer": null})
                })
                .collect();
            serde_json::json!({
                "item": "class", "name": name, "exported": true, "type_params": [],
                "extends": null, "error_chain": [], "fields": fields,
                "constructor": null, "methods": [], "snippet": snippet
            })
        } else {
            let fields: Vec<serde_json::Value> = fields
                .into_iter()
                .map(|(name, ty)| serde_json::json!({"name": name, "ty": ty, "optional": false, "readonly": false}))
                .collect();
            serde_json::json!({
                "item": "interface", "name": name, "exported": true, "type_params": [],
                "fields": fields, "snippet": snippet
            })
        }
    };
    let mut items = Vec::new();
    if shape == "fan" {
        let fields = (0..n).map(|i| (format!("f{i}"), named(i))).collect();
        items.push(declare("Hub".to_string(), 1, fields));
    }
    for i in 0..n {
        let ty = match shape {
            "chain" if i + 1 < n => named(i + 1),
            "cycle" => named((i + 1) % n),
            _ => number(),
        };
        items.push(declare(
            format!("E{i}"),
            i + 2,
            vec![("next".to_string(), ty)],
        ));
    }
    let program = serde_json::json!({
        "schema_version": 2, "lang": lang, "frontend": lang,
        "modules": [{"file": file, "imports": [], "statements": [], "items": items}],
        "unsupported": []
    });
    Program::from_json(&program.to_string()).unwrap()
}

/// The numbers of the `pub struct E<i>` declarations of a header, in the
/// order they are printed.
fn declared_order(header: &str) -> Vec<usize> {
    header
        .lines()
        .filter_map(|l| {
            l.strip_prefix("pub struct E")?
                .strip_suffix(" {")?
                .parse()
                .ok()
        })
        .collect()
}

/// Issue #91: a type is declared the first time another needs it, so a
/// chain of types each naming one declared later is declared from its far
/// end. The rules did that by calling themselves once per type, and a
/// chain or cycle of about a thousand ran out of stack (the process
/// aborted). Now a declaration that needs another waits in a list. Its
/// worst shapes at n = 2000, 4000 and 8000, interfaces and classes, on
/// this test thread's 2 MiB stack (a quarter of the main thread's): a
/// chain and a cycle (the list is n long) and a fan (one declaration
/// waits n times). Every type is declared, the far end of a chain first,
/// and in linear time: twice the types take at most three times as long
/// plus a second.
#[test]
fn chains_cycles_and_fans_of_8000_types_are_declared_in_time() {
    for lang in ["typescript", "python"] {
        for shape in ["fan", "chain", "cycle"] {
            let mut took = Vec::new();
            for n in [2000usize, 4000, 8000] {
                let program = forward_types(lang, n, shape);
                let mut fastest = f64::MAX;
                for _ in 0..2 {
                    let started = std::time::Instant::now();
                    let s = generate(&program, "demo");
                    fastest = fastest.min(started.elapsed().as_secs_f64());
                    assert!(s.notes.is_empty(), "{lang} {shape} {n}: {}", s.notes[0]);
                    let header = &s.modules[0].header;
                    // A fan's types are declared as the hub's fields
                    // name them; a chain's from its far end.
                    let expected: Vec<usize> = if shape == "fan" {
                        (0..n).collect()
                    } else {
                        (0..n).rev().collect()
                    };
                    assert_eq!(declared_order(header), expected, "{lang} {shape} {n}");
                    let far = match shape {
                        // Declared while the first type is still open:
                        // the cycle closes on its name.
                        "cycle" => format!("pub struct E{} {{\n    pub next: E0,\n}}", n - 1),
                        "chain" => format!("pub struct E{} {{\n    pub next: f64,\n}}", n - 1),
                        _ => format!("    pub f{}: E{},\n}}", n - 1, n - 1),
                    };
                    assert!(header.contains(&far), "{lang} {shape} {n}");
                }
                took.push(fastest);
            }
            eprintln!(
                "{lang} {shape}: n=2000 {:.3}s, n=4000 {:.3}s, n=8000 {:.3}s",
                took[0], took[1], took[2]
            );
            for pair in took.windows(2) {
                assert!(
                    pair[1] < 3.0 * pair[0] + 1.0,
                    "{lang} {shape}: n=2000 {:.2}s, n=4000 {:.2}s, n=8000 {:.2}s",
                    took[0],
                    took[1],
                    took[2]
                );
            }
        }
    }
}

/// What a declaration does before and after it needs another one keeps
/// its place (issue #91 changed how the rules wait, not the order; the
/// crate outline in the prompts is these declarations in this order).
/// `First` names its anonymous `own` type, then needs `Far` (another
/// file) and `Later`, then names `tail`: `FirstOwn` is printed before
/// `Later` and `FirstTail` after it. `Later` is declared while `First` is
/// open, so it takes `First` for an ordinary struct; its function field
/// leaves both without `Debug`. `Bad` stops at its `bigint` field before
/// it reaches `Unused`, which is then declared in its own turn, after
/// `Mid`.
#[test]
fn a_declaration_waiting_for_another_keeps_its_order() {
    let named = |name: &str, file: &str| serde_json::json!({"kind": "named", "name": name, "file": file, "args": []});
    let field = |name: &str, ty: serde_json::Value| serde_json::json!({"name": name, "ty": ty, "optional": false, "readonly": false});
    let snippet = |line: usize| serde_json::json!({"span": {"line": line, "column": 1, "end_line": line}, "source": "..."});
    let interface = |name: &str, line: usize, fields: Vec<serde_json::Value>| serde_json::json!({"item": "interface", "name": name, "exported": true, "type_params": [], "fields": fields, "snippet": snippet(line)});
    let object =
        |fields: Vec<serde_json::Value>| serde_json::json!({"kind": "object", "fields": fields});
    let number = || serde_json::json!({"kind": "number"});
    let program = serde_json::json!({
        "schema_version": 2, "lang": "typescript", "frontend": "typescript 6.0.3",
        "modules": [
            {"file": "a.ts", "imports": [], "statements": [], "items": [
                interface("First", 1, vec![
                    field("own", object(vec![field("p", number())])),
                    field("far", named("Far", "b.ts")),
                    field("later", named("Later", "a.ts")),
                    field("tail", object(vec![field("q", serde_json::json!({"kind": "string"}))])),
                ]),
                interface("Later", 2, vec![
                    field("back", named("First", "a.ts")),
                    field("f", serde_json::json!({"kind": "function", "params": [], "returns": {"kind": "number"}})),
                ]),
                {"item": "type_alias", "name": "Bad", "exported": true, "type_params": [],
                 "ty": object(vec![field("k", serde_json::json!({"kind": "bigint"})), field("after", named("Unused", "a.ts"))]),
                 "snippet": snippet(3)},
                interface("Mid", 4, vec![field("v", number())]),
                interface("Unused", 5, vec![field("v", number())]),
            ]},
            {"file": "b.ts", "imports": [], "statements": [], "items": [
                interface("Far", 1, vec![field("back", named("Later", "a.ts"))]),
            ]},
        ],
        "unsupported": []
    });
    let s = generate(&Program::from_json(&program.to_string()).unwrap(), "demo");
    let header = |name: &str| {
        s.modules
            .iter()
            .find(|m| m.name == name)
            .unwrap()
            .header
            .clone()
    };
    let types = |header: &str| -> String {
        header
            .lines()
            .filter(|l| {
                l.starts_with("#[derive") || l.starts_with("pub ") || l.starts_with("    pub ")
            })
            .collect::<Vec<_>>()
            .join("\n")
    };
    assert_eq!(
        types(&header("a")),
        "#[derive(Debug, Clone, PartialEq, serde::Serialize)]\npub struct FirstOwn {\n    pub p: f64,\n\
         #[derive(Clone)]\npub struct Later {\n    pub back: First,\n    pub f: Rc<dyn Fn() -> f64>,\n\
         #[derive(Debug, Clone, PartialEq, serde::Serialize)]\npub struct FirstTail {\n    pub q: String,\n\
         #[derive(Clone)]\npub struct First {\n    pub own: FirstOwn,\n    pub far: crate::b::Far,\n    pub later: Later,\n    pub tail: FirstTail,\n\
         #[derive(Debug, Clone, PartialEq, serde::Serialize)]\npub struct Mid {\n    pub v: f64,\n\
         #[derive(Debug, Clone, PartialEq, serde::Serialize)]\npub struct Unused {\n    pub v: f64,",
        "{}",
        header("a")
    );
    assert_eq!(
        types(&header("b")),
        "#[derive(Clone)]\npub struct Far {\n    pub back: crate::a::Later,",
        "{}",
        header("b")
    );
    assert_eq!(s.notes, ["a.ts: Bad: 필드 k: bigint"]);
}
