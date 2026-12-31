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

/// `process.argv[1]` ends with the entry file's name (issue #190): the
/// runtime says `main.ts` by itself, another name is set before any module
/// runs.
#[test]
fn typescript_main_names_an_entry_file_that_is_not_main_ts() {
    let main = |entry: Option<&str>| {
        let mut program = Program::from_json(PROGRAM).unwrap();
        program.entry = entry.map(str::to_string);
        generate(&program, "demo").main_rs()
    };
    let plain = main(None);
    assert!(!plain.contains("set_script"), "{plain}");
    assert_eq!(main(Some("main.ts")), plain);
    assert_eq!(main(Some("app/main.ts")), plain);
    let named = main(Some("bin/todo.ts"));
    let at = |text: &str| named.find(text).unwrap_or_else(|| panic!("{named}"));
    assert!(at("    js::set_script(\"todo.ts\");\n") < at("main_ts::module_init();"));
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

/// A function parameter that is kept (issue #158) is taken shared, also one
/// that may be missing; one that is only called stays borrowed, and what a
/// kept parameter of another type means does not change. A function type
/// says what its functions do: `&mut` for a parameter they change, a
/// `Result` when they throw, nothing for one that gives nothing back.
#[test]
fn kept_functions_are_shared_and_function_types_say_what_they_do() {
    let number = serde_json::json!({"kind": "number"});
    let store = ir_named("main.ts", "Store");
    let param = |name: &str, ty: &serde_json::Value, more: &[&str]| {
        let mut p = serde_json::json!({"name": name, "ty": ty, "optional": false, "rest": false,
            "default": null, "pattern": null, "mutated": false});
        for key in more {
            p[*key] = true.into();
        }
        p
    };
    let function_type = |params: Vec<serde_json::Value>, returns: &str, throws: bool| {
        let mut ty =
            serde_json::json!({"kind": "function", "params": params, "returns": {"kind": returns}});
        if throws {
            ty["throws"] = true.into();
        }
        ty
    };
    let plain = function_type(vec![param("n", &number, &[])], "number", false);
    let maybe = serde_json::json!({"kind": "union", "types": [plain.clone(), {"kind": "null"}]});
    let command = function_type(vec![param("s", &store, &["mutated"])], "string", true);
    let look = function_type(vec![param("s", &store, &[])], "null", false);
    let nested = function_type(vec![param("f", &plain, &[])], "void", true);
    let mut items = vec![ir_interface(
        "Store",
        1,
        vec![
            ir_field("n", number.clone()),
            ir_field("run", command.clone()),
        ],
    )];
    let cases = [
        (
            "kept",
            param("f", &plain, &["kept"]),
            "f: Rc<dyn Fn(f64) -> f64>",
        ),
        ("called", param("f", &plain, &[]), "f: &dyn Fn(f64) -> f64"),
        (
            "kept_maybe",
            param("f", &maybe, &["kept"]),
            "f: Option<Rc<dyn Fn(f64) -> f64>>",
        ),
        (
            "called_maybe",
            param("f", &maybe, &[]),
            "f: Option<&dyn Fn(f64) -> f64>",
        ),
        (
            "commanded",
            param("f", &command, &[]),
            "f: &dyn Fn(&mut Store) -> Result<String, Exception>",
        ),
        (
            "looked",
            param("f", &look, &["kept"]),
            "f: Rc<dyn Fn(&Store)>",
        ),
        (
            "nested",
            param("f", &nested, &[]),
            "f: &dyn Fn(&Rc<dyn Fn(f64) -> f64>) -> Result<(), Exception>",
        ),
    ];
    for (i, (name, param, _)) in cases.iter().enumerate() {
        let mut function = ir_function(name, i + 2, number.clone());
        function["params"] = serde_json::json!([param]);
        items.push(function);
    }
    let program = ir_program("typescript", "main.ts", items);
    assert_eq!(
        serde_json::to_value(&program).unwrap(),
        serde_json::to_value(read_back(&program)).unwrap()
    );
    let s = generate(&program, "demo");
    for (name, _, taken) in &cases {
        assert_eq!(
            signature(&s, &format!("main_ts::{name}")).as_deref(),
            Some(format!("pub fn {name}({taken})").as_str()),
            "{name}"
        );
    }
    let code = &s.render_alone().files["src/main_ts.rs"];
    assert!(
        code.contains("    pub run: Rc<dyn Fn(&mut Store) -> Result<String, Exception>>,"),
        "{code}"
    );
    let (passed, log) = cargo_check(&s);
    assert!(passed, "{log}");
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

/// `render` writes one `impl` block per owner: the owners in the order of
/// their first slot, each with its slots in the module's order and then
/// the methods the model added, and after them the owners that have only
/// such methods, by name. The blocks were gathered by a look through all
/// the slots of the module for every owner (the square of a module's
/// classes; review of PR #122); this is what that wrote, to the byte.
#[test]
fn impl_blocks_follow_the_first_slot_of_each_owner() {
    let mut s = skeleton();
    let free = s.slot("a::describe").expect("a function").clone();
    s.slots.retain(|slot| slot.owner.is_none());
    let owned = [
        ("Zed", "one"),
        ("Book", "two"),
        ("Zed", "three"),
        ("Entry", "four"),
        ("Book", "five"),
    ];
    for (owner, name) in owned {
        s.slots.push(Slot {
            state: None,
            id: format!("a::{owner}::{name}"),
            owner: Some(owner.to_string()),
            name: name.to_string(),
            signature: Some(format!("pub fn {name}(&self)")),
            rule_body: None,
            ..free.clone()
        });
    }
    let mut filled = Filled::default();
    filled.functions.insert(
        "a::Zed::three".to_string(),
        "pub fn three(&self) {\n    3;\n}".to_string(),
    );
    let added = [
        ("a", "Oops", "late"),
        ("a", "Book", "more"),
        ("a", "Alone", "only"),
        ("main_ts", "Other", "there"),
    ];
    for (module, owner, name) in added {
        filled.set_method(module, owner, name, format!("fn {name}(&self) {{}}"));
    }
    let rendered = s.render(&filled);
    let a = &rendered.files["src/a.rs"];
    let blocks = &a[a.find("\nimpl Zed {").expect("the first block")..];
    assert_eq!(
        blocks,
        "\nimpl Zed {\n\n    pub fn one(&self) {\n        todo!()\n    }\n\n    pub fn three(&self) {\n        3;\n    }\n}\n\
         \nimpl Book {\n\n    pub fn two(&self) {\n        todo!()\n    }\n\n    pub fn five(&self) {\n        todo!()\n    }\n\n    fn more(&self) {}\n}\n\
         \nimpl Entry {\n\n    pub fn four(&self) {\n        todo!()\n    }\n}\n\
         \nimpl Alone {\n\n    fn only(&self) {}\n}\n\
         \nimpl Oops {\n\n    fn late(&self) {}\n}\n"
    );
    let main_ts = &rendered.files["src/main_ts.rs"];
    assert!(
        main_ts.ends_with("\nimpl Other {\n\n    fn there(&self) {}\n}\n"),
        "{main_ts}"
    );
    // Each is placed where it was written.
    let lines: Vec<&str> = a.lines().collect();
    let placed: Vec<&Placed> = rendered
        .placed
        .iter()
        .filter(|p| p.file == "src/a.rs" && p.id.matches("::").count() == 2)
        .collect();
    let ids: Vec<&str> = placed.iter().map(|p| p.id.as_str()).collect();
    assert_eq!(
        ids,
        [
            "a::Zed::one",
            "a::Zed::three",
            "a::Book::two",
            "a::Book::five",
            "a::Book::more",
            "a::Entry::four",
            "a::Alone::only",
            "a::Oops::late",
        ]
    );
    for p in placed {
        let name = p.id.rsplit("::").next().expect("a name");
        let first = lines[p.first_line - 1].trim_start();
        let first = first.strip_prefix("pub ").unwrap_or(first);
        assert!(first.starts_with(&format!("fn {name}(&self)")), "{p:?}");
        assert!(lines[p.last_line - 1].ends_with('}'), "{p:?}");
        assert!(p.first_line <= p.last_line, "{p:?}");
    }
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
        state: None,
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
        hints: Vec::new(),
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
        "sums",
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

/// Issue #161: a type parameter a Python class uses as a key is hashed:
/// itself (in a field or only in what a method gives back), through an
/// alias, and through a class declared after it. A hint that puts a type
/// without a hash there, or leaves the arguments out, is the model's.
#[test]
fn python_type_parameters_used_as_keys_are_hashed() {
    use serde_json::json;
    let param = |name: &str| json!({"kind": "type_param", "name": name});
    let of = |name: &str, args: Vec<serde_json::Value>| json!({"kind": "named", "name": name, "file": "main.py", "args": args});
    let int = || json!({"kind": "int"});
    let list = |element: serde_json::Value| json!({"kind": "array", "element": element});
    let generic = |mut item: serde_json::Value, params: &[&str]| {
        item["type_params"] = json!(params);
        item
    };
    let class = |name: &str, line: usize, params: &[&str], field: serde_json::Value| {
        let field = json!({"name": "held", "ty": field, "optional": false, "readonly": false,
            "is_static": false, "private": false, "initializer": null});
        generic(ir_class(name, line, vec![field]), params)
    };
    let mut counts = class("Counts", 5, &["T"], list(param("T")));
    let mut tally = ir_function("tally", 5, int());
    tally.as_object_mut().unwrap().remove("item");
    tally["returns"] = json!({"kind": "counter", "key": param("T"), "value": int()});
    counts["methods"] =
        json!([{"function": tally, "is_static": false, "private": false, "mutates_this": false}]);
    let key = json!({"kind": "tuple", "elements": [param("X"), int()]});
    let index = json!({"kind": "map", "key": key, "value": int()});
    let string = || json!({"kind": "string"});
    let float = || json!({"kind": "float"});
    let mut items = vec![
        class(
            "Outer",
            1,
            &["V", "K"],
            of("Inner", vec![param("K"), param("V")]),
        ),
        class("Inner", 2, &["A", "B"], of("Index", vec![param("A")])),
        generic(ir_alias("Index", 3, index), &["X"]),
        class("Plain", 4, &["T"], list(param("T"))),
        counts,
        ir_function("good", 6, of("Outer", vec![float(), string()])),
        ir_function("unhashed", 7, of("Outer", vec![string(), float()])),
        ir_function("listed", 8, of("Plain", vec![float()])),
        ir_function("bare", 9, of("Plain", vec![])),
    ];
    // `B` of `Inner` is in none of its fields, which Rust refuses.
    items[1]["fields"].as_array_mut().unwrap().push(json!({"name": "other", "ty": param("B"),
        "optional": false, "readonly": false, "is_static": false, "private": false, "initializer": null}));
    let s = generate(&ir_program("python", "main.py", items), "demo");
    let code = &s.render_alone().files["src/main_py.rs"];
    let hashed = "Clone + Eq + std::hash::Hash + std::fmt::Debug";
    let plain = "Clone + PartialEq + std::fmt::Debug";
    for expect in [
        "pub struct Outer<V, K: Eq + std::hash::Hash> {".to_string(),
        "pub struct Inner<A: Eq + std::hash::Hash, B> {".to_string(),
        "pub type Index<X> = IndexMap<(X, i64), i64>;".to_string(),
        "pub struct Plain<T> {".to_string(),
        "pub struct Counts<T: Eq + std::hash::Hash> {".to_string(),
        format!("impl<V: {plain}, K: {hashed}> Outer<V, K> {{"),
        format!("impl<T: {plain}> Plain<T> {{"),
        format!("impl<T: {hashed}> Counts<T> {{"),
        "pub fn tally(&self, a: i64) -> py::Counter<T, i64> {".to_string(),
        "pub fn good(a: &Outer<f64, String>) {".to_string(),
        "pub fn listed(a: &Plain<f64>) {".to_string(),
    ] {
        assert!(code.contains(&expect), "{expect}\n{code}");
    }
    let reason = |id: &str| s.slot(id).unwrap().unmapped.clone().unwrap_or_default();
    assert_eq!(
        reason("main_py::unhashed"),
        "매개변수 a: Outer의 키 K 자리에 온 f64"
    );
    assert_eq!(
        reason("main_py::bare"),
        "매개변수 a: 타입 인자를 다 적지 않은 제네릭 Plain[T]"
    );
    let (passed, report) = cargo_check(&s);
    assert!(passed, "{report}");
}

/// Issue #162: the same in TypeScript, for a `Map`, a `Set` and a `Record`,
/// in a class, an interface and an alias, itself or handed to another type.
/// What `Map` compares in a way of its own is refused with the reason: a
/// number, whose `NaN` and `-0` Rust cannot hash, and an object or a
/// tuple, which are the same key only when they are the same object.
#[test]
fn typescript_type_parameters_used_as_keys_are_hashed() {
    use serde_json::json;
    let param = |name: &str| json!({"kind": "type_param", "name": name});
    let number = || ir_kind("number");
    let string = || ir_kind("string");
    let map = |key: serde_json::Value, value: serde_json::Value| json!({"kind": "map", "key": key, "value": value});
    let class = |name: &str, line: usize, field: serde_json::Value| {
        let field = json!({"name": "held", "ty": field, "optional": false, "readonly": false,
            "is_static": false, "private": false, "initializer": null});
        ir_generic(ir_class(name, line, vec![field]), &["K"])
    };
    let pair = |a, b| json!({"kind": "tuple", "elements": [a, b]});
    let items = vec![
        class("Registry", 1, map(param("K"), number())),
        class("Seen", 2, json!({"kind": "set", "element": param("K")})),
        class("Plain", 3, ir_array(param("K"))),
        class(
            "Totals",
            4,
            json!({"kind": "record", "key": param("K"), "value": number()}),
        ),
        class("Pairs", 5, map(pair(param("K"), param("K")), number())),
        ir_generic(
            ir_interface(
                "Shelf",
                6,
                vec![
                    ir_field("uses", ir_applied("Registry", vec![param("A")])),
                    ir_field("rows", ir_applied("Table", vec![string(), param("B")])),
                ],
            ),
            &["A", "B"],
        ),
        ir_generic(
            ir_alias("Table", 7, map(param("R"), ir_array(param("C")))),
            &["R", "C"],
        ),
        ir_generic(
            ir_alias(
                "Nest",
                8,
                map(param("N"), ir_applied("Nest", vec![param("N")])),
            ),
            &["N"],
        ),
        ir_generic(
            ir_alias(
                "Step",
                9,
                ir_union(vec![
                    ir_object(vec![
                        ir_field("ok", ir_value(true)),
                        ir_field("seen", ir_applied("Seen", vec![param("S")])),
                    ]),
                    ir_object(vec![
                        ir_field("ok", ir_value(false)),
                        ir_field("last", param("T")),
                    ]),
                ]),
            ),
            &["S", "T"],
        ),
        ir_function(
            "good",
            10,
            ir_applied("Shelf", vec![ir_kind("boolean"), number()]),
        ),
        ir_function("listed", 11, ir_applied("Plain", vec![number()])),
        ir_function("numbers", 12, ir_applied("Registry", vec![number()])),
        ir_function(
            "tuples",
            13,
            ir_applied("Seen", vec![pair(string(), string())]),
        ),
        ir_interface("Point", 14, vec![ir_field("x", number())]),
        ir_function(
            "objects",
            15,
            ir_applied("Shelf", vec![ir_named("a.ts", "Point"), number()]),
        ),
        ir_alias("Both", 16, pair(string(), string())),
        ir_function(
            "named",
            17,
            ir_applied("Registry", vec![ir_named("a.ts", "Both")]),
        ),
    ];
    let s = generate(&ir_program("typescript", "a.ts", items), "demo");
    let code = &s.render_alone().files["src/a.rs"];
    let json = "#[derive(Debug, Clone, PartialEq, serde::Serialize)]\n";
    for expect in [
        format!("{json}pub struct Registry<K: Eq + std::hash::Hash> {{\n    pub held: IndexMap<K, f64>,\n}}"),
        format!("{json}pub struct Seen<K: Eq + std::hash::Hash> {{\n    pub held: IndexSet<K>,\n}}"),
        format!("{json}pub struct Totals<K: Eq + std::hash::Hash> {{\n    pub held: IndexMap<K, f64>,\n}}"),
        format!("{json}pub struct Plain<K> {{\n    pub held: Vec<K>,\n}}"),
        format!("{json}pub struct Shelf<A: Eq + std::hash::Hash, B> {{\n    pub uses: Registry<A>,\n    pub rows: Table<String, B>,\n}}"),
        "pub type Table<R, C> = IndexMap<R, Vec<C>>;".to_string(),
        "pub struct Nest<N: Eq + std::hash::Hash>(pub IndexMap<N, Nest<N>>);".to_string(),
        "impl<N: Eq + std::hash::Hash> std::ops::Deref for Nest<N> {".to_string(),
        "pub enum Step<S: Eq + std::hash::Hash, T> {".to_string(),
        "impl<S: Eq + std::hash::Hash, T> Step<S, T> {".to_string(),
        "impl<S: Eq + std::hash::Hash + serde::Serialize, T: serde::Serialize> serde::Serialize for Step<S, T> {\n    fn serialize<S2: serde::Serializer>(&self, s: S2) -> Result<S2::Ok, S2::Error> {\n".to_string(),
        "impl<K: Clone + Eq + std::hash::Hash + std::fmt::Debug> Registry<K> {".to_string(),
        "impl<K: Clone + PartialEq + std::fmt::Debug> Plain<K> {".to_string(),
        "pub fn good(a: &Shelf<bool, f64>) {".to_string(),
        "pub fn listed(a: &Plain<f64>) {".to_string(),
    ] {
        assert!(code.contains(&expect), "{expect}\n{code}");
    }
    let reason = |id: &str| s.slot(id).unwrap().unmapped.clone().unwrap_or_default();
    for (id, why) in [
        ("a::numbers", "매개변수 a: Registry의 키 K 자리에 온 f64"),
        (
            "a::tuples",
            "매개변수 a: Seen의 키 K 자리에 온 (String, String)",
        ),
        ("a::objects", "매개변수 a: Shelf의 키 A 자리에 온 Point"),
        ("a::named", "매개변수 a: Registry의 키 K 자리에 온 Both"),
    ] {
        assert_eq!(reason(id), why);
    }
    assert!(
        s.notes
            .contains(&"a.ts: Pairs: 필드 held: 키가 (K, K)인 Map/Record".to_string()),
        "{:?}",
        s.notes
    );
    let (passed, report) = cargo_check(&s);
    assert!(passed, "{report}");
}

/// A literal type of any value.
fn ir_value(value: impl Into<serde_json::Value>) -> serde_json::Value {
    serde_json::json!({"kind": "literal", "value": value.into()})
}

/// The unions of `tagged_json/expected.rs`.
fn unions_told_apart_by_a_boolean_or_a_number() -> Vec<serde_json::Value> {
    let string = || ir_kind("string");
    let mut note = ir_field("s", string());
    note["optional"] = true.into();
    vec![
        ir_generic(
            ir_alias(
                "Result",
                1,
                ir_union(vec![
                    ir_object(vec![
                        ir_field("ok", ir_value(true)),
                        ir_field(
                            "value",
                            serde_json::json!({"kind": "type_param", "name": "T"}),
                        ),
                    ]),
                    ir_object(vec![
                        ir_field("ok", ir_value(false)),
                        ir_field("whyNot", string()),
                    ]),
                ]),
            ),
            &["T"],
        ),
        ir_alias(
            "Reply",
            2,
            ir_union(vec![
                ir_object(vec![
                    ir_field("status", ir_value(200)),
                    ir_field("body", string()),
                ]),
                ir_object(vec![
                    ir_field("status", ir_union(vec![ir_value(301), ir_value(-1)])),
                    ir_field("body", string()),
                    ir_field("to", ir_union(vec![string(), ir_kind("null")])),
                ]),
                ir_object(vec![
                    ir_field("status", ir_value(1.5)),
                    ir_field("body", string()),
                ]),
            ]),
        ),
        // Interfaces, the tag in the middle, and fields with the names the
        // code around them could have.
        ir_interface(
            "Found",
            3,
            vec![
                ir_field("object", string()),
                ir_field("found", ir_value(true)),
                note,
            ],
        ),
        ir_interface("Missing", 4, vec![ir_field("found", ir_value(false))]),
        ir_alias(
            "Lookup",
            5,
            ir_union(vec![ir_named("a.ts", "Found"), ir_named("a.ts", "Missing")]),
        ),
    ]
}

/// What the rules write for those, as `types_told_apart...` compares it.
#[allow(clippy::all)]
mod tagged_json {
    include!("tagged_json/expected.rs");
}

/// Issue #162: an object union whose tag is a boolean or a number is an
/// enum as one with a string tag is. The JSON is written by hand, for a
/// serde tag is a string only; the code here is the rules' own
/// ([`tagged_json`], compared whole), and its JSON is what `JSON.stringify`
/// writes for the same objects.
#[test]
fn unions_told_apart_by_a_boolean_or_a_number_write_the_json_of_the_original() {
    use runtime_js_tests::json_stringify;
    use tagged_json::{Found, Lookup, Missing, Reply, Result2};
    let items = unions_told_apart_by_a_boolean_or_a_number();
    let s = generate(&ir_program("typescript", "a.ts", items), "demo");
    let expected = include_str!("tagged_json/expected.rs");
    let (_, expected) = expected.split_once("\n\n").unwrap();
    assert_eq!(declarations(&s), expected.trim_end());
    assert!(s.notes.is_empty(), "{:?}", s.notes);
    let (passed, report) = cargo_check(&s);
    assert!(passed, "{report}");

    let text = |s: &str| s.to_string();
    let results = [
        Result2::True { value: vec![1.0] },
        Result2::False {
            why_not: text("no"),
        },
    ];
    assert_eq!(
        json_stringify(&results, 0),
        r#"[{"ok":true,"value":[1]},{"ok":false,"whyNot":"no"}]"#
    );
    assert_eq!(results.each_ref().map(Result2::ok), [true, false]);
    let replies = [
        Reply::V200 { body: text("b") },
        Reply::V301 {
            body: text(""),
            to: Some(text("/")),
        },
        Reply::Minus1 {
            body: text(""),
            to: None,
        },
        Reply::V1Point5 { body: text("") },
    ];
    assert_eq!(
        json_stringify(&replies, 0),
        r#"[{"status":200,"body":"b"},{"status":301,"body":"","to":"/"},{"status":-1,"body":"","to":null},{"status":1.5,"body":""}]"#
    );
    assert_eq!(
        replies.each_ref().map(Reply::status),
        [200.0, 301.0, -1.0, 1.5]
    );
    assert_eq!(replies[0].body(), "b");
    let found = |s| Lookup::True {
        object: text("o"),
        s,
    };
    let lookups = [found(Some(text("n"))), found(None), Lookup::False];
    assert_eq!(
        json_stringify(&lookups, 0),
        r#"[{"object":"o","found":true,"s":"n"},{"object":"o","found":true},{"found":false}]"#
    );
    assert_eq!(lookups.each_ref().map(Lookup::found), [true, true, false]);
    // The interfaces themselves stay structs, with the JSON of their variant.
    let alone = Found {
        object: text("o"),
        found: true,
        s: None,
    };
    assert_eq!(json_stringify(&alone, 0), json_stringify(&lookups[1], 0));
    let missing = Missing { found: false };
    assert_eq!(json_stringify(&missing, 0), json_stringify(&lookups[2], 0));
}

/// Which field tells a union apart: a string still comes first, wherever
/// it stands. What tells nothing apart is refused as before: one value in
/// two members, a tag that can be absent or be both, and values of two
/// kinds, for which there is no type.
#[test]
fn a_boolean_or_a_number_tells_a_union_apart_only_when_each_value_is_one_member() {
    let member = |tag: serde_json::Value, own: &str| {
        ir_object(vec![ir_field("tag", tag), ir_field(own, ir_kind("number"))])
    };
    let of = |members: Vec<serde_json::Value>| {
        let alias = ir_alias("Either", 1, ir_union(members));
        generate(&ir_program("typescript", "a.ts", vec![alias]), "demo")
    };
    let refused = ["a.ts: Either: 타입 Either: 유니언 타입 object | object"];
    let mut maybe = member(ir_value(true), "a");
    maybe["fields"][0]["optional"] = true.into();
    for members in [
        vec![member(ir_value(true), "a"), member(ir_value(true), "b")],
        vec![maybe, member(ir_value(false), "b")],
        vec![
            member(ir_kind("boolean"), "a"),
            member(ir_value(false), "b"),
        ],
        vec![member(ir_value(1), "a"), member(ir_value(true), "b")],
        vec![member(ir_value("x"), "a"), member(ir_value(1), "b")],
    ] {
        assert_eq!(of(members).notes, refused);
    }

    let both = |ok: bool, kind: &str| {
        ir_object(vec![
            ir_field("ok", ir_value(ok)),
            ir_field("kind", ir_literal(kind)),
        ])
    };
    let s = of(vec![both(true, "done"), both(false, "failed")]);
    let header = &s.modules[0].header;
    assert!(
        header.contains("#[serde(tag = \"kind\")]\npub enum Either {\n    #[serde(rename = \"done\")]\n    Done {\n        ok: bool,\n    },"),
        "{header}"
    );

    // A member with a function has no JSON.
    let call = serde_json::json!({"kind": "function", "params": [], "returns": ir_kind("void")});
    let later = ir_object(vec![
        ir_field("tag", ir_value(false)),
        ir_field("run", call),
    ]);
    let s = of(vec![member(ir_value(true), "a"), later]);
    let header = &s.modules[0].header;
    assert!(
        header.contains("#[derive(Clone)]\npub enum Either {\n    True {\n        a: f64,\n    },\n    False {\n        run: Rc<dyn Fn()>,\n    },\n}"),
        "{header}"
    );
    assert!(!header.contains("Serialize"), "{header}");
    let (passed, report) = cargo_check(&s);
    assert!(passed, "{report}");
}

/// A Python class of `params` with these fields, for the tests of PR #172's
/// review.
fn ir_generic_class(
    name: &str,
    line: usize,
    params: &[&str],
    fields: &[(&str, serde_json::Value)],
) -> serde_json::Value {
    let fields = fields.iter().map(|(name, ty)| {
        serde_json::json!({"name": name, "ty": ty, "optional": false, "readonly": false,
            "is_static": false, "private": false, "initializer": null})
    });
    let mut class = ir_class(name, line, fields.collect());
    class["type_params"] = serde_json::json!(params);
    class
}

/// Review of PR #172: each level of `Cell[Cell[Cell[T]]]` was read twice,
/// so 24 levels took four seconds and 50 would have taken years.
#[test]
fn type_arguments_fifty_deep_are_read_in_time() {
    use serde_json::json;
    let param = json!({"kind": "type_param", "name": "T"});
    let of = |name: &str, arg: serde_json::Value| json!({"kind": "named", "name": name, "file": "main.py", "args": [arg]});
    let mut held = of("Keys", param.clone());
    for _ in 0..50 {
        held = of("Cell", held);
    }
    let keys = json!({"kind": "set", "element": param});
    let list = json!({"kind": "array", "element": param});
    let items = vec![
        ir_generic_class("Keys", 1, &["T"], &[("held", keys)]),
        ir_generic_class("Cell", 2, &["T"], &[("held", list)]),
        ir_generic_class("Holder", 3, &["T"], &[("held", held)]),
    ];
    let program = ir_program("python", "main.py", items);
    let (done, wait) = std::sync::mpsc::channel();
    std::thread::spawn(move || done.send(declarations(&generate(&program, "demo"))));
    let code = wait
        .recv_timeout(std::time::Duration::from_secs(60))
        .expect("the types are read within a minute");
    let held = format!("{}Keys<T>{}", "Cell<".repeat(50), ">".repeat(50));
    // What `Keys` asks of its parameter reaches the outermost class.
    for expect in [
        format!("pub struct Holder<T: Eq + std::hash::Hash> {{\n    pub held: {held},\n}}"),
        "pub struct Cell<T> {\n    pub held: Vec<T>,\n}".to_string(),
    ] {
        assert!(code.contains(&expect), "{expect}\n{code}");
    }
}

/// Review of PR #172: a type parameter was written with its name as it is.
/// `String` made every text field of the class the parameter, `T` hid the
/// class `_T` (`T` in Rust), both without a word, and `type` did not build.
#[test]
fn a_type_parameter_hides_no_other_type() {
    use serde_json::json;
    let param = |name: &str| json!({"kind": "type_param", "name": name});
    let named = |name: &str| json!({"kind": "named", "name": name, "file": "main.py", "args": []});
    let string = || json!({"kind": "string"});
    let index = json!({"kind": "map", "key": param("type"), "value": param("Type")});
    let mut keyed = ir_generic_class("Keyed", 4, &["type", "Type"], &[("held", index)]);
    let mut get = ir_function("get", 4, param("type"));
    get.as_object_mut().unwrap().remove("item");
    get["returns"] = param("Type");
    keyed["methods"] =
        json!([{"function": get, "is_static": false, "private": false, "mutates_this": false}]);
    let items = vec![
        ir_generic_class("_T", 1, &[], &[("n", json!({"kind": "int"}))]),
        ir_generic_class("Mix", 2, &["T"], &[("a", param("T")), ("b", named("_T"))]),
        ir_generic_class(
            "Tag",
            3,
            &["String"],
            &[("held", param("String")), ("name", string())],
        ),
        keyed,
        ir_generic_class("Plain", 5, &["K_co"], &[("held", param("K_co"))]),
    ];
    let s = generate(&ir_program("python", "main.py", items), "demo");
    let code = &s.render_alone().files["src/main_py.rs"];
    for expect in [
        "pub struct Mix<T2> {\n    pub a: T2,\n    pub b: T,\n}",
        "pub struct Tag<String2> {\n    pub held: String2,\n    pub name: String,\n}",
        "pub struct Keyed<Type2: Eq + std::hash::Hash, Type> {\n    pub held: IndexMap<Type2, Type>,\n}",
        "> Keyed<Type2, Type> {",
        "pub fn get(&self, a: &Type2) -> Type {",
        "pub struct Plain<K_co> {",
    ] {
        assert!(code.contains(expect), "{expect}\n{code}");
    }
    let (passed, report) = cargo_check(&s);
    assert!(passed, "{report}");

    // A type of the source with the parameter's name is hidden there too.
    let number = || json!({"kind": "number"});
    let mut client = ir_interface("Client", 2, vec![ir_field("o", param("Options"))]);
    client["type_params"] = json!(["Options"]);
    let options = ir_interface("Options", 1, vec![ir_field("n", number())]);
    let program = ir_program("typescript", "a.ts", vec![options, client]);
    let code = declarations(&generate(&program, "demo"));
    assert!(
        code.contains("pub struct Client<Options> {\n    pub o: Options,\n}"),
        "{code}"
    );
}

/// Issue #205: Python's `class T[T]` has a parameter of its own name. In
/// `impl<T> T<T>` the type is the parameter, which takes no argument
/// (E0109), so the parameter gets another name.
#[test]
fn a_type_parameter_named_like_its_own_class_is_renamed() {
    use serde_json::json;
    let t = || json!({"kind": "type_param", "name": "T"});
    let mut class = ir_generic_class("T", 1, &["T"], &[("held", t())]);
    let mut get = ir_function("get", 1, json!({"kind": "int"}));
    get.as_object_mut().unwrap().remove("item");
    get["returns"] = t();
    class["methods"] =
        json!([{"function": get, "is_static": false, "private": false, "mutates_this": false}]);
    let own = json!({"kind": "named", "name": "T", "file": "main.py", "args": [t()]});
    let items = vec![
        class,
        ir_generic_class("Pair", 2, &["T"], &[("left", t()), ("right", own)]),
    ];
    let s = generate(&ir_program("python", "main.py", items), "demo");
    let code = &s.render_alone().files["src/main_py.rs"];
    for expect in [
        "pub struct T<T2> {\n    pub held: T2,\n}",
        "> T<T2> {",
        "pub fn get(&self, a: i64) -> T2 {",
        "pub struct Pair<T2> {\n    pub left: T2,\n    pub right: T<T2>,\n}",
    ] {
        assert!(code.contains(expect), "{expect}\n{code}");
    }
    let (passed, report) = cargo_check(&s);
    assert!(passed, "{report}");
}

/// Review of PR #172: a generic type that holds itself gets its `Box` and,
/// where its parameter is a key, the bound too, an alias made a struct as
/// well; a parameter with another name in Rust is found by that one.
#[test]
fn a_generic_type_that_holds_itself_keeps_its_bounds() {
    use serde_json::json;
    let param = |name: &str| json!({"kind": "type_param", "name": name});
    let of = |name: &str, args: Vec<serde_json::Value>| json!({"kind": "named", "name": name, "file": "a.py", "args": args});
    let or_none = |ty: serde_json::Value| json!({"kind": "union", "types": [ty, {"kind": "null"}]});
    let dict = |key, value| json!({"kind": "map", "key": key, "value": value});
    let scope = or_none(of("Scope", vec![param("K"), param("V")]));
    let mut tree = ir_alias("Tree", 3, dict(param("K"), of("Tree", vec![param("K")])));
    tree["type_params"] = json!(["K"]);
    let items = vec![
        ir_generic_class(
            "Node",
            1,
            &["T"],
            &[
                ("data", param("T")),
                ("next", or_none(of("Node", vec![param("T")]))),
            ],
        ),
        ir_generic_class(
            "Scope",
            2,
            &["K", "V"],
            &[("values", dict(param("K"), param("V"))), ("outer", scope)],
        ),
        tree,
        ir_generic_class("Link", 4, &["type"], &[("held", or_none(param("type")))]),
        ir_generic_class(
            "Chain",
            5,
            &[],
            &[("link", of("Link", vec![of("Chain", vec![])]))],
        ),
    ];
    let s = generate(&ir_program("python", "a.py", items), "demo");
    let code = &s.modules[0].header;
    for expected in [
        "pub struct Node<T> {\n    pub data: T,\n    pub next: Option<Box<Node<T>>>,\n}",
        "pub struct Scope<K: Eq + std::hash::Hash, V> {\n    pub values: IndexMap<K, V>,\n    pub outer: Option<Box<Scope<K, V>>>,\n}",
        "pub struct Tree<K: Eq + std::hash::Hash>(pub IndexMap<K, Tree<K>>);",
        "impl<K: Eq + std::hash::Hash> std::ops::Deref for Tree<K> {",
        "pub struct Link<Type> {\n    pub held: Option<Type>,\n}",
        "pub struct Chain {\n    pub link: Box<Link<Chain>>,\n}",
    ] {
        assert!(code.contains(expected), "{expected}\n{code}");
    }
    let (passes, log) = cargo_check(&s);
    assert!(passes, "{log}");

    // The same with parameters that have another name in Rust.
    let mut deep = ir_alias(
        "Deep",
        2,
        dict(param("type"), of("Deep", vec![param("type")])),
    );
    deep["type_params"] = json!(["type"]);
    let next = or_none(of("Named", vec![param("String")]));
    let fields = [
        ("name", json!({"kind": "string"})),
        ("value", param("String")),
        ("next", next),
    ];
    let items = vec![ir_generic_class("Named", 1, &["String"], &fields), deep];
    let s = generate(&ir_program("python", "a.py", items), "demo");
    let code = &s.modules[0].header;
    for expected in [
        "pub struct Named<String2> {\n    pub name: String,\n    pub value: String2,\n    pub next: Option<Box<Named<String2>>>,\n}",
        "pub struct Deep<Type: Eq + std::hash::Hash>(pub IndexMap<Type, Deep<Type>>);",
    ] {
        assert!(code.contains(expected), "{expected}\n{code}");
    }
    let (passes, log) = cargo_check(&s);
    assert!(passes, "{log}");
}

/// Review of PR #172: the reason of a hint without type arguments named all
/// parameters of the class at every such hint, so a source of 182 KB gave
/// a report of 108 MB.
#[test]
fn a_reason_names_the_first_type_parameters() {
    use serde_json::json;
    let long = "L".repeat(41);
    let params: Vec<String> = (0..4000).map(|i| format!("T{i}")).collect();
    let many: Vec<&str> = params.iter().map(String::as_str).collect();
    let held = |name: &str| [("held", json!({"kind": "type_param", "name": name}))];
    let bare = |name: &str| json!({"kind": "named", "name": name, "file": "main.py", "args": []});
    let items = vec![
        ir_generic_class("Many", 1, &many, &held("T0")),
        ir_generic_class("Three", 2, &["A", "B", &long], &held("A")),
        ir_function("many", 3, bare("Many")),
        ir_function("three", 4, bare("Three")),
    ];
    let s = generate(&ir_program("python", "main.py", items), "demo");
    let reason = |id: &str| s.slot(id).unwrap().unmapped.clone().unwrap_or_default();
    assert_eq!(
        reason("main_py::many"),
        "매개변수 a: 타입 인자를 다 적지 않은 제네릭 Many[T0, T1, T2 외 3997개]"
    );
    assert_eq!(
        reason("main_py::three"),
        format!(
            "매개변수 a: 타입 인자를 다 적지 않은 제네릭 Three[A, B, {}...]",
            "L".repeat(40)
        )
    );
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

/// `main` tells the runtime's `sum` which Python the original ran with
/// (issue #188): only for a program that may add floats, only below 3.14,
/// and the version that ran the cases before the frontend's own.
#[test]
fn python_main_names_the_version_a_float_sum_depends_on() {
    let main = |fixture: &str, frontend: &str, ran: Option<&str>| {
        let mut program = python_fixture(fixture);
        program.frontend = frontend.into();
        program.python = ran.map(str::to_string);
        generate(&program, "demo").main_rs()
    };
    let text = main("sums", "python 3.13.15", None);
    let call = text.find("    py::set_python_minor(13);\n").expect(&text);
    assert!(call < text.find("ledger::main_guard();").unwrap(), "{text}");
    assert!(
        main("sums", "python 3.14.9", Some("3.12.3")).contains("    py::set_python_minor(12);\n")
    );
    for (fixture, frontend, ran) in [
        ("sums", "python 3.14.0", None),
        ("sums", "python 3.12.3", Some("3.14.9")),
        ("commands", "python 3.12.3", None),
    ] {
        let text = main(fixture, frontend, ran);
        assert!(!text.contains("set_python_minor"), "{fixture}: {text}");
    }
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
    let map = types::RTy::Map(Box::new(types::RTy::Str), Box::new(types::RTy::I64));
    assert_eq!(
        rule_initializer_py(&map, Some("field(default_factory=OrderedDict)")).as_deref(),
        Some("IndexMap::new()")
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

/// A source name that would write a line of its own into the generated
/// Rust if `end` ended the comment it is shown in (issue #136).
fn ir_line_writer(base: &str, end: &str) -> String {
    format!("{base}{end}pub const INJECTED: u8 = 7;{end}//")
}

fn ir_const(name: &str, line: usize, ty: serde_json::Value, more: &str) -> serde_json::Value {
    let mut c = serde_json::json!({"item": "const", "name": name, "exported": true, "ty": ty,
        "literal": null, "snippet": ir_snippet(line)});
    let more: serde_json::Map<String, serde_json::Value> = serde_json::from_str(more).unwrap();
    c.as_object_mut().unwrap().extend(more);
    c
}

fn ir_class(name: &str, line: usize, fields: Vec<serde_json::Value>) -> serde_json::Value {
    serde_json::json!({"item": "class", "name": name, "exported": true, "type_params": [],
        "extends": null, "error_chain": [], "fields": fields, "constructor": null, "methods": [],
        "snippet": ir_snippet(line)})
}

/// A program of `lang` that puts a name, a file name or a type's text of
/// the source in every comment and note the skeleton writes, each made by
/// [`ir_line_writer`] with `end`.
fn ir_line_writers(lang: &str, end: &str) -> Program {
    let name = |base: &str| ir_line_writer(base, end);
    let string = || serde_json::json!({"kind": "string"});
    let other = || serde_json::json!({"kind": "other", "text": name("Odd")});
    let class_field = |base: &str, ty: serde_json::Value, is_static: bool, init: &str| {
        serde_json::json!({"name": name(base), "ty": ty, "optional": false, "readonly": false,
            "is_static": is_static, "private": false, "initializer": init})
    };
    let (extension, items) = match lang {
        "typescript" => {
            let variant = |value: &str, own: &str| {
                ir_object(vec![
                    ir_field(&name("kind"), ir_literal(value)),
                    ir_field(&name("shared"), string()),
                    ir_field(own, string()),
                ])
            };
            let union = serde_json::json!({"kind": "union",
                "types": [variant(&name("in"), "left"), variant("out", "right")]});
            let items = vec![
                ir_alias("Move", 1, union),
                ir_interface("Bad", 2, vec![ir_field(&name("odd"), other())]),
                ir_const(&name("seen"), 3, string(), r#"{"mutated": true}"#),
                ir_const(&name("marks"), 4, other(), r#"{"mutated": true}"#),
                ir_function(&name("run"), 5, other()),
            ];
            (".ts", items)
        }
        "python" => {
            let mut raised = ir_class(&name("Failed"), 3, Vec::new());
            raised["error_chain"] = serde_json::json!([name("Failed"), "Exception"]);
            raised["extends"] = serde_json::json!({"kind": "error"});
            let items = vec![
                ir_class(
                    &name("Rate"),
                    1,
                    vec![
                        class_field("unit", string(), true, "\"EUR\""),
                        class_field("size", serde_json::json!({"kind": "int"}), false, "0"),
                    ],
                ),
                serde_json::json!({"item": "enum", "name": name("Color"), "exported": true,
                    "base": "Enum", "snippet": ir_snippet(2),
                    "members": [{"name": name("RED"), "value": name("red"), "source": "'red'"}]}),
                raised,
                ir_const(&name("seen"), 4, string(), r#"{"mutated": true}"#),
                ir_function(&name("run"), 5, other()),
            ];
            (".py", items)
        }
        "c" => {
            let int =
                || serde_json::json!({"kind": "c_int", "bits": 32, "signed": true, "name": "int"});
            let pointer =
                serde_json::json!({"kind": "c_pointer", "target": int(), "const_target": false});
            let items = vec![
                ir_interface(&name("point"), 1, vec![ir_field(&name("x"), int())]),
                ir_interface(&name("node"), 2, vec![ir_field(&name("next"), pointer)]),
                serde_json::json!({"item": "enum", "name": name("color"), "exported": true,
                    "base": "enum", "snippet": ir_snippet(3),
                    "members": [{"name": name("RED"), "value": 0, "source": "0"}]}),
                ir_alias(&name("count"), 4, int()),
                ir_alias(&name("strange"), 5, other()),
                ir_const(&name("LIMIT"), 6, int(), r#"{"literal": 5}"#),
                ir_const(&name("total"), 7, int(), r#"{"mutated": true}"#),
                ir_function(&name("run"), 8, other()),
            ];
            (".c", items)
        }
        "go" => {
            let int =
                || serde_json::json!({"kind": "go_int", "bits": 64, "signed": true, "name": "int"});
            let mut named = ir_alias(&name("Level"), 3, int());
            named["defined"] = true.into();
            let mut asks = ir_interface(&name("Shower"), 4, Vec::new());
            let mut show = ir_function("Show", 4, int());
            show.as_object_mut().unwrap().remove("item");
            asks["methods"] = serde_json::json!([{"function": show, "is_static": false,
                "private": false, "mutates_this": false}]);
            let items = vec![
                ir_class(&name("Point"), 1, vec![class_field("X", int(), false, "")]),
                ir_alias(&name("Count"), 2, int()),
                named,
                asks,
                ir_class(
                    &name("Node"),
                    5,
                    vec![class_field("Odd", other(), false, "")],
                ),
                ir_const(&name("limit"), 6, int(), r#"{"literal": 5}"#),
                ir_const(
                    &name("verbose"),
                    7,
                    int(),
                    r#"{"variable": true, "flag_target": true}"#,
                ),
                ir_const(
                    &name("ready"),
                    8,
                    int(),
                    r#"{"variable": true, "init_order": 0}"#,
                ),
                ir_const(
                    &name("total"),
                    9,
                    int(),
                    r#"{"variable": true, "init_order": 1, "mutated": true}"#,
                ),
                ir_function(&name("Run"), 10, other()),
            ];
            (".go", items)
        }
        _ => unreachable!(),
    };
    let file = format!("{}{extension}", name("lines"));
    let mut module = serde_json::json!({"file": file, "statements": [], "items": items,
        "imports": [{"from": name("./gone"), "file": file,
            "names": [{"name": "default", "alias": "gone", "type_only": false},
                      {"name": name("lost"), "alias": "lost", "type_only": false}]}]});
    if lang == "go" {
        module["imports"] = serde_json::json!([]);
        module["package"] = serde_json::json!({"dir": ".", "name": "lines", "path": name("lines")});
    }
    serde_json::from_value(serde_json::json!({
        "schema_version": 2, "lang": lang, "frontend": lang, "modules": [module],
        "unsupported": [{"file": file, "line": 9, "column": 1, "construct": name("label"),
            "excerpt": name("again:")}]
    }))
    .unwrap()
}

/// The files the skeleton writes from the source, without the runtime, and
/// after them the outline of the prompts.
fn files_of_the_rules(s: &Skeleton) -> BTreeMap<String, String> {
    let mut files = s.render_alone().files;
    for (path, _) in s.runtime().files() {
        files.remove(path);
    }
    files.insert("the outline".into(), s.outline(&Filled::default()));
    files
}

/// Issue #136: a name with a newline ended the `///` it was shown in, and
/// the rest of it was code of the crate. Whatever ends or turns a line in a
/// name comes out as its visible escape: with each such character, the
/// crate, the outline of the prompts and the notes are what the same
/// program with a space in its place gives, but for the escape. No rule
/// writes the character anywhere else. `comments` are the starts of the
/// module's comments that show a name, with `@` for what
/// [`ir_line_writer`] adds to it.
fn names_stay_on_their_line(lang: &str, comments: &[&str], notes: usize) {
    let plain = generate(&ir_line_writers(lang, " "), "demo");
    let plain_files = files_of_the_rules(&plain);
    let injected = " pub const INJECTED: u8 = 7; //";
    let shown: Vec<String> = plain_files[&format!("src/{}.rs", plain.modules[0].name)]
        .lines()
        .map(str::trim_start)
        .filter(|l| l.starts_with("//") && l.contains(injected))
        .map(|l| l.replace(injected, "@"))
        .collect();
    assert!(
        shown.len() == comments.len() && shown.iter().zip(comments).all(|(l, c)| l.starts_with(c)),
        "{shown:#?}"
    );
    assert_eq!(plain.notes.len(), notes, "{:#?}", plain.notes);
    for (end, escape) in [
        ("\n", "\\n"),
        ("\r", "\\r"),
        ("\r\n", "\\r\\n"),
        ("\u{1b}", "\\u{1b}"),
        ("\u{85}", "\\u{85}"),
        ("\u{2028}", "\\u{2028}"),
        ("\u{2029}", "\\u{2029}"),
        ("\u{202a}", "\\u{202a}"),
        ("\u{202e}", "\\u{202e}"),
        ("\u{2066}", "\\u{2066}"),
        ("\u{2069}", "\\u{2069}"),
    ] {
        let s = generate(&ir_line_writers(lang, end), "demo");
        for (path, text) in files_of_the_rules(&s) {
            assert!(
                !path.ends_with(".rs") || !idents(&text).contains("INJECTED"),
                "{escape} {path}\n{text}"
            );
            assert_eq!(
                text.replace(escape, " "),
                plain_files[&path],
                "{escape} {path}"
            );
        }
        let shown: Vec<String> = s.notes.iter().map(|n| n.replace(escape, " ")).collect();
        assert_eq!(shown, plain.notes, "{escape}");
    }
}

#[test]
fn typescript_names_stay_on_their_line() {
    names_stay_on_their_line(
        "typescript",
        &[
            "//! Converted from `lines@.ts` by rustport.",
            "/// `seen@`, which functions change.",
            "/// `.kind@` of the TypeScript value.",
            "/// `.shared@` (every variant has it).",
            "/// `marks@`, which functions change.",
        ],
        6,
    );
}

#[test]
fn python_names_stay_on_their_line() {
    names_stay_on_their_line(
        "python",
        &[
            "//! Converted from `lines@.py` by rustport.",
            "/// `seen@`, which functions change.",
            "/// Class attributes of `Rate@`.",
            "/// `class Color@(Enum)`: the members in declaration order.",
        ],
        4,
    );
}

#[test]
fn c_names_stay_on_their_line() {
    names_stay_on_their_line(
        "c",
        &[
            "//! Converted from C `lines@.c` by rustport.",
            "/// C `struct point@`.",
            "// C `struct node@` (Rust `NodePubConstInjectedU87`) is written",
            "/// C `enum color@`.",
            "/// C `RED@`.",
            "/// C `typedef count@`.",
            "// C `typedef strange@` (Rust `StrangePubConstInjectedU87`) is written",
            "/// C `LIMIT@`.",
            "/// `total@`, which functions change.",
        ],
        5,
    );
}

#[test]
fn go_names_stay_on_their_line() {
    names_stay_on_their_line(
        "go",
        &[
            "//! Converted from Go package `lines@` (lines@.go) by rustport.",
            "/// Go `type Point@ struct` (lines@.go).",
            "/// Go `type Count@ = ...`.",
            "/// Go `type Level@ ...` (lines@.go): a type of its own",
            "/// Go `type Shower@ interface`.",
            "// Go `type Node@` (Rust `NodePubConstInjectedU87`) is written",
            "/// Go `const limit@`.",
            "/// Go `var verbose@`, the destination of a `flag.*Var(&verbose@, ..)`",
            "/// Go `var ready@`: computed once",
            "/// `total@`, which functions change.",
        ],
        3,
    );
}

/// The identifiers of Rust code, without its comments and strings.
fn idents(code: &str) -> BTreeSet<String> {
    fn walk(tokens: proc_macro2::TokenStream, out: &mut BTreeSet<String>) {
        for token in tokens {
            match token {
                proc_macro2::TokenTree::Group(g) => walk(g.stream(), out),
                proc_macro2::TokenTree::Ident(i) => {
                    out.insert(i.to_string());
                }
                _ => {}
            }
        }
    }
    let mut out = BTreeSet::new();
    let tokens = code.parse().unwrap_or_else(|e| panic!("{e}\n{code}"));
    walk(tokens, &mut out);
    out
}

/// The union of issue #136, whose discriminant and common field hold a
/// newline: the accessors and their comments, line for line, and the crate
/// builds. A name in Hangul stays as it is written.
#[test]
fn a_discriminant_with_a_newline_stays_in_its_comment() {
    let union = |tag: &str, shared: &str| {
        let variant = |value: &str| {
            ir_object(vec![
                ir_field(tag, ir_literal(value)),
                ir_field(shared, serde_json::json!({"kind": "number"})),
            ])
        };
        let types = serde_json::json!({"kind": "union", "types": [variant("a"), variant("b")]});
        generate(
            &ir_program("typescript", "a.ts", vec![ir_alias("U", 1, types)]),
            "demo",
        )
    };
    let accessors = |s: &Skeleton| {
        let header = &s.modules[0].header;
        let from = header
            .find("impl U {")
            .unwrap_or_else(|| panic!("{header}"));
        header[from..].trim_end().to_string()
    };
    let injected = union(
        "kind\n    pub const INJECTED: u8 = 7;\n    //",
        "n\r\u{1b}[2K\u{2028}\u{202e}",
    );
    assert_eq!(
        accessors(&injected),
        "impl U {
    /// `.kind\\n    pub const INJECTED: u8 = 7;\\n    //` of the TypeScript value.
    pub fn kind_pub_const_injected_u8_7(&self) -> &'static str {
        match self {
            U::A { .. } => \"a\",
            U::B { .. } => \"b\",
        }
    }

    /// `.n\\r\\u{1b}[2K\\u{2028}\\u{202e}` (every variant has it).
    pub fn n_2_k(&self) -> f64 {
        match self {
            U::A { n_2_k, .. }
            | U::B { n_2_k, .. } => n_2_k.clone(),
        }
    }
}"
    );
    let (passed, report) = cargo_check(&injected);
    assert!(passed, "{report}");
    assert_eq!(
        accessors(&union("종류", "개수")),
        "impl U {
    /// `.종류` of the TypeScript value.
    pub fn 종류(&self) -> &'static str {
        match self {
            U::A { .. } => \"a\",
            U::B { .. } => \"b\",
        }
    }

    /// `.개수` (every variant has it).
    pub fn 개수(&self) -> f64 {
        match self {
            U::A { 개수, .. }
            | U::B { 개수, .. } => 개수.clone(),
        }
    }
}"
    );
}

/// A lifted cap names the case and the path the original wrote, which may
/// hold a newline (issue #136): one line, and the path as it was escaped.
#[test]
fn the_note_of_a_lifted_cap_is_one_line() {
    let mut s = generate(&ir_program("typescript", "a.ts", Vec::new()), "demo");
    let made = [(
        "first\u{1b}[1A".to_string(),
        "out/a\n  참고  b\u{2029}.txt".to_string(),
        0o644,
    )];
    s.widen_mode_caps(&made);
    assert_eq!(
        s.mode_caps_widened,
        [
            "케이스 first\\u{1b}[1A에서 원본이 out/a\\n  참고  b\\u{2029}.txt에 요청한 권한 0644가 규칙이 계산한 파일 권한 상한 0000보다 넓어 파일에는 상한을 두지 않습니다(issue #72)"
        ]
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
    assert_eq!(ts_method_name("include"), "include_");
    assert_eq!(ts_method_name("addEntry"), "add_entry");
}

/// The core check refuses a module item by how its name starts, so a number
/// did not free `rt_open`: naming a function `rtOpen` never ended. Two such
/// names are still two.
#[test]
fn items_named_like_a_runtime_write_function_get_another_start() {
    let number = serde_json::json!({"kind": "number"});
    for (lang, file) in [("typescript", "a.ts"), ("python", "a.py")] {
        let items = vec![
            ir_function("rtOpen", 1, number.clone()),
            ir_function("rt_open", 2, number.clone()),
            ir_function("rt", 3, number.clone()),
            ir_const("rt_level", 4, number.clone(), "{}"),
        ];
        let s = generate(&ir_program(lang, file, items), "demo");
        let mut ids: Vec<&str> = s.slots.iter().map(|slot| slot.id.as_str()).collect();
        ids.sort();
        let want = ["a::n_rt_level", "a::n_rt_open", "a::n_rt_open2", "a::rt"];
        assert_eq!(ids, want, "{lang}");
    }
}

/// Issue #169: a field whose name the checks refuse, two that differ only
/// in case and one outside ASCII. A partial conversion's core has ASCII
/// names only, which its plan takes; a whole conversion keeps the letters.
/// The source's name stays in the JSON either way.
#[test]
fn field_names_the_checks_refuse_are_renamed_and_kept_in_the_json() {
    let number = serde_json::json!({"kind": "number"});
    let names = ["include", "unsafe", "type", "Type", "type2", "이름"];
    let fields = names.map(|name| ir_field(name, number.clone())).to_vec();
    let program = ir_program(
        "typescript",
        "a.ts",
        vec![ir_interface("Config", 1, fields)],
    );
    let head = "    #[serde(rename = \"include\")]\n    pub include_: f64,\n    #[serde(rename = \"unsafe\")]\n    pub unsafe_: f64,\n    pub r#type: f64,\n    #[serde(rename = \"Type\")]\n    pub type2: f64,\n    #[serde(rename = \"type2\")]\n    pub type22: f64,\n";
    let whole = declarations(&generate(&program, "a"));
    assert!(
        whole.contains(&format!("{head}    pub 이름: f64,\n")),
        "{whole}"
    );
    let core = declarations(&generate_partial(&program, "a"));
    assert!(
        core.contains(&format!(
            "{head}    #[serde(rename = \"이름\")]\n    pub uc774_ub984: f64,\n"
        )),
        "{core}"
    );
}

/// Every runtime function that changes files (its body opens for writing,
/// makes, removes, renames, copies or links) has an `rt_` name, is public,
/// and is on the list the answer check refuses; every `rt_` function is
/// on it; and no other function calls an `rt_` function, so a function
/// without the name cannot change files through one. For the JavaScript,
/// Python, C, Go and JVM runtimes.
#[test]
fn runtime_functions_that_change_files_are_the_listed_rt_names() {
    let py: Vec<&str> = RUNTIME_PY.iter().map(|(_, text)| *text).collect();
    let go: Vec<&str> = RUNTIME_GO.iter().map(|(_, text)| *text).collect();
    let jvm: Vec<&str> = RUNTIME_JVM.iter().map(|(_, text)| *text).collect();
    for (sources, list) in [
        (vec![RUNTIME_JS], RUNTIME_JS_WRITES),
        (py, RUNTIME_PY_WRITES),
        (vec![RUNTIME_C], RUNTIME_C_WRITES),
        (go, RUNTIME_GO_WRITES),
        (jvm, RUNTIME_JVM_WRITES),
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
/// `src/c.rs`, `src/go.rs`, `src/jvm.rs`; not `src/py/csv.rs`) is a reserved
/// module name,
/// so no project module of any language is written at a runtime file's
/// path (issue #99, Momus on PR #100), whichever runtimes come later.
#[test]
fn every_runtime_module_name_is_reserved() {
    let paths: Vec<&str> = [RUNTIME_JS_PATH, RUNTIME_C_PATH]
        .into_iter()
        .chain(RUNTIME_PY.iter().map(|(path, _)| *path))
        .chain(RUNTIME_GO.iter().map(|(path, _)| *path))
        .chain(RUNTIME_JVM.iter().map(|(path, _)| *path))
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
    assert_eq!(top, ["c", "go", "js", "jvm", "py"]);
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
        let modules: Vec<serde_json::Value> = ["js", "py", "c", "go", "jvm"]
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
        for runtime in ["js", "py", "c", "go", "jvm"] {
            assert!(!names.contains(runtime), "{lang}: {names:?}");
            assert!(
                names.contains(format!("{runtime}{suffix}").as_str()),
                "{lang}: {names:?}"
            );
        }
    }
}

/// Issue #213: a module's name is ASCII whatever the file or folder is
/// called (rustc's E0754), no two files share one, and the head of the
/// module says which file it was.
#[test]
fn modules_of_files_with_korean_names_are_ascii_and_apart() {
    let paths = [
        "main",
        "도구/계산",
        "도구/출력",
        "도구/main",
        "세금 v2",
        "v2",
    ];
    for (lang, frontend, ext, want) in [
        (
            "typescript",
            "typescript 6.0.3",
            "ts",
            "main_ts module module2 main_ts2 v2 v22",
        ),
        (
            "python",
            "python 3.12.3",
            "py",
            "main_py module module2 main_py2 v2 v22",
        ),
        (
            "c",
            "clang 18.1.3, c2rust 0.22.1",
            "c",
            "main_c module module2 main_c2 v2 v22",
        ),
        (
            "go",
            "go 1.27.5",
            "go",
            "main_go module module2 main_go2 v2 v22",
        ),
    ] {
        let modules: Vec<serde_json::Value> = paths
            .iter()
            .map(|path| {
                let mut m = serde_json::json!({
                    "file": format!("{path}.{ext}"), "imports": [], "statements": [], "items": []
                });
                // A Go module is a package, named after the last folder.
                if lang == "go" {
                    m["file"] = format!("{path}/a.go").into();
                    m["package"] =
                        serde_json::json!({"dir": path, "name": "a", "path": format!("demo/{path}")});
                }
                m
            })
            .collect();
        let program = serde_json::json!({
            "schema_version": 2, "lang": lang, "frontend": frontend,
            "modules": modules, "unsupported": []
        });
        let s = generate(&Program::from_json(&program.to_string()).unwrap(), "demo");
        let of = |path: &str| {
            let source = match lang {
                "go" => format!("`demo/{path}`"),
                _ => format!("`{path}.{ext}`"),
            };
            let module = s.modules.iter().find(|m| m.header.contains(&source));
            module
                .unwrap_or_else(|| panic!("no {source}"))
                .name
                .as_str()
        };
        let names: Vec<&str> = paths.iter().map(|path| of(path)).collect();
        assert_eq!(names.join(" "), want, "{lang}");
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
        (
            "pub trait T { fn a(&self, p: &str) { let _ = std::fs::File::create(p); } }",
            "a changes files",
        ),
        (
            "pub(super) fn a(p: &str, how: &std::fs::OpenOptions) { let _ = how.open(p); }",
            "a changes files",
        ),
        (
            "macro_rules! m { () => { pub fn a(p: &str) { let _ = std::fs::create_dir(p); } }; }",
            "macro_rules changes files",
        ),
        (
            "pub fn rt_w(p: &str) {} struct F; impl F { m! { pub fn a(p: &str) { rt_w(p) } } }",
            "m calls an rt_ function",
        ),
    ] {
        let (problems, _) = rt_invariant(&[code]);
        assert!(problems.iter().any(|p| p == want), "{code}: {problems:?}");
    }
    // Of one name in two files, each function is looked at.
    let read = "pub fn open(p: &str) { let _ = std::fs::File::open(p); }";
    let write = "pub fn open(p: &str) { let _ = std::fs::File::create(p); }";
    let (public, private) = ("pub fn rt_w(p: &str) {}", "fn rt_w(p: &str) {}");
    for (files, want) in [
        ([read, write], "open changes files"),
        ([write, read], "open changes files"),
        ([public, private], "rt_w is not public"),
        ([private, public], "rt_w is not public"),
    ] {
        assert_eq!(rt_invariant(&files).0, [want], "{files:?}");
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
            self.add(public, &f.sig, Some(&f.block));
        }
        fn visit_impl_item_fn(&mut self, f: &'ast syn::ImplItemFn) {
            let public = matches!(f.vis, syn::Visibility::Public(_));
            self.add(public, &f.sig, Some(&f.block));
        }
        fn visit_trait_item_fn(&mut self, f: &'ast syn::TraitItemFn) {
            self.add(true, &f.sig, f.default.as_ref());
        }
        /// One outside a function, which may define some.
        fn visit_macro(&mut self, m: &'ast syn::Macro) {
            let name = m.path.to_token_stream().to_string();
            self.0.push((name, false, m.tokens.to_string()));
        }
    }
    impl Fns {
        /// With the parameters: one that takes `OpenOptions` opens a file.
        fn add(&mut self, public: bool, sig: &syn::Signature, body: Option<&syn::Block>) {
            let text = quote::quote!(#sig #body).to_string();
            self.0.push((sig.ident.to_string(), public, text));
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

/// `n` types `E0`..`E<n-1>` in one file. `"chain"`: each holds the next
/// one, declared after it, and the last a number; `"cycle"`: the last
/// holds the first; `"fan"`: a first type `Hub` holds all of them, a
/// field each; `"apart"`: each holds a number and none another;
/// `"joined"`: those, and after them an alias per type, `M<i> = E<i> &
/// { x: number }`, which is written out as a struct of the type's field
/// and `x` (the type is read through its name). Interfaces for
/// TypeScript, classes for Python.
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
    if shape == "joined" {
        for i in 0..n {
            let line = n + i + 2;
            items.push(serde_json::json!({
                "item": "type_alias", "name": format!("M{i}"), "exported": true,
                "type_params": [],
                "ty": {"kind": "intersection", "types": [named(i), {"kind": "object", "fields": [
                    {"name": "x", "ty": number(), "optional": false, "readonly": false}]}]},
                "snippet": {"span": {"line": line, "column": 1, "end_line": line}, "source": "..."}
            }));
        }
    }
    ir_program_unchecked(lang, file, items)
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

/// How long `generate` takes for `whole`, and for `part` `count` times
/// over, in seconds: the fastest of `rounds` runs of each, taken in turn,
/// with a skeleton of each. `part` is the shape of `whole` at a
/// `count`-th of its size, so both sides declare as many types, and
/// while the rules take time in proportion to the number of types, both
/// run for about as long. That keeps their ratio steady on a slow or a
/// busy machine: what slows one side slows the other alike, where one
/// short run next to a long one can pass between two pauses that the
/// long one cannot. The skeletons are dropped between the runs, not in
/// them.
fn part_and_whole(
    part: &Program,
    count: usize,
    whole: &Program,
    rounds: usize,
) -> ((f64, Skeleton), (f64, Skeleton)) {
    let mut fastest = (f64::MAX, f64::MAX);
    let mut last = None;
    for _ in 0..rounds {
        let started = std::time::Instant::now();
        let mut parts: Vec<Skeleton> = (0..count).map(|_| generate(part, "demo")).collect();
        fastest.0 = fastest.0.min(started.elapsed().as_secs_f64());
        let started = std::time::Instant::now();
        let large = generate(whole, "demo");
        fastest.1 = fastest.1.min(started.elapsed().as_secs_f64());
        last = Some((parts.pop().expect("a part"), large));
    }
    let (small, large) = last.expect("a round");
    ((fastest.0, small), (fastest.1, large))
}

/// Issue #91: a type is declared the first time another needs it, so a
/// chain of types each naming one declared later is declared from its far
/// end. The rules did that by calling themselves once per type, and a
/// chain or cycle of about a thousand ran out of stack (the process
/// aborted). Now a declaration that needs another waits in a list. Its
/// worst shapes, interfaces and classes, on this test thread's 2 MiB
/// stack (a quarter of the main thread's): a chain and a cycle of 32000
/// types (the list is as long) and a fan of 8000 (one declaration waits
/// as often). Every type is declared, the far end of a chain first.
///
/// And in time that goes with the number of types, which takes finding
/// an item by its name without reading its module from the start. 32000
/// types in one program take less than 4.5 times as long as in 32
/// programs of 1000 ([`part_and_whole`]). Measured on these rules: 1 to
/// 1.5 times (0.4 to 1.3 s a side). Measured on the rules before the
/// issue, which read the module for every item and a list for every
/// declared name: 18 to 24 times for types that name none (0.5 to 0.7 s
/// and 9.5 to 15 s) and for `"joined"`, which asks the same of the
/// fields of a type named in an intersection (2 s and 47 s); a chain
/// ran out of stack there. And measured once on these rules with one of
/// the two put back, for a chain and a cycle: 14 to 19 times with the
/// items read from the start of the module, 8 to 10 times with the
/// declared names in a list. So the limit is 3 times away from these
/// rules and from the items read from the start, 3.9 times or more
/// from the rules before the issue, and 1.7 times from the names in a
/// list.
///
/// A fan cannot say as much. It is one struct of n fields, and a field's
/// name is compared with the ones before it, before the issue as well:
/// one fan of 8000 takes 2 to 4.4 times as long as eight of 1000, where
/// the square of the size is 8 times. It is held to 16 times, which the
/// cube of the size (64 times) does not pass.
#[test]
fn chains_cycles_and_fans_of_thousands_of_types_are_declared_in_time() {
    for lang in ["typescript", "python"] {
        for shape in ["apart", "joined", "chain", "cycle", "fan"] {
            if shape == "joined" && lang == "python" {
                // Python has no intersection of types.
                continue;
            }
            let (n, count, limit) = if shape == "fan" {
                (8000, 8, 16.0)
            } else {
                (32_000, 32, 4.5)
            };
            let part = forward_types(lang, n / count, shape);
            assert_eq!(read_back(&part), part, "{lang} {shape}");
            let whole = forward_types(lang, n, shape);
            let ((part_took, small), (whole_took, large)) = part_and_whole(&part, count, &whole, 3);
            for (n, s) in [(n / count, &small), (n, &large)] {
                // One note for the whole cycle, and what its `Box` means.
                let notes = if shape == "cycle" { 2 } else { 0 };
                assert_eq!(s.notes.len(), notes, "{lang} {shape} {n}: {:?}", s.notes);
                let header = &s.modules[0].header;
                // A chain's types are declared from its far end; the
                // others as the file, or the hub's fields, name them.
                let expected: Vec<usize> = if matches!(shape, "chain" | "cycle") {
                    (0..n).rev().collect()
                } else {
                    (0..n).collect()
                };
                assert_eq!(declared_order(header), expected, "{lang} {shape} {n}");
                let far = match shape {
                    // Declared while the first type is still open: the
                    // cycle closes on its name.
                    "cycle" => format!("pub struct E{} {{\n    pub next: Box<E0>,\n}}", n - 1),
                    "fan" => format!("    pub f{}: E{},\n}}", n - 1, n - 1),
                    "joined" => format!(
                        "pub struct M{} {{\n    pub next: f64,\n    pub x: f64,\n}}",
                        n - 1
                    ),
                    _ => format!("pub struct E{} {{\n    pub next: f64,\n}}", n - 1),
                };
                assert!(header.contains(&far), "{lang} {shape} {n}");
            }
            let times = format!(
                "{lang} {shape}: {count} times {} types {part_took:.3}s, {n} types {whole_took:.3}s",
                n / count
            );
            eprintln!("{times}");
            assert!(whole_took < limit * part_took, "{times}");
        }
    }
}

/// Issue #146: a method name with `*/` ended the comment the outline of
/// the prompts shows it in, and the rest of it read as code of the crate.
#[test]
fn a_name_cannot_end_the_comment_of_the_outline() {
    let other = serde_json::json!({"kind": "other", "text": "bigint"});
    for (name, shown) in [
        ("a*/b", "a* /b"),
        ("a/*b", "a/ *b"),
        ("a/*/b\n", "a/ * /b\\n"),
        ("run", "run"),
    ] {
        let run = ir_function(name, 1, other.clone());
        let s = generate(&ir_program_unchecked("typescript", "a.ts", vec![run]), "a");
        let outline = s.outline(&Filled::default());
        assert!(
            outline.contains(&format!(
                "(TypeScript `{shown}`): signature not written yet */\n"
            )),
            "{name}: {outline}"
        );
    }
}

/// Issue #146: the parameters of `Generic[...]` are the text of any
/// expression, and one that is not a name (`Generic["a\nb"]`, `*Ts`) went
/// into the crate as it was read. The class is left to the model with the
/// reason; one with names, in Hangul too, is written as before.
#[test]
fn a_type_parameter_that_is_no_name_is_not_written() {
    let class = |params: &[&str]| {
        let mut class = ir_class("Shelf", 1, Vec::new());
        class["type_params"] = serde_json::json!(params);
        let s = generate(&ir_program("python", "a.py", vec![class]), "a");
        (s.modules[0].header.clone(), s.notes.join("\n"))
    };
    for param in ["'x\npub const INJECTED: u8 = 7;'", "*Ts", "mod.T", "_"] {
        let (header, notes) = class(&["K", param]);
        assert!(!header.contains("struct Shelf"), "{header}");
        assert!(!header.contains("INJECTED"), "{header}");
        assert!(
            notes.contains("a.py: Shelf: Rust 이름으로 쓸 수 없는 타입 매개변수가 있습니다"),
            "{notes}"
        );
    }
    let (header, notes) = class(&["K", "종류"]);
    assert!(header.contains("pub struct Shelf<K, 종류>"), "{header}");
    assert_eq!(notes, "");
    // A keyword is a name in Python and gets another one.
    let (header, notes) = class(&["K", "type"]);
    assert!(header.contains("pub struct Shelf<K, Type>"), "{header}");
    assert_eq!(notes, "");
}

/// PR #199 and #172 together: a type parameter named like a keyword is a
/// name, so its type is written with another one and not refused. An alias
/// of string literals is an enum without parameters: a `_` there does no
/// harm, and the arguments it is used with are left out.
#[test]
fn a_type_parameter_named_like_a_keyword_is_renamed() {
    use serde_json::json;
    let param = |name: &str| json!({"kind": "type_param", "name": name});
    let held = |name: &str, line, of: &str| {
        ir_generic(
            ir_interface(name, line, vec![ir_field("held", param(of))]),
            &[of],
        )
    };
    let kind = ir_union(vec![ir_literal("x"), ir_literal("y")]);
    let uses = vec![
        ir_field("none", ir_applied("Kind", vec![ir_kind("string")])),
        ir_field("some", ir_applied("Side", vec![ir_kind("number")])),
    ];
    let items = vec![
        held("Shelf", 1, "type"),
        held("Join", 2, "union"),
        held("Next", 3, "gen"),
        ir_generic(ir_alias("Kind", 4, kind.clone()), &["_"]),
        ir_generic(ir_alias("Side", 5, kind), &["T"]),
        ir_interface("Uses", 6, uses),
        held("Blank", 7, "_"),
    ];
    let s = generate(&ir_program("typescript", "a.ts", items), "a");
    let code = &s.render_alone().files["src/a.rs"];
    for expect in [
        "pub struct Shelf<Type> {\n    pub held: Type,\n}",
        "pub struct Join<Union> {\n    pub held: Union,\n}",
        "pub struct Next<Gen> {\n    pub held: Gen,\n}",
        "pub enum Kind {",
        "pub struct Uses {\n    pub none: Kind,\n    pub some: Side,\n}",
    ] {
        assert!(code.contains(expect), "{expect}\n{code}");
    }
    assert!(!code.contains("struct Blank"), "{code}");
    assert_eq!(
        s.notes,
        ["a.ts: Blank: Rust 이름으로 쓸 수 없는 타입 매개변수가 있습니다"]
    );
    let (passed, report) = cargo_check(&s);
    assert!(passed, "{report}");
}

/// Runs `work` on a thread of its own whose stack is `kib` KiB.
fn on_a_stack_of<T: Send>(kib: usize, work: impl FnOnce() -> T + Send) -> T {
    std::thread::scope(|s| {
        std::thread::Builder::new()
            .stack_size(kib * 1024)
            .spawn_scoped(s, work)
            .expect("a thread")
            .join()
            .expect("the thread ended")
    })
}

fn ir_named(file: &str, name: &str) -> serde_json::Value {
    serde_json::json!({"kind": "named", "name": name, "file": file, "args": []})
}

fn ir_field(name: &str, ty: serde_json::Value) -> serde_json::Value {
    serde_json::json!({"name": name, "ty": ty, "optional": false, "readonly": false})
}

fn ir_object(fields: Vec<serde_json::Value>) -> serde_json::Value {
    serde_json::json!({"kind": "object", "fields": fields})
}

fn ir_literal(value: &str) -> serde_json::Value {
    serde_json::json!({"kind": "literal", "value": value})
}

fn ir_snippet(line: usize) -> serde_json::Value {
    serde_json::json!({"span": {"line": line, "column": 1, "end_line": line}, "source": "..."})
}

fn ir_interface(name: &str, line: usize, fields: Vec<serde_json::Value>) -> serde_json::Value {
    serde_json::json!({"item": "interface", "name": name, "exported": true, "type_params": [],
        "fields": fields, "snippet": ir_snippet(line)})
}

fn ir_alias(name: &str, line: usize, ty: serde_json::Value) -> serde_json::Value {
    serde_json::json!({"item": "type_alias", "name": name, "exported": true, "type_params": [],
        "ty": ty, "snippet": ir_snippet(line)})
}

fn ir_function(name: &str, line: usize, param: serde_json::Value) -> serde_json::Value {
    serde_json::json!({"item": "function", "name": name, "exported": true, "type_params": [],
        "params": [{"name": "a", "ty": param, "optional": false, "rest": false, "default": null,
            "pattern": null, "mutated": false}],
        "returns": {"kind": "void"}, "generator": false, "is_async": false, "arrow": false,
        "throws": false, "snippet": ir_snippet(line)})
}

/// A program of one file. Read on a thread with a large stack: the
/// reader goes down one level of stack per level of a type.
fn ir_program(lang: &str, file: &str, items: Vec<serde_json::Value>) -> Program {
    let program = serde_json::json!({
        "schema_version": 2, "lang": lang, "frontend": lang,
        "modules": [{"file": file, "imports": [], "statements": [], "items": items}],
        "unsupported": []
    })
    .to_string();
    on_a_stack_of(64 * 1024, || Program::from_json(&program).unwrap())
}

/// A program of one file as [`ir_program`] gives it, read without the
/// check of `Program::from_json` that every named type is declared. The
/// check looks for each name from the start of its module: for a chain
/// of 16000 types it takes 1.1 s and for one of 32000 5.9 s, where the
/// rules take 0.3 s and 0.7 s. [`read_back`] puts a small program of
/// each shape through the reader.
fn ir_program_unchecked(lang: &str, file: &str, items: Vec<serde_json::Value>) -> Program {
    serde_json::from_value(serde_json::json!({
        "schema_version": 2, "lang": lang, "frontend": lang,
        "modules": [{"file": file, "imports": [], "statements": [], "items": items}],
        "unsupported": []
    }))
    .unwrap()
}

/// `program` written out and read by `Program::from_json`, with its
/// checks: the same program again.
fn read_back(program: &Program) -> Program {
    Program::from_json(&serde_json::to_string(program).unwrap()).unwrap()
}

/// The declarations of a header: its text after the `use` lines.
fn declarations(s: &Skeleton) -> String {
    let header = &s.modules[0].header;
    let from = header.find("#[derive").unwrap_or(header.len());
    header[from..].trim_end().to_string()
}

/// Review of PR #122: a declaration that needs another waited in a list,
/// but a type written out inside another one still went down the stack,
/// a level per type: an interface in an intersection or a union is not
/// declared, its fields are written into an unnamed struct or enum, and
/// those fields may hold the next interface the same way. `interface
/// E<i> { f: E<i+1> & { x: number } }` through `suggest`, on the main
/// thread's 8 MiB: the rules before the issue ended for 800 interfaces;
/// after its first fix, where a level took twice the stack, they ended
/// for 430 and ran out of stack at 460. Now every type inside a type is
/// a step of the same list.
///
/// On a stack of 512 KiB, a sixteenth of the main thread's: that chain
/// and the same through a union, 60 interfaces each (needed more than
/// 512 KiB), and one type as deep as the reader of the intermediate
/// representation takes, 128 levels of JSON: 119 arrays, map values or
/// function returns and 59 tuples (needed more than 512 KiB) and 39
/// unnamed objects. What is left on the stack per level is going through
/// one type as it was read (printing it, for one), under 256 KiB for
/// all of these.
#[test]
fn types_written_out_inside_each_other_stay_off_the_stack() {
    let number = || serde_json::json!({"kind": "number"});
    let deep = |levels: usize, wrap: &dyn Fn(serde_json::Value) -> serde_json::Value| {
        let mut ty = number();
        for _ in 0..levels {
            ty = wrap(ty);
        }
        ir_program(
            "typescript",
            "a.ts",
            vec![ir_interface("Deep", 1, vec![ir_field("v", ty)])],
        )
    };
    let chain = |n: usize, union: bool| {
        let mut items = Vec::new();
        for i in 0..n - 1 {
            let next = ir_named("a.ts", &format!("E{}", i + 1));
            items.push(if union {
                let end = ir_object(vec![ir_field("kind", ir_literal("end"))]);
                let ty = serde_json::json!({"kind": "union", "types": [end, next]});
                let kind = ir_field("kind", ir_literal(&format!("k{i}")));
                ir_interface(&format!("E{i}"), i + 1, vec![kind, ir_field("next", ty)])
            } else {
                let x = ir_object(vec![ir_field("x", number())]);
                let ty = serde_json::json!({"kind": "intersection", "types": [next, x]});
                ir_interface(&format!("E{i}"), i + 1, vec![ir_field("f", ty)])
            });
        }
        let mut last = vec![ir_field("v", number())];
        if union {
            last.insert(0, ir_field("kind", ir_literal(&format!("k{}", n - 1))));
        }
        items.push(ir_interface(&format!("E{}", n - 1), n, last));
        ir_program("typescript", "a.ts", items)
    };
    let programs = [
        ("intersections", chain(60, false)),
        ("unions", chain(60, true)),
        (
            "arrays",
            deep(
                119,
                &|ty| serde_json::json!({"kind": "array", "element": ty}),
            ),
        ),
        (
            "map values",
            deep(
                119,
                &|ty| serde_json::json!({"kind": "map", "key": {"kind": "string"}, "value": ty}),
            ),
        ),
        (
            "function returns",
            deep(
                119,
                &|ty| serde_json::json!({"kind": "function", "params": [], "returns": ty}),
            ),
        ),
        (
            "tuples",
            deep(
                59,
                &|ty| serde_json::json!({"kind": "tuple", "elements": [ty, {"kind": "number"}]}),
            ),
        ),
        (
            "objects",
            deep(39, &|ty| ir_object(vec![ir_field("a", ty)])),
        ),
    ];
    let skeletons: Vec<Skeleton> = on_a_stack_of(512, || {
        programs
            .iter()
            .map(|(_, program)| generate_partial(program, "demo"))
            .collect()
    });
    let count = |s: &Skeleton, what: &str| s.modules[0].header.matches(what).count();
    for ((name, _), s) in programs.iter().zip(&skeletons) {
        assert!(s.notes.is_empty(), "{name}: {}", s.notes[0]);
    }
    // E<i> writes out the 59 - i interfaces after it, each under a name
    // one letter longer: 60 * 59 / 2 unnamed structs and the 60.
    assert_eq!(count(&skeletons[0], "pub struct "), 60 * 59 / 2 + 60);
    let longest = format!(
        "pub struct E0{}F {{\n    pub v: f64,\n    pub x: f64,\n}}",
        "Ff".repeat(29)
    );
    assert!(skeletons[0].modules[0].header.contains(&longest));
    assert_eq!(count(&skeletons[1], "pub enum "), 60 * 59 / 2);
    assert_eq!(count(&skeletons[1], "pub struct "), 60);
    let field = |s: &Skeleton| {
        let header = &s.modules[0].header;
        let from = header.find("    pub v: ").expect("the field");
        header[from..].lines().next().unwrap().to_string()
    };
    assert_eq!(
        field(&skeletons[2]),
        format!("    pub v: {}f64{},", "Vec<".repeat(119), ">".repeat(119))
    );
    assert_eq!(
        field(&skeletons[3]),
        format!(
            "    pub v: {}f64{},",
            "IndexMap<String, ".repeat(119),
            ">".repeat(119)
        )
    );
    assert_eq!(
        field(&skeletons[4]),
        format!(
            "    pub v: {}f64{},",
            "Rc<dyn Fn() -> ".repeat(119),
            ">".repeat(119)
        )
    );
    assert_eq!(
        field(&skeletons[5]),
        format!("    pub v: {}f64{},", "(".repeat(59), ", f64)".repeat(59))
    );
    assert_eq!(count(&skeletons[6], "pub struct "), 40);
}

/// Issue #137: `E<i>` holding `E<i+1>` in two fields, each time written out,
/// doubles the unnamed structs with every interface. The structs written
/// stay within the limit however long the chain is, and what is past it is
/// refused with the reason; a chain within it is written as before.
#[test]
fn unnamed_types_that_double_stop_at_the_limit() {
    let number = || serde_json::json!({"kind": "number"});
    let doubling = |n: usize| {
        let mut items: Vec<_> = (0..n)
            .map(|i| {
                let held = |field: &str, own: &str| {
                    let next = ir_named("a.ts", &format!("E{}", i + 1));
                    let own = ir_object(vec![ir_field(own, number())]);
                    let ty = serde_json::json!({"kind": "intersection", "types": [next, own]});
                    ir_field(field, ty)
                };
                ir_interface(
                    &format!("E{i}"),
                    i + 1,
                    vec![held("a", "x"), held("b", "y")],
                )
            })
            .collect();
        items.push(ir_interface(
            &format!("E{n}"),
            n + 1,
            vec![ir_field("v", number())],
        ));
        generate(&ir_program("typescript", "a.ts", items), "demo")
    };
    let structs = |s: &Skeleton| s.modules[0].header.matches("pub struct ").count();
    // E<i> writes out 2 + 4 + .. + 2^(6 - i) structs, and the 7 interfaces.
    let short = doubling(6);
    let unnamed: usize = (1..=6).map(|k| (1 << (k + 1)) - 2).sum();
    assert_eq!(structs(&short), unnamed + 7);
    assert_eq!(short.notes, Vec::<String>::new());
    // 40 interfaces would be 2^41 structs.
    let long = doubling(40);
    assert!(
        long.modules[0].header.len() < super::types::UNNAMED_BYTES + 100_000,
        "{}",
        long.modules[0].header.len()
    );
    assert!(
        long.notes
            .iter()
            .any(|n| n.starts_with("a.ts: E0: ") && n.contains("이름 없는 타입이 너무 많습니다")),
        "{:?}",
        long.notes.first()
    );
}

/// The code of the type `name` in a header, as the rules wrote it.
fn code_of<'s>(s: &'s Skeleton, name: &str) -> &'s str {
    let header = &s.modules[0].header;
    let at = header.find(name).unwrap_or_else(|| panic!("{name}"));
    let from = header[..at].rfind("#[derive").expect("its derives");
    let to = header[at..]
        .find("#[derive")
        .map_or(header.len(), |n| at + n);
    header[from..to].trim_end()
}

/// Issues #137 and #170: the unnamed types of a program may take
/// `UNNAMED_BYTES` of code, and not one byte more: a struct and a union. Once
/// one does not fit no other is written, a small one either, and a named
/// type is not counted.
#[test]
fn the_unnamed_types_of_a_program_have_a_limit() {
    let number = || ir_kind("number");
    let structure = |name: &str| ir_object(vec![ir_field(name, number())]);
    // Only one variant has the field, so its name is there once.
    let union = |name: &str| {
        let one = vec![ir_field("k", ir_literal("a")), ir_field(name, number())];
        let other = vec![ir_field("k", ir_literal("b"))];
        ir_union(vec![ir_object(one), ir_object(other)])
    };
    let of = |ty: serde_json::Value| {
        let small = ir_object(vec![ir_field("y", number())]);
        let items = vec![
            ir_interface("Hold", 1, vec![ir_field("v", ty)]),
            ir_interface("Next", 2, vec![ir_field("w", small)]),
            ir_interface("Named", 3, vec![ir_field("n", number())]),
        ];
        generate(&ir_program("typescript", "a.ts", items), "demo")
    };
    let reason =
        "이름 없는 타입이 너무 많습니다(코드로 768KiB까지). 타입에 이름을 지으면 한 번만 씁니다";
    let (hold, next) = (
        format!("a.ts: Hold: 필드 v: {reason}"),
        format!("a.ts: Next: 필드 w: {reason}"),
    );
    type Made<'m> = &'m dyn Fn(&str) -> serde_json::Value;
    for (make, name) in [
        (&structure as Made, "pub struct HoldV {"),
        (&union, "pub enum HoldV {"),
    ] {
        // Its code ends in a new line, and the name of the field is the rest.
        let around = code_of(&of(make("x")), name).len() + 1 - "x".len();
        let with = |bytes: usize| of(make(&"x".repeat(bytes - around)));
        let most = with(super::types::UNNAMED_BYTES);
        assert_eq!(most.notes, std::slice::from_ref(&next));
        assert!(most.modules[0].header.contains(name));
        let more = with(super::types::UNNAMED_BYTES + 1);
        assert_eq!(more.notes, [hold.clone(), next.clone()]);
        assert!(!more.modules[0].header.contains("Hold"));
        assert!(code_of(&more, "pub struct Named {").len() > 1);
        // The small one fits next to one that leaves room for it.
        let small = code_of(&of(make("x")), "pub struct NextW {").len() + 1;
        let both = with(super::types::UNNAMED_BYTES - small);
        assert_eq!(both.notes, Vec::<String>::new());
        assert_eq!(
            with(super::types::UNNAMED_BYTES - small + 1).notes,
            std::slice::from_ref(&next)
        );
    }
}

/// Review of PR #399: what the unnamed types are told apart by has a limit
/// of its own, since it can be long where the code is short. The text of an
/// object and the name of its place fit at the limit and not one byte past
/// it, and once they do not no other type is written.
#[test]
fn what_unnamed_types_are_told_apart_by_has_a_limit() {
    let values = vec![ir_literal("one"), ir_literal("two")];
    let held = ir_object(vec![ir_field("k", ir_union(values))]);
    let small = ir_object(vec![ir_field("y", ir_kind("number"))]);
    let program = ir_program(
        "typescript",
        "a.ts",
        vec![
            ir_interface("Hold", 1, vec![ir_field("v", held.clone())]),
            ir_interface("Next", 2, vec![ir_field("w", small.clone())]),
        ],
    );
    let bytes = |ty: &serde_json::Value, place: &str| {
        let ty: crate::ir::Type = serde_json::from_value(ty.clone()).unwrap();
        let crate::ir::Type::Object { fields } = ty else {
            panic!("an object");
        };
        let field = &fields[0];
        let text = format!("struct:a.ts:a:{}:{:?}", field.name, field.ty);
        text.len() + super::types::PLACE_HELD * place.len()
    };
    let (hold, next) = (bytes(&held, "HoldV"), bytes(&small, "NextW"));
    let reason = "이름 없는 타입이 너무 많습니다(구성과 자리 이름의 메모리로 0MiB까지). 타입에 이름을 지으면 한 번만 씁니다";
    let v = format!("필드 v: {reason}");
    let w = format!("필드 w: {reason}");
    for (most, refused) in [
        (hold + next, [None, None]),
        (hold + next - 1, [None, Some(&w)]),
        (hold, [None, Some(&w)]),
        (hold - 1, [Some(&v), Some(&w)]),
    ] {
        let modules = BTreeMap::from([("a.ts".to_string(), "a".to_string())]);
        let mut types = Types::new(&program, modules);
        types.unnamed_text_most = most;
        types.declare_all();
        let found = ["Hold", "Next"].map(|name| {
            let declared = &types.declared[&("a.ts".to_string(), name.to_string())];
            declared.result.clone().unwrap().err()
        });
        assert_eq!(found.each_ref().map(Option::as_ref), refused, "{most}");
        let written = types.decls.values().flatten().count();
        let kept = refused.iter().filter(|r| r.is_none()).count();
        assert_eq!(written, 2 * kept, "{most}");
    }
}

/// Review of PR #399: once no unnamed type fits, a place is refused before
/// its fields are read. An intersection of 400 interfaces of 10 fields fills
/// the limit at some ten places; at the ones after them its 4000 fields were
/// read only to refuse it, and 1600 places took seven times as long as 20.
/// An intersection that is no object keeps its own reason.
#[test]
fn a_place_past_the_limit_is_refused_before_its_fields_are_read() {
    let of = |places: usize| {
        let mut items = Vec::new();
        for i in 0..400 {
            let fields = (0..10).map(|k| ir_field(&format!("f{i}k{k}"), ir_kind("number")));
            items.push(ir_interface(&format!("I{i}"), i + 1, fields.collect()));
        }
        let all = (0..400).map(|i| ir_named("a.ts", &format!("I{i}")));
        let all: Vec<_> = all.collect();
        let all = serde_json::json!({"kind": "intersection", "types": all});
        items.push(ir_alias("All", 401, all));
        for i in 0..places {
            let own = ir_object(vec![ir_field(&format!("x{i}"), ir_kind("number"))]);
            let types = [ir_named("a.ts", "All"), own];
            let ty = serde_json::json!({"kind": "intersection", "types": types});
            items.push(ir_interface(
                &format!("H{i}"),
                402 + i,
                vec![ir_field("f", ty)],
            ));
        }
        let brand = ir_object(vec![ir_field("brand", ir_literal("Id"))]);
        let id = serde_json::json!({"kind": "intersection", "types": [ir_kind("string"), brand]});
        items.push(ir_interface("Last", 5000, vec![ir_field("id", id)]));
        ir_program("typescript", "a.ts", items)
    };
    let ((few_took, few), (many_took, many)) = part_and_whole(&of(20), 1, &of(1600), 3);
    let times = format!("20 places {few_took:.3}s, 1600 {many_took:.3}s");
    eprintln!("{times}");
    assert!(many_took < 3.5 * few_took, "{times}");
    for s in [&few, &many] {
        let reasons = reasons(s);
        assert!(reasons["H19"].contains("이름 없는 타입이 너무 많습니다"));
        assert!(!reasons.contains_key("H0"));
        assert_eq!(reasons["Last"], "필드 id: 객체가 아닌 타입의 교차 타입");
    }
    assert_eq!(reasons(&many).len(), reasons(&few).len() + 1580);
}

/// The fields that error classes inherit have a limit (issue #388), and so
/// have the unnamed types in them, which each class writes again. Both start
/// again with the declarations: here each is filled to more than half when
/// `Late` is refused, which left something behind, and all is there after
/// the second time around.
#[test]
fn the_limits_start_again_with_the_declarations() {
    let fields = (0..100).map(|i| {
        let name = format!("f{i}{}", "x".repeat(130));
        let object = ir_object(vec![ir_field("y", ir_kind("number"))]);
        let ty = if i < 30 { object } else { ir_kind("number") };
        ir_class_field(&name, ty, None)
    });
    let app = ir_error("App", 1, ("a.ts", &["Error"]), fields.collect());
    let mut items = vec![app];
    items.extend((0..60).map(|i| {
        let above: &[&str] = &["App", "Error"];
        ir_error(&format!("E{i}"), i + 2, ("a.ts", above), vec![])
    }));
    let behind = ir_object(vec![ir_field("z", ir_kind("number"))]);
    let late = vec![
        ir_field("behind", behind),
        ir_field("big", ir_kind("bigint")),
    ];
    items.push(ir_interface("Late", 100, late));
    let s = generate(&ir_program("typescript", "a.ts", items), "demo");
    let header = &s.modules[0].header;
    let unnamed: usize = (header.split("#[derive").skip(1))
        .filter(|code| code.contains("pub y: f64,"))
        .map(|code| "#[derive".len() + code.len())
        .sum();
    assert!(2 * unnamed > super::types::UNNAMED_BYTES, "{unnamed}");
    let inherited = 60 * 100 * (40 + 3 * 130);
    assert!(2 * inherited > super::types::INHERITED_BYTES);
    assert_eq!(reasons(&s)["Late"], "필드 big: bigint");
    let limits = s.notes.iter().filter(|note| note.contains("너무 많"));
    assert_eq!(limits.collect::<Vec<_>>(), Vec::<&String>::new());
    assert_eq!(header.matches("pub y: f64,").count(), 61 * 30);
    assert!(!header.contains("LateBehind"));
}

/// Issue #170: an object is made of all that is inside it and writes only
/// its own fields. Counted by the first, a public program with objects deep
/// inside each other took 154% of the limit for 26% of it in code. Here 60
/// interfaces hold objects 24 deep: 10 MB by what they are made of, 0.5 MB
/// of code.
#[test]
fn an_unnamed_type_counts_as_the_code_it_writes() {
    let items = (0..60)
        .map(|i| {
            let mut ty = ir_kind("number");
            for depth in 0..24 {
                let mut fields: Vec<_> = (0..8)
                    .map(|k| ir_field(&format!("property{k}"), ir_kind("string")))
                    .collect();
                fields.push(ir_field(&format!("in{depth}"), ty));
                ty = ir_object(fields);
            }
            ir_interface(&format!("Q{i}"), i + 1, vec![ir_field("v", ty)])
        })
        .collect();
    let s = generate(&ir_program("typescript", "a.ts", items), "demo");
    assert_eq!(s.notes, Vec::<String>::new());
    let header = &s.modules[0].header;
    assert_eq!(header.matches("pub struct ").count(), 60 + 60 * 24);
    assert!(header.len() < super::types::UNNAMED_BYTES);
}

/// Issue #170: a union of two interfaces is made of two names and writes
/// their fields once per value of the tag. Counted by the names, one of 40
/// values and 40 fields behind eight interfaces that each hold the next one
/// twice (a source of 1550 bytes) took all memory. A union far past the
/// limit is refused before it is made: 2000 values of 2000 fields are four
/// million.
///
/// The survey of a partial conversion takes more than a crate that is built
/// does: the types of a whole project, of which a few go to the crate.
#[test]
fn a_union_counts_as_the_code_it_writes() {
    let number = || ir_kind("number");
    let items = |levels: usize, values: usize, fields: usize| {
        let mut items: Vec<_> = (0..levels)
            .map(|i| {
                let held = |field: &str, own: &str| {
                    let next = ir_named("a.ts", &format!("E{}", i + 1));
                    let own = ir_object(vec![ir_field(own, number())]);
                    let ty = serde_json::json!({"kind": "intersection", "types": [next, own]});
                    ir_field(field, ty)
                };
                ir_interface(
                    &format!("E{i}"),
                    i + 1,
                    vec![held("a", "x"), held("b", "y")],
                )
            })
            .collect();
        let union = ir_union(vec![ir_named("a.ts", "M"), ir_named("a.ts", "N")]);
        items.push(ir_interface(
            &format!("E{levels}"),
            levels + 1,
            vec![ir_field("v", union)],
        ));
        let member = |name: &str, line: usize, tags: Vec<serde_json::Value>| {
            let mut all = vec![ir_field("k", ir_union(tags))];
            all.extend((0..fields).map(|i| ir_field(&format!("f{i}"), number())));
            ir_interface(name, line, all)
        };
        let tags = (0..values).map(|v| ir_literal(&v.to_string())).collect();
        items.push(member("M", levels + 2, tags));
        items.push(member("N", levels + 3, vec![ir_literal("z")]));
        ir_program("typescript", "a.ts", items)
    };
    let of = |levels, values, fields| generate(&items(levels, values, fields), "demo");
    let refused = |s: &Skeleton, name: &str| {
        s.notes.iter().any(|n| {
            n.starts_with(&format!("a.ts: {name}: "))
                && n.contains("이름 없는 타입이 너무 많습니다")
        })
    };
    let s = of(8, 40, 40);
    let header = &s.modules[0].header;
    assert!(
        header.len() < super::types::UNNAMED_BYTES + 100_000,
        "{}",
        header.len()
    );
    assert!(refused(&s, "E0"), "{:?}", s.notes);
    // E0 took all of it, so nothing was left for the ones after it.
    assert!(refused(&s, "E8"), "{:?}", s.notes);
    assert!(header.contains("pub struct M {"));

    let s = of(0, 200, 200);
    assert!(refused(&s, "E0"), "{:?}", s.notes);
    let survey = generate_partial(&items(0, 200, 200), "demo");
    assert_eq!(survey.notes, Vec::<String>::new());
    let core = generate_core(&items(0, 200, 200), "demo");
    assert!(refused(&core, "E0"), "{:?}", core.notes);

    let s = of(0, 2000, 2000);
    assert_eq!(s.notes.len(), 1, "{:?}", s.notes);
    assert!(refused(&s, "E0"), "{:?}", s.notes);
    assert!(s.modules[0].header.contains("pub struct M {"));
}

/// Issues #137 and #170: a part of an intersection is read once, at its last
/// place. `type A0 = B0 & C0; type B0 = A1 & { .. }; type C0 = A1 & ..` read
/// A1 twice, A2 four times and so on, and an interface of 1000 fields named
/// 4000 times took 63 s. A field stands where the last part with its name
/// has it, with that part's type.
#[test]
fn a_part_of_an_intersection_is_read_once() {
    let object = |fields: &[&str]| {
        ir_object(
            fields
                .iter()
                .map(|f| ir_field(f, ir_kind("number")))
                .collect(),
        )
    };
    let all_of =
        |types: Vec<serde_json::Value>| serde_json::json!({"kind": "intersection", "types": types});
    let named = |name: &str| ir_named("a.ts", name);
    let text = |name: &str| ir_object(vec![ir_field(name, ir_kind("string"))]);
    let of = |items| generate(&ir_program("typescript", "a.ts", items), "demo");

    let interface = ir_interface(
        "I",
        1,
        vec![
            ir_field("a", ir_kind("number")),
            ir_field("b", ir_kind("number")),
        ],
    );
    let s = of(vec![
        interface,
        ir_alias("Again", 2, all_of(vec![named("I"), text("a"), named("I")])),
        ir_alias(
            "Last",
            3,
            all_of(vec![named("I"), object(&["c"]), text("a")]),
        ),
        ir_alias("Same", 4, named("Last")),
        ir_alias(
            "Alias",
            5,
            all_of(vec![named("Same"), text("c"), named("Last"), text("b")]),
        ),
    ]);
    assert_eq!(s.notes, Vec::<String>::new());
    for expect in [
        "pub struct Again {\n    pub a: f64,\n    pub b: f64,\n}",
        "pub struct Last {\n    pub b: f64,\n    pub c: f64,\n    pub a: String,\n}",
        "pub struct Alias {\n    pub c: f64,\n    pub a: String,\n    pub b: String,\n}",
    ] {
        let header = &s.modules[0].header;
        assert!(header.contains(expect), "{expect}\n{header}");
    }

    let mut items = Vec::new();
    for i in 0..40 {
        let next = || named(&format!("A{}", i + 1));
        let here = |name: &str| named(&format!("{name}{i}"));
        items.push(ir_alias(
            &format!("A{i}"),
            3 * i + 1,
            all_of(vec![here("B"), here("C")]),
        ));
        items.push(ir_alias(
            &format!("B{i}"),
            3 * i + 2,
            all_of(vec![next(), object(&["b"])]),
        ));
        items.push(ir_alias(
            &format!("C{i}"),
            3 * i + 3,
            all_of(vec![next(), object(&["c"])]),
        ));
    }
    items.push(ir_alias("A40", 121, object(&["v"])));
    let s = of(items);
    assert_eq!(s.notes, Vec::<String>::new());
    let first = "pub struct A0 {\n    pub b: f64,\n    pub v: f64,\n    pub c: f64,\n}";
    assert!(s.modules[0].header.contains(first));

    // An alias inside itself has no fields to give, at any place.
    for types in [
        vec![named("Loop"), object(&["x"])],
        vec![object(&["x"]), named("Loop")],
    ] {
        let s = of(vec![ir_alias("Loop", 1, all_of(types))]);
        assert_eq!(
            s.notes,
            ["a.ts: Loop: 타입 Loop: 자기 자신을 가리키는 별칭 Loop"]
        );
    }
}

/// The parts one intersection reads have a limit, held at both sides of it.
#[test]
fn an_intersection_reads_a_limited_number_of_parts() {
    let object = || ir_object(vec![ir_field("x", ir_kind("number"))]);
    // The intersection is a part itself.
    let wide = |parts: usize| {
        let types: Vec<_> = (1..parts).map(|_| object()).collect();
        let ty = serde_json::json!({"kind": "intersection", "types": types});
        generate(
            &ir_program("typescript", "a.ts", vec![ir_alias("Wide", 1, ty)]),
            "demo",
        )
    };
    let most = super::types::INTERSECTION_PARTS;
    let within = wide(most);
    assert!(within.notes.is_empty(), "{:?}", within.notes);
    assert!(
        within.modules[0]
            .header
            .contains("pub struct Wide {\n    pub x: f64,\n}")
    );
    let past = wide(most + 1);
    assert!(!past.modules[0].header.contains("pub struct Wide"));
    let reason = "교차 타입 하나가 읽는 타입이 너무 많습니다";
    assert!(past.notes[0].contains(reason), "{:?}", past.notes);
}

/// Issue #137: `auto()` after the largest `i64` is one no `i64` holds. The
/// enum keeps its members and has no `value()`, as with any value the rules
/// cannot tell; one below the largest it is the largest.
#[test]
fn auto_past_the_largest_integer_is_a_value_not_known() {
    let big = |first: i64| {
        let member = |name: &str, value: serde_json::Value, source: String| serde_json::json!({"name": name, "value": value, "source": source});
        let item = serde_json::json!({"item": "enum", "name": "Big", "exported": true, "base": "Enum",
            "members": [
                member("A", first.into(), first.to_string()),
                member("B", serde_json::Value::Null, "auto()".to_string()),
            ],
            "snippet": ir_snippet(1)});
        let s = generate(&ir_program("python", "a.py", vec![item]), "demo");
        s.modules[0].header.clone()
    };
    let last = big(i64::MAX - 1);
    assert!(
        last.contains("            Big::B => 9223372036854775807,"),
        "{last}"
    );
    let past = big(i64::MAX);
    assert!(past.contains("pub enum Big {"), "{past}");
    assert!(!past.contains("fn value("), "{past}");
}

/// Issue #171: `auto()` after a smaller value is the largest value so far
/// plus one, not the last (`A = 5, B = 1, C = auto()` is 6 in CPython
/// 3.12.13 and 3.14.6), and the largest `i64` before a smaller value still
/// leaves none for it.
#[test]
fn auto_counts_from_the_largest_value_so_far() {
    // Each member's value; `None` is `auto()`.
    let code = |values: &[Option<i64>]| {
        let members: Vec<serde_json::Value> = ["A", "B", "C", "D"]
            .iter()
            .zip(values)
            .map(|(name, value)| {
                let source = value.map_or("auto()".to_string(), |v| v.to_string());
                serde_json::json!({"name": name, "value": value, "source": source})
            })
            .collect();
        let item = serde_json::json!({"item": "enum", "name": "Level", "exported": true,
            "base": "Enum", "members": members, "snippet": ir_snippet(1)});
        let s = generate(&ir_program("python", "a.py", vec![item]), "demo");
        s.modules[0].header.clone()
    };
    for (values, expected) in [
        (vec![Some(5), Some(1), None, None], [5, 1, 6, 7]),
        (vec![Some(-3), Some(-5), None, Some(9)], [-3, -5, -2, 9]),
        (vec![Some(1), None, Some(7), None], [1, 2, 7, 8]),
        (vec![None, None, Some(0), None], [1, 2, 0, 3]),
    ] {
        let code = code(&values);
        for (name, value) in ["A", "B", "C", "D"].iter().zip(expected) {
            let line = format!("            Level::{name} => {value},\n");
            assert!(code.contains(&line), "{values:?}: {line}{code}");
        }
    }
    let past = code(&[Some(i64::MAX), Some(1), None]);
    assert!(past.contains("pub enum Level {"), "{past}");
    assert!(!past.contains("fn value("), "{past}");
}

/// Issue #201: only a call of `auto` counts on; what a function whose name
/// ends like it gives is not known, and the enum has no `value()` then.
#[test]
fn only_a_call_of_auto_is_auto() {
    let code = |source: &str| {
        let item = serde_json::json!({"item": "enum", "name": "Level", "exported": true, "base": "Enum",
            "members": [
                {"name": "A", "value": 4, "source": "4"},
                {"name": "B", "value": null, "source": source},
            ],
            "snippet": ir_snippet(1)});
        let s = generate(&ir_program("python", "a.py", vec![item]), "demo");
        s.modules[0].header.clone()
    };
    for source in ["auto()", "enum.auto()", "e.auto()"] {
        let code = code(source);
        assert!(
            code.contains("            Level::B => 5,\n"),
            "{source}: {code}"
        );
    }
    for source in [
        "next_auto()",
        "enum.next_auto()",
        "1 + auto()",
        "-enum.auto()",
        "Auto()",
        ".auto()",
        "auto",
    ] {
        let code = code(source);
        assert!(code.contains("pub enum Level {"), "{source}: {code}");
        assert!(!code.contains("fn value("), "{source}: {code}");
    }
}

/// Review of PR #122, the failure issue #91 names (the process aborted
/// with a stack overflow instead of stopping with a reason): an unnamed
/// type that holds itself. `children: (TreeNode & { index: number })[]`
/// is an unnamed struct of TreeNode's fields and `index`, and one of
/// those fields is `children`: the same unnamed struct once more, under a
/// longer name, without end. The same for a union that holds the
/// interface it is a field of. Now the declaration stops at the second
/// one and says which unnamed type it is.
#[test]
fn an_unnamed_type_that_holds_itself_stops_with_the_reason() {
    let number = || serde_json::json!({"kind": "number"});
    let string = || serde_json::json!({"kind": "string"});
    let with_index = |name: &str| {
        let index = ir_object(vec![ir_field("index", number())]);
        let both =
            serde_json::json!({"kind": "intersection", "types": [ir_named("a.ts", name), index]});
        serde_json::json!({"kind": "array", "element": both})
    };
    let tree = ir_program(
        "typescript",
        "a.ts",
        vec![ir_interface(
            "TreeNode",
            1,
            vec![
                ir_field("name", string()),
                ir_field("children", with_index("TreeNode")),
            ],
        )],
    );
    let s = generate(&tree, "demo");
    assert_eq!(
        s.notes,
        [
            "a.ts: TreeNode: 필드 children: 필드 children: 자기 자신을 담는 이름 없는 객체 타입 TreeNodeChildrenItem"
        ]
    );
    assert_eq!(declarations(&s), "");

    let or_end = |name: &str| {
        let end = ir_object(vec![ir_field("kind", ir_literal("end"))]);
        serde_json::json!({"kind": "union", "types": [end, ir_named("a.ts", name)]})
    };
    let step = ir_program(
        "typescript",
        "a.ts",
        vec![ir_interface(
            "Step",
            1,
            vec![
                ir_field("kind", ir_literal("step")),
                ir_field("value", number()),
                ir_field("next", or_end("Step")),
            ],
        )],
    );
    let s = generate(&step, "demo");
    assert_eq!(
        s.notes,
        ["a.ts: Step: 필드 next: 필드 next: 자기 자신을 담는 이름 없는 유니언 StepNext"]
    );
    assert_eq!(declarations(&s), "");

    // Not through a declaration at all: the type of a parameter. `Pair`
    // is declared; the function is left to the model, with the reason.
    let pair = ir_program(
        "typescript",
        "a.ts",
        vec![
            ir_interface("Pair", 1, vec![ir_field("other", with_index("Pair"))]),
            ir_function("walk", 2, with_index("Pair")),
        ],
    );
    let s = generate(&pair, "demo");
    assert_eq!(
        s.notes,
        [
            "a.ts: Pair: 필드 other: 필드 other: 자기 자신을 담는 이름 없는 객체 타입 PairOtherItem",
            "a.ts: walk의 시그니처를 규칙으로 정하지 못해 모델이 함수 전체를 씁니다: 매개변수 a: 필드 other: 자기 자신을 담는 이름 없는 객체 타입 WalkAItem",
        ]
    );
}

/// The shapes next to the ones above that do end, each with what the
/// rules wrote for it before issue #91 (this test passes on that code):
/// the unnamed type holds another interface that holds the first; the
/// unnamed type is given a name; the same unnamed type is met again
/// inside a declaration begun in between, which by then has a name to
/// close on; and it is met again next to itself, not inside itself.
#[test]
fn unnamed_types_that_come_back_to_a_declared_type_are_written_once() {
    let number = || serde_json::json!({"kind": "number"});
    let string = || serde_json::json!({"kind": "string"});
    let array = |ty: serde_json::Value| serde_json::json!({"kind": "array", "element": ty});
    let with_index = |name: &str| {
        let index = ir_object(vec![ir_field("index", number())]);
        serde_json::json!({"kind": "intersection", "types": [ir_named("a.ts", name), index]})
    };
    let derive = "#[derive(Debug, Clone, PartialEq, serde::Serialize)]";

    let through_leaf = ir_program(
        "typescript",
        "a.ts",
        vec![
            ir_interface(
                "TreeNode",
                1,
                vec![
                    ir_field("name", string()),
                    ir_field("children", array(with_index("Leaf"))),
                ],
            ),
            ir_interface(
                "Leaf",
                2,
                vec![
                    ir_field("name", string()),
                    ir_field("children", array(ir_named("a.ts", "TreeNode"))),
                ],
            ),
        ],
    );
    let s = generate(&through_leaf, "demo");
    assert_eq!(s.notes, [] as [&str; 0]);
    assert_eq!(
        declarations(&s),
        format!(
            "{derive}\npub struct TreeNodeChildrenItem {{\n    pub name: String,\n    pub children: Vec<TreeNode>,\n    pub index: f64,\n}}\n\n\
             {derive}\npub struct TreeNode {{\n    pub name: String,\n    pub children: Vec<TreeNodeChildrenItem>,\n}}\n\n\
             {derive}\npub struct Leaf {{\n    pub name: String,\n    pub children: Vec<TreeNode>,\n}}"
        )
    );

    let given_a_name = ir_program(
        "typescript",
        "a.ts",
        vec![
            ir_interface(
                "TreeNode",
                1,
                vec![
                    ir_field("name", string()),
                    ir_field("children", array(ir_named("a.ts", "Child"))),
                ],
            ),
            ir_alias("Child", 2, with_index("TreeNode")),
        ],
    );
    let s = generate(&given_a_name, "demo");
    assert_eq!(s.notes, [] as [&str; 0]);
    assert_eq!(
        declarations(&s),
        format!(
            "{derive}\npub struct Child {{\n    pub name: String,\n    pub children: Vec<Child>,\n    pub index: f64,\n}}\n\n\
             {derive}\npub struct TreeNode {{\n    pub name: String,\n    pub children: Vec<Child>,\n}}"
        )
    );

    let end_or = |name: &str| {
        let end = ir_object(vec![ir_field("kind", ir_literal("end"))]);
        serde_json::json!({"kind": "union", "types": [end, ir_named("a.ts", name)]})
    };
    let through_last = ir_program(
        "typescript",
        "a.ts",
        vec![
            ir_interface(
                "Step",
                1,
                vec![
                    ir_field("kind", ir_literal("step")),
                    ir_field("value", number()),
                    ir_field("next", end_or("Last")),
                ],
            ),
            ir_interface(
                "Last",
                2,
                vec![
                    ir_field("kind", ir_literal("last")),
                    ir_field("back", array(ir_named("a.ts", "Step"))),
                ],
            ),
        ],
    );
    let s = generate(&through_last, "demo");
    assert_eq!(s.notes, [] as [&str; 0]);
    assert_eq!(
        declarations(&s),
        format!(
            "{derive}\n#[serde(tag = \"kind\")]\npub enum StepNext {{\n    #[serde(rename = \"end\")]\n    End,\n    #[serde(rename = \"last\")]\n    Last {{\n        back: Vec<Step>,\n    }},\n}}\n\n\
             impl StepNext {{\n    /// `.kind` of the TypeScript value.\n    pub fn kind(&self) -> &'static str {{\n        match self {{\n            StepNext::End {{ .. }} => \"end\",\n            StepNext::Last {{ .. }} => \"last\",\n        }}\n    }}\n}}\n\n\
             {derive}\npub struct Step {{\n    pub kind: String,\n    pub value: f64,\n    pub next: StepNext,\n}}\n\n\
             {derive}\npub struct Last {{\n    pub kind: String,\n    pub back: Vec<Step>,\n}}"
        )
    );

    // `{ a: X }` twice, the second inside the declaration of X that the
    // first one began: two structs.
    let holds_x = || ir_object(vec![ir_field("a", ir_named("a.ts", "X"))]);
    let in_between = ir_program(
        "typescript",
        "a.ts",
        vec![
            ir_interface("First", 1, vec![ir_field("k", holds_x())]),
            ir_interface("X", 2, vec![ir_field("f", holds_x())]),
        ],
    );
    let s = generate(&in_between, "demo");
    assert_eq!(
        s.notes,
        [
            "a.ts: Xf: 자기 자신을 담는 타입이라 Box(값을 힙에 따로 두는 Rust 타입)에 담은 필드: Xf.a, X.f. 1만 개 넘게 이으면 버리거나 복사할 때 스택이 모자라 프로그램이 멈출 수 있습니다",
            types::OWNED_NOTE
        ]
    );
    assert_eq!(
        declarations(&s),
        format!(
            "{derive}\npub struct Xf {{\n    pub a: Box<X>,\n}}\n\n\
             {derive}\npub struct X {{\n    pub f: Box<Xf>,\n}}\n\n\
             {derive}\npub struct FirstK {{\n    pub a: X,\n}}\n\n\
             {derive}\npub struct First {{\n    pub k: FirstK,\n}}"
        )
    );

    // The same unnamed type three times in one declaration, each next to
    // the others and none inside itself: a struct for each place.
    let k = || ir_object(vec![ir_field("k", number())]);
    let side_by_side = ir_program(
        "typescript",
        "a.ts",
        vec![ir_interface(
            "X",
            1,
            vec![
                ir_field("a", array(k())),
                ir_field("b", array(k())),
                ir_field("c", k()),
            ],
        )],
    );
    let s = generate(&side_by_side, "demo");
    assert_eq!(s.notes, [] as [&str; 0]);
    assert_eq!(
        declarations(&s),
        format!(
            "{derive}\npub struct XaItem {{\n    pub k: f64,\n}}\n\n\
             {derive}\npub struct XbItem {{\n    pub k: f64,\n}}\n\n\
             {derive}\npub struct Xc {{\n    pub k: f64,\n}}\n\n\
             {derive}\npub struct X {{\n    pub a: Vec<XaItem>,\n    pub b: Vec<XbItem>,\n    pub c: Xc,\n}}"
        )
    );
}

/// Issue #150: what a refused declaration wrote before the field the rules
/// cannot move (the structs of its unnamed types, their names) is taken
/// back. `BadQ` stayed in the header with nothing that uses it; the names
/// moved a later type to `..2`; and a later declaration whose unnamed type
/// got the name took the struct, so of two declarations with one and the
/// same field one was written, over a `Bad` that is nowhere.
#[test]
fn a_refused_declaration_takes_back_what_it_wrote() {
    let number = || serde_json::json!({"kind": "number"});
    let bigint = || serde_json::json!({"kind": "bigint"});
    let object = |name: &str, ty: serde_json::Value| ir_object(vec![ir_field(name, ty)]);
    let bad = |name: &str, first: serde_json::Value| {
        ir_interface(
            "Bad",
            1,
            vec![ir_field(name, first), ir_field("b", bigint())],
        )
    };
    let run = |items: Vec<serde_json::Value>| {
        let s = generate(&ir_program("typescript", "a.ts", items), "demo");
        (s.notes.join("\n"), declarations(&s))
    };
    let bad_note = "a.ts: Bad: 필드 b: bigint";
    let derive = "#[derive(Debug, Clone, PartialEq, serde::Serialize)]";

    // Nothing is left, of an object, a tagged union or a type inside one.
    let union = serde_json::json!({"kind": "union", "types": [
        ir_object(vec![ir_field("kind", ir_literal("a")), ir_field("x", number())]),
        ir_object(vec![ir_field("kind", ir_literal("b"))]),
    ]});
    for first in [
        object("k", number()),
        object("k", object("z", number())),
        object("k", ir_named("a.ts", "Bad")),
        union,
    ] {
        assert_eq!(run(vec![bad("q", first)]), (bad_note.into(), "".into()));
    }

    // The name is free again.
    let later = ir_interface("BadGood", 2, vec![ir_field("q", object("w", number()))]);
    let written = format!(
        "{derive}\npub struct BadGoodQ {{\n    pub w: f64,\n}}\n\n{derive}\npub struct BadGood {{\n    pub q: BadGoodQ,\n}}"
    );
    for items in [
        vec![bad("goodQ", object("k", number())), later.clone()],
        vec![later.clone(), bad("goodQ", object("k", number()))],
        vec![later],
    ] {
        assert_eq!(run(items).1, written);
    }

    // One type, one judgment, whatever name its place gives it.
    let holds_bad = || vec![ir_field("q", object("k", ir_named("a.ts", "Bad")))];
    let good = || ir_interface("BadGood", 2, holds_bad());
    let other = || ir_interface("Other", 3, holds_bad());
    let first = || bad("goodQ", object("k", ir_named("a.ts", "Bad")));
    let reason = "필드 q: 필드 k: 필드 b: bigint";
    let notes = format!("{bad_note}\na.ts: BadGood: {reason}\na.ts: Other: {reason}");
    for items in [
        vec![first(), good(), other()],
        vec![other(), good(), first()],
    ] {
        assert_eq!(run(items), (notes.clone(), String::new()));
    }
}

/// Issue #150: a declaration that names another one still being read was
/// written, and stayed when that one was refused: `struct Player { team:
/// Option<Team> }` without a `Team` (E0425). It is refused with the way to
/// the cause, and so is what names it, in a function type too. What names
/// none of them is written.
#[test]
fn what_names_a_refused_declaration_is_refused_with_the_way_to_it() {
    let number = || serde_json::json!({"kind": "number"});
    let named = |name: &str| ir_named("a.ts", name);
    let array = |of: serde_json::Value| serde_json::json!({"kind": "array", "element": of});
    let or_null = |of: serde_json::Value| serde_json::json!({"kind": "union", "types": [of, {"kind": "null"}]});
    let team = || {
        let fields = vec![
            ir_field("players", array(named("Player"))),
            ir_field("extra", serde_json::json!({"kind": "bigint"})),
        ];
        ir_interface("Team", 1, fields)
    };
    let hook = serde_json::json!({"kind": "function", "params": [{"name": "p", "ty": named("Player"),
        "optional": false, "rest": false, "default": null, "pattern": null, "mutated": false}],
        "returns": {"kind": "void"}});
    let rest = || {
        vec![
            ir_interface(
                "Player",
                2,
                vec![
                    ir_field("club", ir_object(vec![ir_field("hooks", named("Hooks"))])),
                    ir_field("team", or_null(named("Team"))),
                ],
            ),
            ir_interface("Hooks", 3, vec![ir_field("on", hook.clone())]),
            ir_alias("Players", 4, array(named("Player"))),
            ir_interface("Lone", 5, vec![ir_field("n", number())]),
            ir_interface("T", 6, vec![ir_field("n", number())]),
        ]
    };
    let written = |s: &Skeleton| {
        let header = &s.modules[0].header;
        let lines = header.lines().filter(|l| l.starts_with("pub "));
        lines.map(str::to_string).collect::<Vec<_>>()
    };
    let mut items = vec![team()];
    items.extend(rest());
    let s = generate(&ir_program("typescript", "a.ts", items), "demo");
    assert_eq!(
        s.notes,
        [
            "a.ts: Hooks: 필드 on: 필드 team: 필드 extra: bigint",
            "a.ts: Player: 필드 team: 필드 extra: bigint",
            "a.ts: Players: 타입 Players: 필드 team: 필드 extra: bigint",
            "a.ts: Team: 필드 extra: bigint",
        ]
    );
    assert_eq!(written(&s), ["pub struct Lone {", "pub struct T {"]);
    let (passed, report) = cargo_check(&s);
    assert!(passed, "{report}");

    // Without the field that refuses `Team` every one is written.
    let players = vec![ir_field("players", array(named("Player")))];
    let mut items = vec![ir_interface("Team", 1, players)];
    items.extend(rest());
    let s = generate(&ir_program("typescript", "a.ts", items), "demo");
    assert_eq!(written(&s).len(), 7, "{:?}", written(&s));

    // A type parameter is no declared type of its name: `Box<T>` stays.
    let mut generic = ir_interface(
        "Pair",
        1,
        vec![ir_field(
            "a",
            serde_json::json!({"kind": "type_param", "name": "T"}),
        )],
    );
    generic["type_params"] = serde_json::json!(["T"]);
    let refused = ir_interface(
        "T",
        2,
        vec![ir_field("b", serde_json::json!({"kind": "bigint"}))],
    );
    let s = generate(
        &ir_program("typescript", "a.ts", vec![generic, refused]),
        "demo",
    );
    assert_eq!(s.notes, ["a.ts: T: 필드 b: bigint"]);
    assert_eq!(written(&s), ["pub struct Pair<T> {"]);
}

/// A struct with a type parameter no field uses did not build (E0392), nor
/// did an alias (E0091). A struct gets a `PhantomData` field that is not in
/// the JSON, for the parameters rustc misses: one handed to another type
/// counts when that type uses its own. An enum and an alias are refused,
/// with what names them, but not for a parameter they hand to a struct,
/// which uses it by now. A type that uses its parameters is as it was.
#[test]
fn a_type_parameter_no_field_uses_gets_a_field_or_the_reason() {
    let param = |name: &str| serde_json::json!({"kind": "type_param", "name": name});
    let string = || serde_json::json!({"kind": "string"});
    let of = |name: &str, args: &[&str]| {
        let args: Vec<serde_json::Value> = args.iter().map(|a| param(a)).collect();
        serde_json::json!({"kind": "named", "name": name, "file": "a.ts", "args": args})
    };
    let or_null = |of: serde_json::Value| serde_json::json!({"kind": "union", "types": [of, {"kind": "null"}]});
    let array = |of: serde_json::Value| serde_json::json!({"kind": "array", "element": of});
    let with = |params: &[&str], mut item: serde_json::Value| {
        item["type_params"] = serde_json::json!(params);
        item
    };
    let call = serde_json::json!({"kind": "function", "params": [{"name": "x", "ty": param("T"),
        "optional": false, "rest": false, "default": null, "pattern": null, "mutated": false}],
        "returns": {"kind": "void"}});
    let outcome = serde_json::json!({"kind": "union", "types": [
        ir_object(vec![ir_field("kind", ir_literal("ok")), ir_field("value", param("T"))]),
        ir_object(vec![ir_field("kind", ir_literal("bad")), ir_field("text", string())]),
    ]});
    let interface = |name: &str, line: usize, params: &[&str], fields| {
        with(params, ir_interface(name, line, fields))
    };
    let items = vec![
        interface("Event", 1, &["T"], vec![ir_field("name", string())]),
        interface(
            "Pair",
            2,
            &["K", "T", "U"],
            vec![ir_field("v", array(param("T")))],
        ),
        interface(
            "Chain",
            3,
            &["T"],
            vec![ir_field("next", or_null(of("Chain", &["T"])))],
        ),
        interface(
            "A",
            4,
            &["T"],
            vec![ir_field("b", or_null(of("B", &["T"])))],
        ),
        interface(
            "B",
            5,
            &["T"],
            vec![ir_field("a", or_null(of("A", &["T"])))],
        ),
        interface("Taken", 6, &["T"], vec![ir_field("unusedParams", string())]),
        interface("Hook", 7, &["T"], vec![ir_field("on", call)]),
        interface(
            "Holds",
            8,
            &["T"],
            vec![ir_field("hook", of("Hook", &["T"]))],
        ),
        with(&["T", "E"], ir_alias("Outcome", 9, outcome)),
        with(&["T"], ir_alias("Id", 10, string())),
        ir_interface(
            "User",
            11,
            vec![ir_field(
                "id",
                serde_json::json!({"kind": "named",
            "name": "Id", "file": "a.ts", "args": [{"kind": "string"}]}),
            )],
        ),
        with(&["T"], ir_alias("Again", 12, array(of("Event", &["T"])))),
        with(
            &["T", "U"],
            ir_alias("Far", 13, or_null(of("Again", &["U"]))),
        ),
        with(&["T"], ir_alias("Way", 14, of("Id", &["T"]))),
    ];
    let s = generate(&ir_program("typescript", "a.ts", items), "demo");
    assert_eq!(
        s.notes[..5],
        [
            "a.ts: Far: 쓰지 않는 타입 매개변수 T",
            "a.ts: Id: 쓰지 않는 타입 매개변수 T",
            "a.ts: Outcome: 쓰지 않는 타입 매개변수 E",
            "a.ts: User: 필드 id: 쓰지 않는 타입 매개변수 T",
            "a.ts: Way: 쓰지 않는 타입 매개변수 T",
        ]
    );
    let header = &s.modules[0].header;
    assert!(
        header.contains("pub type Again<T> = Vec<Event<T>>;"),
        "{header}"
    );
    let block = |name: &str| {
        let from = header.find(&format!("pub struct {name}<")).unwrap();
        let to = header[from..].find("\n}").unwrap();
        header[from..from + to].to_string()
    };
    for (name, field) in [
        ("Event", "unused_params: std::marker::PhantomData<T>"),
        ("Pair", "unused_params: std::marker::PhantomData<(K, U)>"),
        ("Chain", "unused_params: std::marker::PhantomData<T>"),
        ("A", "unused_params: std::marker::PhantomData<T>"),
        ("B", "unused_params: std::marker::PhantomData<T>"),
        ("Taken", "unused_params2: std::marker::PhantomData<T>"),
    ] {
        let last = format!("    #[serde(skip)]\n    pub {field},");
        assert!(block(name).ends_with(&last), "{name}: {}", block(name));
    }
    for name in ["Hook", "Holds"] {
        assert!(!block(name).contains("PhantomData"), "{}", block(name));
    }
    let (passed, report) = cargo_check(&s);
    assert!(passed, "{report}");
}

/// A refused declaration makes the rules declare all others again (issue
/// #150), and the names of type parameters are still taken then: the
/// unnamed type of `q` is not another `AbQ`.
#[test]
fn a_type_parameter_keeps_its_name_when_declarations_start_over() {
    let inner = || ir_object(vec![ir_field("k", ir_kind("number"))]);
    let param = serde_json::json!({"kind": "type_param", "name": "AbQ"});
    let bad = vec![
        ir_field("q", inner()),
        ir_field("b", serde_json::json!({"kind": "other", "text": "bigint"})),
    ];
    let items = vec![
        ir_interface("Bad", 1, bad),
        ir_generic(
            ir_interface("Ab", 2, vec![ir_field("q", inner()), ir_field("v", param)]),
            &["AbQ"],
        ),
    ];
    let s = generate(&ir_program("typescript", "a.ts", items), "demo");
    let header = &s.modules[0].header;
    assert!(!header.contains("BadQ"), "{header}");
    assert!(
        header.contains("pub struct Ab<AbQ> {\n    pub q: AbQ2,\n    pub v: AbQ,\n}"),
        "{header}"
    );
}

/// Issue #170: an unnamed object type is told apart by the text of its
/// fields, `name:type` with `,` between two and `?` after an optional name.
/// A name with those letters in it read as other fields: the one field
/// `"a:String,b": number` as `a: string; b: number`, and `"a?": string` as
/// `a?: string`. At a place of the same name (`AbQ.r` and `Ab.q_r` are both
/// `AbQr`) the second type took the struct of the first, with other fields.
/// Two types that are made of the same fields still share one.
#[test]
fn a_property_name_with_the_marks_between_fields_is_one_field() {
    let text = || ir_kind("string");
    let number = || ir_kind("number");
    let optional = |name: &str| {
        let mut field = ir_field(name, text());
        field["optional"] = true.into();
        field
    };
    let holder = |name: &str, line: usize, field: &str, fields| {
        ir_interface(name, line, vec![ir_field(field, ir_object(fields))])
    };
    let items = vec![
        holder(
            "AbQ",
            1,
            "r",
            vec![ir_field("a", text()), ir_field("b", number())],
        ),
        holder("Ab", 2, "q_r", vec![ir_field("a:String,b", number())]),
        holder("OpQ", 3, "r", vec![optional("a")]),
        holder("Op", 4, "q_r", vec![ir_field("a?", text())]),
        holder(
            "EsQ",
            5,
            "r",
            vec![ir_field("a\\", text()), ir_field("b", number())],
        ),
        holder("Es", 6, "q_r", vec![ir_field("a\\:String,b", number())]),
        // The same fields at a place of the same name: one struct.
        holder(
            "CdQ",
            7,
            "r",
            vec![ir_field("a", text()), ir_field("b:c", number())],
        ),
        holder(
            "Cd",
            8,
            "q_r",
            vec![ir_field("a", text()), ir_field("b:c", number())],
        ),
    ];
    let s = generate(&ir_program("typescript", "a.ts", items), "demo");
    assert_eq!(s.notes, Vec::<String>::new());
    let code = declarations(&s);
    for expect in [
        "pub struct AbQr {\n    pub a: String,\n    pub b: f64,\n}",
        "pub struct AbQ {\n    pub r: AbQr,\n}",
        "pub struct AbQr2 {\n    #[serde(rename = \"a:String,b\")]\n    pub a_string_b: f64,\n}",
        "pub struct Ab {\n    pub q_r: AbQr2,\n}",
        "pub struct OpQr {\n    #[serde(skip_serializing_if = \"Option::is_none\")]\n    pub a: Option<String>,\n}",
        "pub struct OpQr2 {\n    #[serde(rename = \"a?\")]\n    pub a: String,\n}",
        "pub struct Op {\n    pub q_r: OpQr2,\n}",
        "pub struct Es {\n    pub q_r: EsQr2,\n}",
        "pub struct CdQ {\n    pub r: CdQr,\n}",
        "pub struct Cd {\n    pub q_r: CdQr,\n}",
    ] {
        assert!(code.contains(expect), "{expect}\n{code}");
    }
    assert!(!code.contains("CdQr2"), "{code}");
    let (passed, report) = cargo_check(&s);
    assert!(passed, "{report}");
}

/// Issue #227: the reason for parameters nothing uses stands at every type
/// and function that names the alias, so it names the first three. With
/// all of them a source of 190 KB gave about 108 MB of notes.
#[test]
fn the_reason_for_many_unused_type_parameters_is_short() {
    let params: Vec<String> = (0..4000).map(|i| format!("P{i}")).collect();
    let params: Vec<&str> = params.iter().map(String::as_str).collect();
    let items = vec![
        ir_generic(ir_alias("Wide", 1, ir_kind("string")), &params),
        ir_interface("User", 2, vec![ir_field("w", ir_applied("Wide", vec![]))]),
    ];
    let s = generate(&ir_program("typescript", "a.ts", items), "demo");
    assert_eq!(
        s.notes[..2],
        [
            "a.ts: User: 필드 w: 쓰지 않는 타입 매개변수 P0, P1, P2 외 3997개",
            "a.ts: Wide: 쓰지 않는 타입 매개변수 P0, P1, P2 외 3997개",
        ]
    );
}

/// Issue #227: `json.dumps` writes a `NamedTuple` as a list, a generic one
/// too: it had the derived object. Its `impl` asks for what its fields use
/// of the parameters, and the field for the ones they do not is no item.
#[test]
fn a_generic_named_tuple_is_a_list_in_json() {
    let field = |name: &str, ty: serde_json::Value| {
        serde_json::json!({"name": name, "ty": ty, "optional": false, "readonly": false,
            "is_static": false, "private": false, "initializer": null})
    };
    let tuple = |name: &str, line: usize, params: &[&str], fields| {
        let mut class = ir_generic(ir_class(name, line, fields), params);
        class["named_tuple"] = true.into();
        class
    };
    let text = || ir_kind("string");
    let param = |name: &str| serde_json::json!({"kind": "type_param", "name": name});
    let odd = ["S", "S2", "SerializeTuple", "Result"];
    let items = vec![
        tuple(
            "Entry",
            1,
            &["K", "T"],
            vec![field("name", text()), field("value", param("T"))],
        ),
        tuple("Mark", 2, &["T"], vec![field("label", text())]),
        tuple("Plain", 3, &[], vec![field("label", text())]),
        // The method's own parameter is called `S` too.
        tuple(
            "Pair",
            4,
            &["T", "S"],
            vec![field("first", param("T")), field("second", param("S"))],
        ),
        tuple("Only", 5, &["S"], vec![field("value", param("S"))]),
        tuple(
            "Odd",
            6,
            &odd,
            (odd.iter())
                .map(|name| field(&format!("in_{}", name.to_lowercase()), param(name)))
                .collect(),
        ),
    ];
    let s = generate(&ir_program("python", "main.py", items), "demo");
    let code = declarations(&s);
    let head = "    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {\n        use serde::ser::SerializeTuple;\n";
    for expect in [
        format!(
            "impl<K, T> serde::Serialize for Entry<K, T> where T: serde::Serialize {{\n{head}        let mut items = s.serialize_tuple(2)?;\n        items.serialize_element(&self.name)?;\n        items.serialize_element(&self.value)?;\n        items.end()\n"
        ),
        format!(
            "impl<T> serde::Serialize for Mark<T> {{\n{head}        let mut items = s.serialize_tuple(1)?;\n        items.serialize_element(&self.label)?;\n        items.end()\n"
        ),
        format!(
            "impl serde::Serialize for Plain {{\n{head}        let mut items = s.serialize_tuple(1)?;\n"
        ),
        "#[derive(Debug, Clone, PartialEq)]\npub struct Mark<T> {\n    pub label: String,\n    pub unused_params: std::marker::PhantomData<T>,\n}".to_string(),
        "impl<T, S> serde::Serialize for Pair<T, S> where T: serde::Serialize, S: serde::Serialize {\n    fn serialize<S2: serde::Serializer>(&self, s: S2) -> Result<S2::Ok, S2::Error> {\n".to_string(),
        "impl<S> serde::Serialize for Only<S> where S: serde::Serialize {\n    fn serialize<S2: serde::Serializer>(".to_string(),
        "impl<S, S2, SerializeTuple, Result2> serde::Serialize for Odd<S, S2, SerializeTuple, Result2> ".to_string(),
        "    fn serialize<S3: serde::Serializer>(&self, s: S3) -> Result<S3::Ok, S3::Error> {\n".to_string(),
    ] {
        assert!(code.contains(&expect), "{expect}\n{code}");
    }
    let (passed, report) = cargo_check(&s);
    assert!(passed, "{report}");
}

/// Issue #227: `İTeam` is `I`, a combining dot and `Team` in Rust. The dot
/// ended the name where the rules look for who names a refused type, and
/// `Player` stayed with a type that is nowhere (E0425).
#[test]
fn a_refused_type_is_found_by_a_name_with_a_combining_mark() {
    let items = vec![
        ir_interface(
            "\u{130}Team",
            1,
            vec![
                ir_field("players", ir_array(ir_named("a.ts", "Player"))),
                ir_field("budget", ir_kind("bigint")),
            ],
        ),
        ir_interface(
            "Player",
            2,
            vec![ir_field("team", ir_or_null("\u{130}Team"))],
        ),
        ir_interface("Card", 3, vec![ir_field("n", ir_kind("number"))]),
    ];
    let s = generate(&ir_program("typescript", "a.ts", items), "demo");
    assert!(
        s.notes
            .contains(&"a.ts: Player: 필드 team: 필드 budget: bigint".to_string()),
        "{:?}",
        s.notes
    );
    let code = declarations(&s);
    assert!(
        !code.contains("Player") && code.contains("pub struct Card {"),
        "{code}"
    );
}

/// Issue #227: an interface that stands for objects of a class is refused
/// with the class, and a class that holds an object by it with the
/// interface. The first of the two was found one time around later, so of
/// classes that hold each other's interfaces every round refused one, and
/// 400 of them in one program took ten times as long as in ten. Now all go
/// in one round, with the reasons they had.
#[test]
fn classes_behind_a_refused_one_are_refused_in_one_round() {
    let chain = |n: usize| {
        let method = ir_method("go", vec![], "void", serde_json::json!({}));
        let mut items = Vec::new();
        for i in 0..n {
            let mut step = ir_interface(&format!("T{i}"), 2 * i + 1, vec![]);
            step["methods"] = serde_json::json!([method]);
            step["objects"] = serde_json::json!({
                "classes": [{"name": format!("C{i}"), "file": "a.ts"}], "changed": []});
            let held = match i {
                0 => ir_class_field("big", ir_kind("bigint"), None),
                _ => ir_class_field("t", ir_named("a.ts", &format!("T{}", i - 1)), None),
            };
            let mut class = ir_class(&format!("C{i}"), 2 * i + 2, vec![held]);
            class["methods"] = serde_json::json!([method]);
            items.extend([step, class]);
        }
        ir_program("typescript", "a.ts", items)
    };
    let s = generate(&chain(12), "demo");
    let reasons = reasons(&s);
    assert_eq!(reasons.len(), 24);
    let first = "interface T0: 클래스 C0: 필드 big: bigint";
    assert_eq!(reasons["T0"], first);
    assert_eq!(reasons["C1"], format!("필드 t: {first}"));
    assert_eq!(
        reasons["T2"],
        format!("interface T2: 클래스 C2: 필드 t: interface T1: 클래스 C1: 필드 t: {first}")
    );
    assert!(!s.modules[0].header.contains("pub "));

    let ((part_took, _), (whole_took, _)) = part_and_whole(&chain(40), 10, &chain(400), 3);
    let times = format!("10 times 40 {part_took:.3}s, 400 {whole_took:.3}s");
    eprintln!("{times}");
    assert!(whole_took < 4.5 * part_took, "{times}");
}

/// Review of PR #399: an interface whose method takes or gives an object of
/// a refused one was refused one round later too, so nine of them in a row
/// passed the limit of rounds and every type of the program was refused, the
/// `Point` next to them as well. Now they go in one round, with the reasons
/// they had.
#[test]
fn interfaces_behind_a_refused_one_in_a_method_leave_the_rest() {
    for takes in [true, false] {
        let method = |i: usize| {
            let none = serde_json::json!({});
            let other = || ir_named("a.ts", &format!("T{}", i - 1));
            match (i, takes) {
                (0, _) => ir_method("go", vec![], "void", none),
                (_, true) => ir_method("go", vec![("t", other(), none.clone())], "void", none),
                (_, false) => {
                    let gives = serde_json::json!({"returns": other()});
                    ir_method("go", vec![], "void", gives)
                }
            }
        };
        let mut items = Vec::new();
        for i in 0..12 {
            let mut step = ir_interface(&format!("T{i}"), 2 * i + 1, vec![]);
            step["methods"] = serde_json::json!([method(i)]);
            step["objects"] = serde_json::json!({
                "classes": [{"name": format!("C{i}"), "file": "a.ts"}], "changed": []});
            let held = ir_kind(if i == 0 { "bigint" } else { "number" });
            let held = vec![ir_class_field("n", held, None)];
            let mut class = ir_class(&format!("C{i}"), 2 * i + 2, held);
            class["methods"] = serde_json::json!([method(i)]);
            items.extend([step, class]);
        }
        let point = vec![ir_field("x", ir_kind("number"))];
        items.push(ir_interface("Point", 25, point));
        items.push(ir_function("norm", 26, ir_named("a.ts", "Point")));
        let s = generate(&ir_program("typescript", "a.ts", items), "demo");
        let first = "interface T0: 클래스 C0: 필드 n: bigint";
        let place = if takes {
            "매개변수 t"
        } else {
            "반환 타입"
        };
        let reasons = reasons(&s);
        assert_eq!(reasons["C0"], "필드 n: bigint");
        assert_eq!(reasons["T0"], first);
        assert_eq!(
            reasons["T1"],
            format!("interface T1: 메서드 go: {place}: {first}")
        );
        assert_eq!(
            reasons["T2"],
            format!("interface T2: 메서드 go: {place}: {}", reasons["T1"])
        );
        let header = &s.modules[0].header;
        assert!(header.contains("pub struct Point {"), "{:?}", s.notes);
        assert!(header.contains("pub struct C11 {"), "{:?}", s.notes);
        assert!(!header.contains("pub trait "));
        let norm = s.slots.iter().find(|slot| slot.ts_name == "norm").unwrap();
        assert_eq!(norm.signature.as_deref(), Some("pub fn norm(a: &Point)"));
    }
}

/// Issue #227: how often the declarations are made again without the
/// refused ones has a limit. Past it every type left is refused, so nothing
/// names a type that is nowhere; a program within it is as before.
#[test]
fn declarations_are_made_again_a_limited_number_of_times() {
    let program = ir_program(
        "typescript",
        "a.ts",
        vec![
            ir_interface(
                "Team",
                1,
                vec![
                    ir_field("players", ir_array(ir_named("a.ts", "Player"))),
                    ir_field("budget", ir_kind("bigint")),
                ],
            ),
            ir_interface("Player", 2, vec![ir_field("team", ir_or_null("Team"))]),
            ir_interface("Card", 3, vec![ir_field("n", ir_kind("number"))]),
        ],
    );
    for (rounds, card) in [
        (
            0,
            Some("거절한 타입을 빼고 다시 선언한 횟수가 너무 많습니다(0번까지)"),
        ),
        (1, None),
    ] {
        let modules = BTreeMap::from([("a.ts".to_string(), "a".to_string())]);
        let mut types = Types::new(&program, modules);
        types.declare_within(rounds);
        let reason = |name: &str| {
            let declared = &types.declared[&("a.ts".to_string(), name.to_string())];
            declared.result.clone().unwrap().err()
        };
        assert_eq!(reason("Team").as_deref(), Some("필드 budget: bigint"));
        assert_eq!(
            reason("Player").as_deref(),
            Some("필드 team: 필드 budget: bigint")
        );
        assert_eq!(reason("Card").as_deref(), card);
        let codes: Vec<String> = (types.decls.values().flatten())
            .map(|decl| decl.code(false))
            .collect();
        match card {
            Some(_) => assert_eq!(codes, Vec::<String>::new()),
            None => assert!(
                codes.len() == 1 && codes[0].contains("pub struct Card {"),
                "{codes:?}"
            ),
        }
    }
}

/// Issue #220: an unnamed type in a generic declaration is a struct or an
/// enum of its own, and one that uses a type parameter of the declaration
/// named a `T` that is nowhere (E0425). It declares the parameters its
/// fields use, those and no other (E0392), and every place that names it
/// hands them on: in a field, in another unnamed type, in the variant of a
/// union, in a function type, as the value of a dictionary, in an alias,
/// on a circle, and where the same type is met again. One that uses none
/// is as it was, one that only names the type `this` too.
#[test]
fn an_unnamed_type_declares_the_type_parameters_it_uses() {
    let param = |name: &str| serde_json::json!({"kind": "type_param", "name": name});
    let (string, number) = (|| ir_kind("string"), || ir_kind("number"));
    let object = ir_object;
    let or_null = |ty| ir_union(vec![ty, ir_kind("null")]);
    let record =
        |value| serde_json::json!({"kind": "record", "key": ir_kind("string"), "value": value});
    let variant = |kind: &str, mut fields: Vec<serde_json::Value>| {
        fields.insert(0, ir_field("kind", ir_literal(kind)));
        ir_object(fields)
    };
    let of = |name: &str, param_name: &str| ir_applied(name, vec![param(param_name)]);
    let generic = |params: &[&str], name: &str, line: usize, fields| {
        ir_generic(ir_interface(name, line, fields), params)
    };
    let event = |value| {
        serde_json::json!({"kind": "function", "params": [{"name": "e", "ty": value,
            "optional": false, "rest": false, "default": null, "pattern": null, "mutated": false}],
            "returns": object(vec![ir_field("ok", param("T"))])})
    };
    let spot = || object(vec![ir_field("at", param("T")), ir_field("n", number())]);
    let items = vec![
        // The issue's example, a type that holds itself.
        generic(
            &["T"],
            "Base",
            1,
            vec![
                ir_field("v", param("T")),
                ir_field("sub", object(vec![ir_field("t", or_null(of("Base", "T")))])),
            ],
        ),
        generic(
            &["T"],
            "Deep",
            2,
            vec![ir_field(
                "a",
                object(vec![
                    ir_field("s", string()),
                    ir_field("b", object(vec![ir_field("c", param("T"))])),
                ]),
            )],
        ),
        ir_generic(
            ir_alias(
                "Step",
                3,
                ir_union(vec![
                    variant("go", vec![ir_field("to", spot())]),
                    variant("stop", vec![ir_field("why", string())]),
                ]),
            ),
            &["T"],
        ),
        // An unnamed union: `value` is in every variant.
        generic(
            &["T"],
            "Cell",
            4,
            vec![ir_field(
                "state",
                ir_union(vec![
                    variant(
                        "full",
                        vec![ir_field("value", param("T")), ir_field("n", number())],
                    ),
                    variant(
                        "half",
                        vec![ir_field("value", param("T")), ir_field("n", number())],
                    ),
                ]),
            )],
        ),
        generic(&["T"], "Hook", 5, vec![ir_field("on", event(spot()))]),
        generic(
            &["T"],
            "Store",
            6,
            vec![
                ir_field("first", param("T")),
                ir_field("entries", record(spot())),
            ],
        ),
        // `W` before `K`, and no `V`.
        generic(
            &["K", "V", "W"],
            "Trio",
            7,
            vec![
                ir_field("v", param("V")),
                ir_field(
                    "pair",
                    object(vec![ir_field("w", param("W")), ir_field("k", param("K"))]),
                ),
            ],
        ),
        generic(
            &["T"],
            "Plain",
            8,
            vec![
                ir_field("v", param("T")),
                ir_field("at", object(vec![ir_field("line", number())])),
            ],
        ),
        ir_generic(ir_alias("Spots", 9, ir_array(spot())), &["T"]),
        // `aB` and `b` of `a` give one name to one shape: one struct, which
        // the second finds again.
        generic(
            &["T"],
            "Twice",
            10,
            vec![
                ir_field("aB", spot()),
                ir_field("a", object(vec![ir_field("b", spot())])),
            ],
        ),
        // `Chain` does not use its `T`, so neither does what hands it one.
        generic(&["T"], "Chain", 11, vec![ir_field("label", string())]),
        generic(
            &["T"],
            "Quiet",
            12,
            vec![
                ir_field("v", param("T")),
                ir_field("on", object(vec![ir_field("next", of("Chain", "T"))])),
            ],
        ),
        // The one use of the parameter is in the unnamed type (date-fns).
        ir_generic(
            ir_alias(
                "ParseResult",
                14,
                or_null(object(vec![
                    ir_field("value", param("TValue")),
                    ir_field("rest", string()),
                ])),
            ),
            &["TValue"],
        ),
        // A parameter with another name in Rust (issue #161).
        generic(
            &["String", "t"],
            "Renamed",
            15,
            vec![
                ir_field("t", param("t")),
                ir_field(
                    "sub",
                    object(vec![
                        ir_field("a", param("String")),
                        ir_field("s", string()),
                        ir_field("in", object(vec![ir_field("b", param("t"))])),
                    ]),
                ),
            ],
        ),
        // The type `this`, by the name of its type.
        ir_interface(
            "Owner",
            13,
            vec![ir_field(
                "opts",
                object(vec![ir_field("by", ir_array(param("Owner")))]),
            )],
        ),
        // An enum of string literals has no parameters: handing it one uses
        // none, and the unnamed union would be refused for it.
        ir_generic(
            ir_alias(
                "Mode",
                16,
                ir_union(vec![ir_literal("on"), ir_literal("off")]),
            ),
            &["T"],
        ),
        generic(
            &["T"],
            "Dial",
            17,
            vec![
                ir_field("v", param("T")),
                ir_field(
                    "at",
                    ir_union(vec![
                        variant("set", vec![ir_field("mode", of("Mode", "T"))]),
                        variant("free", vec![ir_field("n", number())]),
                    ]),
                ),
            ],
        ),
    ];
    let s = generate(&ir_program("typescript", "a.ts", items), "demo");
    let refused = |note: &&String| note.contains("쓰지 않는 타입 매개변수");
    assert_eq!(s.notes.iter().find(refused), None);
    let code = declarations(&s);
    let mut missing = vec![
        "pub struct BaseSub<T> {\n    pub t: Option<Box<Base<T>>>,\n}",
        "pub struct Base<T> {\n    pub v: T,\n    pub sub: Box<BaseSub<T>>,\n}",
        "pub struct DeepAb<T> {\n    pub c: T,\n}",
        "pub struct DeepA<T> {\n    pub s: String,\n    pub b: DeepAb<T>,\n}",
        "pub struct Deep<T> {\n    pub a: DeepA<T>,\n}",
        "pub struct StepGoTo<T> {\n    pub at: T,\n    pub n: f64,\n}",
        "pub enum Step<T> {",
        "        to: StepGoTo<T>,",
        "pub enum CellState<T> {",
        "impl<T> CellState<T> {",
        "    pub fn value(&self) -> T where T: Clone {",
        "    pub fn n(&self) -> f64 {",
        "pub struct Cell<T> {\n    pub state: CellState<T>,\n}",
        "    pub on: Rc<dyn Fn(&HookOnArg<T>) -> HookOnResult<T>>,",
        "pub struct StoreEntriesValue<T> {",
        "    pub entries: IndexMap<String, StoreEntriesValue<T>>,",
        "pub struct TrioPair<W, K> {\n    pub w: W,\n    pub k: K,\n}",
        "    pub pair: TrioPair<W, K>,",
        "pub struct PlainAt {\n    pub line: f64,\n}",
        "    pub at: PlainAt,",
        "pub type Spots<T> = Vec<SpotsItem<T>>;",
        "pub struct TwiceA<T> {\n    pub b: TwiceAb<T>,\n}",
        "pub struct QuietOn<T> {\n    pub next: Chain<T>,\n    #[serde(skip)]\n    pub unused_params: std::marker::PhantomData<T>,\n}",
        "pub struct ParseResult2<TValue> {\n    pub value: TValue,\n    pub rest: String,\n}",
        "pub type ParseResult<TValue> = Option<ParseResult2<TValue>>;",
        "pub struct RenamedSub<String2, T2> {\n    pub a: String2,\n    pub s: String,\n",
        "    pub r#in: RenamedSubIn<T2>,\n}",
        "    pub sub: RenamedSub<String2, T2>,",
        "pub struct OwnerOpts {\n    pub by: Vec<Owner>,\n}",
        "    pub opts: OwnerOpts,",
        "pub enum DialAt {",
        "        mode: Mode,",
        "    pub at: DialAt,",
    ];
    missing.retain(|expect| !code.contains(expect));
    assert!(missing.is_empty(), "{missing:#?}\n{code}");
    let (passed, report) = cargo_check(&s);
    assert!(passed, "{report}");
}

/// Issue #162: an unnamed type asks of a type parameter it uses as a key
/// what the declaration around it does, also where another type in it does
/// (named or not); of one it only holds it asks nothing. The union told
/// apart by a boolean declares its parameters like one with a string.
#[test]
fn an_unnamed_type_asks_what_its_keys_need() {
    let param = |name: &str| serde_json::json!({"kind": "type_param", "name": name});
    let number = || ir_kind("number");
    let map = |key: &str| serde_json::json!({"kind": "map", "key": param(key), "value": ir_kind("number")});
    let set = |key: &str| serde_json::json!({"kind": "set", "element": param(key)});
    let object = ir_object;
    let interface = |params: &[&str], name: &str, line: usize, field: &str, ty| {
        ir_generic(ir_interface(name, line, vec![ir_field(field, ty)]), params)
    };
    let mut boxed = ir_generic_class("Boxed", 1, &["T"], &[("held", param("T"))]);
    let result = ir_union(vec![
        object(vec![
            ir_field("ok", ir_value(true)),
            ir_field("value", param("T")),
        ]),
        object(vec![
            ir_field("ok", ir_value(false)),
            ir_field("why", ir_kind("string")),
        ]),
    ]);
    let mut get = ir_function("get", 1, number());
    get["params"] = serde_json::json!([]);
    get["returns"] = result;
    get.as_object_mut().unwrap().remove("item");
    boxed["methods"] = serde_json::json!([{"function": get, "is_static": false, "private": false,
        "mutates_this": false}]);
    let index = object(vec![ir_field("m", map("K")), ir_field("n", number())]);
    let items = vec![
        boxed,
        ir_generic_class("Index", 2, &["K"], &[("data", index)]),
        interface(
            &["K"],
            "Graph",
            3,
            "data",
            object(vec![ir_field("edges", map("K"))]),
        ),
        // The key is in the inner type; the outer one only holds `V`.
        interface(
            &["V", "K"],
            "Deep",
            4,
            "outer",
            object(vec![
                ir_field("rest", ir_array(param("V"))),
                ir_field("inner", object(vec![ir_field("seen", set("K"))])),
            ]),
        ),
        // Handed to a type that hashes it, by its own name.
        interface(
            &["A"],
            "Held",
            5,
            "one",
            object(vec![ir_field(
                "uses",
                ir_applied("Graph", vec![param("A")]),
            )]),
        ),
        interface(
            &["T"],
            "Answer",
            6,
            "last",
            ir_union(vec![
                object(vec![
                    ir_field("ok", ir_value(true)),
                    ir_field("seen", set("T")),
                ]),
                object(vec![ir_field("ok", ir_value(false))]),
            ]),
        ),
        interface(
            &["K"],
            "Rows",
            7,
            "data",
            object(vec![ir_field("rows", ir_array(param("K")))]),
        ),
    ];
    let s = generate(&ir_program("typescript", "a.ts", items), "demo");
    assert!(s.notes.is_empty(), "{:?}", s.notes);
    let code = declarations(&s);
    let mut missing = vec![
        "pub enum Get<T> {",
        "impl<T: serde::Serialize> serde::Serialize for Get<T> {",
        "pub struct IndexData<K: Eq + std::hash::Hash> {\n    pub m: IndexMap<K, f64>,\n    pub n: f64,\n}",
        "pub struct GraphData<K: Eq + std::hash::Hash> {\n    pub edges: IndexMap<K, f64>,\n}",
        "pub struct DeepOuterInner<K: Eq + std::hash::Hash> {\n    pub seen: IndexSet<K>,\n}",
        "pub struct DeepOuter<V, K: Eq + std::hash::Hash> {\n    pub rest: Vec<V>,\n    pub inner: DeepOuterInner<K>,\n}",
        "pub struct HeldOne<A: Eq + std::hash::Hash> {\n    pub uses: Graph<A>,\n}",
        "pub enum AnswerLast<T: Eq + std::hash::Hash> {",
        "impl<T: Eq + std::hash::Hash> AnswerLast<T> {",
        "impl<T: Eq + std::hash::Hash + serde::Serialize> serde::Serialize for AnswerLast<T> {",
        "pub struct RowsData<K> {\n    pub rows: Vec<K>,\n}",
        "pub struct Rows<K> {\n    pub data: RowsData<K>,\n}",
    ];
    missing.retain(|expect| !code.contains(expect));
    assert!(missing.is_empty(), "{missing:#?}\n{code}");
    let (passed, report) = cargo_check(&s);
    assert!(passed, "{report}");
}

/// Issue #162 next to #189: serde reads a tag that is a string only. A type
/// with a union in it that a boolean or a number tells apart derived
/// `Deserialize` without one to call for the union (E0277). It is not read
/// from JSON now, and each line that would says why; a type with one that a
/// string tells apart still is, and a type with a `Map` has no note.
#[test]
fn a_union_told_apart_by_a_boolean_or_a_number_is_not_read_from_json() {
    let string = || ir_kind("string");
    let union = |tag: &str, yes: serde_json::Value, no: serde_json::Value| {
        ir_union(vec![
            ir_object(vec![ir_field(tag, yes), ir_field("body", string())]),
            ir_object(vec![ir_field(tag, no), ir_field("reason", string())]),
        ])
    };
    let named = |name: &str| ir_named("a.ts", name);
    let map = serde_json::json!({"kind": "map", "key": string(), "value": string()});
    let items = vec![
        ir_alias("Reply", 1, union("ok", ir_value(true), ir_value(false))),
        ir_interface("Page", 2, vec![ir_field("last", ir_or_null("Reply"))]),
        ir_interface(
            "Log",
            3,
            vec![ir_field("code", union("status", ir_value(0), ir_value(1)))],
        ),
        ir_alias(
            "Event",
            4,
            union("kind", ir_literal("yes"), ir_literal("no")),
        ),
        ir_interface("Day", 5, vec![ir_field("events", ir_array(named("Event")))]),
        ir_interface("Held", 6, vec![ir_field("by", map)]),
    ];
    let reading = |types: Vec<serde_json::Value>| {
        let mut program = ir_program("typescript", "a.ts", items.clone());
        let reads = types.into_iter().enumerate();
        let reads =
            reads.map(|(i, ty)| serde_json::json!({"file": "a.ts", "line": 11 + i, "ty": ty}));
        program.json_reads = serde_json::from_value(reads.collect()).unwrap();
        generate(&program, "demo")
    };
    let note = |line: usize, ty: &str, tag: &str| {
        format!(
            "a.ts:{line}: JSON에서 읽는 타입 {ty}: 판별 필드 {tag}의 값이 문자열이 아닌 유니언이 있어 js::json_as로 만들 수 없음"
        )
    };

    let s = reading(vec![
        named("Reply"),
        ir_array(named("Page")),
        named("Log"),
        named("Day"),
        named("Held"),
    ]);
    assert_eq!(
        s.notes,
        [
            note(11, "Reply", "ok"),
            note(12, "Page[]", "ok"),
            note(13, "Log", "status")
        ]
    );
    assert_eq!(s.json_reads.whole.iter().collect::<Vec<_>>(), ["Day"]);
    let code = declarations(&s);
    let writes = "#[derive(Debug, Clone, PartialEq, serde::Serialize)]\n";
    let both = "#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]\n";
    for expect in [
        "#[derive(Debug, Clone, PartialEq)]\npub enum Reply {".to_string(),
        "#[derive(Debug, Clone, PartialEq)]\npub enum LogCode {".to_string(),
        format!("{writes}pub struct Page {{"),
        format!("{writes}pub struct Log {{"),
        format!("{both}#[serde(tag = \"kind\")]\npub enum Event {{"),
        format!("{both}pub struct Day {{"),
    ] {
        assert!(code.contains(&expect), "{expect}\n{code}");
    }
    let (passed, report) = cargo_check(&s);
    assert!(passed, "{report}");

    // With no other read, it is a program that reads none.
    let s = reading(vec![named("Reply")]);
    assert_eq!(s.notes, [note(11, "Reply", "ok")]);
    assert_eq!(s.json_reads, JsonReads::default());
    assert!(!declarations(&s).contains("Deserialize"));
}

/// Review of PR #291: what writes the JSON has a type parameter `S` and the
/// trait `SerializeMap`, which hid a union of either name in its own code.
#[test]
fn a_union_may_have_the_names_what_writes_its_json_uses() {
    let items = ["S", "SerializeMap"].iter().enumerate();
    let items = items.map(|(i, name)| {
        let member = |ok: bool, own: &str| {
            ir_object(vec![
                ir_field("ok", ir_value(ok)),
                ir_field(own, ir_kind("number")),
            ])
        };
        ir_alias(
            name,
            i + 1,
            ir_union(vec![member(true, "a"), member(false, "b")]),
        )
    });
    let s = generate(&ir_program("typescript", "a.ts", items.collect()), "demo");
    assert!(s.notes.is_empty(), "{:?}", s.notes);
    let code = declarations(&s);
    for expect in [
        "impl serde::Serialize for S {",
        "impl serde::Serialize for SerializeMap {",
    ] {
        assert!(code.contains(expect), "{expect}\n{code}");
    }
    let (passed, report) = cargo_check(&s);
    assert!(passed, "{report}");
}

/// Issue #150 on a long circle: `N0 { a: N1; b: bigint }`, `N1 { a: N2 }`
/// ... back to `N0`. All but the last name one that is still being read
/// or was written, and one more round refuses them all: not a round for
/// each. Every reason keeps the cause.
#[test]
fn a_long_circle_through_a_refused_declaration_is_refused_whole() {
    let n = 4000;
    let items = (0..n)
        .map(|i| {
            let next = ir_named("a.ts", &format!("N{}", (i + 1) % n));
            let mut fields = vec![ir_field("a", next)];
            if i == 0 {
                fields.push(ir_field("b", serde_json::json!({"kind": "bigint"})));
            }
            ir_interface(&format!("N{i}"), i + 1, fields)
        })
        .collect();
    let program = ir_program_unchecked("typescript", "a.ts", items);
    let s = generate(&program, "demo");
    assert_eq!(s.notes.len(), n);
    assert!(s.notes.iter().all(|note| note.ends_with("필드 b: bigint")));
    assert_eq!(declarations(&s), "");
}

/// Issue #151: the reason of a union with many members ended in its last
/// ones; what it was (a union) was cut off, as the text of an unknown type
/// was. The first members are shown, and how many more there are.
#[test]
fn a_long_reason_keeps_its_cause() {
    let note = |ty: serde_json::Value| {
        let long = ir_interface("Long", 1, vec![ir_field("f", ty)]);
        let s = generate(&ir_program("typescript", "a.ts", vec![long]), "demo");
        s.notes[0].clone()
    };
    let union = |literals: usize| {
        let mut types = vec![serde_json::json!({"kind": "number"})];
        types.extend((0..literals).map(|i| ir_literal(&format!("name{i:03}"))));
        serde_json::json!({"kind": "union", "types": types})
    };
    let shown: String = (0..20).map(|i| format!(" | \"name{i:03}\"")).collect();
    assert_eq!(
        note(union(20)),
        format!("a.ts: Long: 필드 f: 유니언 타입 number{shown}")
    );
    assert_eq!(
        note(union(250)),
        format!(
            "a.ts: Long: 필드 f: 유니언 타입 number{shown} | \"name020\" | \"name021\" | \"name022\" | \"name023\" 외 226개"
        )
    );
    let other = |text: &str| serde_json::json!({"kind": "other", "text": text});
    let text = "가".repeat(100);
    assert_eq!(
        note(other(&text)),
        format!("a.ts: Long: 필드 f: 알 수 없는 타입 `{text}`")
    );
    assert_eq!(
        note(other(&format!("a{text}{text}"))),
        format!(
            "a.ts: Long: 필드 f: 알 수 없는 타입 `a{}...`",
            "가".repeat(99)
        )
    );

    // Down a long way, where the middle is cut out of the reason.
    let mut items = vec![ir_interface("N0", 1, vec![ir_field("field", union(250))])];
    for i in 1..400 {
        let next = ir_named("a.ts", &format!("N{}", i - 1));
        items.push(ir_interface(
            &format!("N{i}"),
            i + 1,
            vec![ir_field("field", next)],
        ));
    }
    let s = generate(&ir_program_unchecked("typescript", "a.ts", items), "demo");
    let longest = s
        .notes
        .iter()
        .find(|n| n.starts_with("a.ts: N399: "))
        .unwrap();
    assert!(longest.len() < 2100, "{}", longest.len());
    assert!(
        longest.contains("필드 field: 유니언 타입 number | \"name000\"")
            && longest.ends_with("외 226개"),
        "{longest}"
    );
}

/// Review of PR #122: an unnamed type that holds itself (`children: ({ q }
/// & T)[]`) is refused where it meets itself, and what it had written and
/// named until then stayed, so what the rules said of a later declaration
/// changed with it in the program, in both ways. Since issue #150 nothing
/// stays: a later declaration gets the same header and the same reason
/// with `Ab` in the program, without it and with the way back cut.
#[test]
fn a_type_that_holds_itself_changes_no_other_declaration() {
    let number = || serde_json::json!({"kind": "number"});
    let bigint = || serde_json::json!({"kind": "bigint"});
    let named = |name: &str| ir_named("a.ts", name);
    // `{ k: AbCdEf }`, and `{ q: { k: AbCdEf } }`.
    let held = || ir_object(vec![ir_field("k", named("AbCdEf"))]);
    let q = || ir_object(vec![ir_field("q", held())]);
    // `interface AbCdEf { <each name>: { k: AbCdEf }; b: bigint }`: the
    // names are those the unnamed types below get, with and without a 2.
    let refused = {
        let names = ["itemQ", "itemP2Q", "itemPQ", "itemCdEfItemQ"];
        let mut fields: Vec<serde_json::Value> =
            names.iter().map(|name| ir_field(name, held())).collect();
        fields.push(ir_field("b", bigint()));
        ir_interface("AbCdEf", 1, fields)
    };
    // `interface Ab { cdEf: ({ p: { z: number }; q: { k: AbCdEf } } & <back>)[] }`
    let itself = |back: serde_json::Value| {
        let p = ir_object(vec![ir_field("z", number())]);
        let own = ir_object(vec![ir_field("p", p), ir_field("q", held())]);
        let element = serde_json::json!({"kind": "intersection", "types": [own, back]});
        let cd_ef = serde_json::json!({"kind": "array", "element": element});
        ir_interface("Ab", 2, vec![ir_field("cdEf", cd_ef)])
    };
    let later = |ty: serde_json::Value| ir_interface("AbCd", 3, vec![ir_field("efItemP", ty)]);
    let back = || ir_object(vec![ir_field("cdEf", bigint())]);
    let derive = "#[derive(Debug, Clone, PartialEq, serde::Serialize)]";
    let written = format!(
        "{derive}\npub struct AbCdEfItemP {{\n    pub w: f64,\n}}\n\n{derive}\npub struct AbCd {{\n    #[serde(rename = \"efItemP\")]\n    pub ef_item_p: AbCdEfItemP,\n}}"
    );
    let w = || ir_object(vec![ir_field("w", number())]);
    let of_later = "a.ts: AbCd: 필드 efItemP: 필드 q: 필드 k: 필드 b: bigint";
    for (ty, notes, declared) in [(q(), vec![of_later], String::new()), (w(), vec![], written)] {
        for (holder, reason) in [
            (None, None),
            (
                Some(itself(named("Ab"))),
                Some(
                    "a.ts: Ab: 필드 cdEf: 필드 cdEf: 자기 자신을 담는 이름 없는 객체 타입 AbCdEfItem",
                ),
            ),
            (
                Some(itself(back())),
                Some("a.ts: Ab: 필드 cdEf: 필드 cdEf: bigint"),
            ),
        ] {
            let mut items = vec![refused.clone()];
            items.extend(holder);
            items.push(later(ty.clone()));
            let s = generate(&ir_program("typescript", "a.ts", items), "demo");
            let mut expected: Vec<&str> = reason.into_iter().collect();
            expected.extend(&notes);
            expected.push("a.ts: AbCdEf: 필드 b: bigint");
            assert_eq!(s.notes, expected);
            assert_eq!(declarations(&s), declared, "{reason:?}");
        }
    }
}

/// Issue #149: a dictionary by an index signature is an alias, and one that
/// holds itself, alone or through another alias, is a struct around its type
/// (issue #154). A name that only starts the same is another type. The key
/// of a `Record` is a property name, a string, also when it is typed as a
/// number; a `Map` keeps the number.
#[test]
fn a_dictionary_that_holds_itself_is_a_struct() {
    let record = |key: &str, value: serde_json::Value| serde_json::json!({"kind": "record", "key": {"kind": key}, "value": value});
    let number = serde_json::json!({"kind": "number"});
    let map = serde_json::json!({"kind": "map", "key": number, "value": number});
    let program = ir_program(
        "typescript",
        "a.ts",
        vec![
            ir_alias("Tree", 1, record("string", ir_named("a.ts", "Tree"))),
            ir_alias("Tre", 2, record("string", ir_named("a.ts", "Trees"))),
            ir_alias("Trees", 3, record("number", number.clone())),
            ir_alias("Maps", 4, map),
            ir_alias("Dir", 5, record("string", ir_named("a.ts", "Entries"))),
            ir_alias("Entries", 6, ir_array(ir_named("a.ts", "Dir"))),
        ],
    );
    let s = generate(&program, "demo");
    assert_eq!(s.notes, Vec::<String>::new());
    let written: Vec<&str> = s.modules[0]
        .header
        .lines()
        .filter(|l| l.starts_with("pub type") || l.starts_with("pub struct"))
        .collect();
    assert_eq!(
        written,
        [
            "pub struct Tree(pub IndexMap<String, Tree>);",
            "pub type Trees = IndexMap<String, f64>;",
            "pub type Tre = IndexMap<String, Trees>;",
            "pub type Maps = IndexMap<js::NumKey, f64>;",
            "pub struct Entries(pub Vec<Dir>);",
            "pub struct Dir(pub IndexMap<String, Entries>);",
        ]
    );
}

/// Review of PR #167: the keys of `Record<1 | 2, T>` are property names, as
/// those of `Record<number, T>` are, also through aliases; a key that may be
/// something else is refused as before.
#[test]
fn numbers_are_property_names_as_record_keys() {
    let literal = |value: serde_json::Value| serde_json::json!({"kind": "literal", "value": value});
    let union =
        |types: Vec<serde_json::Value>| serde_json::json!({"kind": "union", "types": types});
    let record = |key: serde_json::Value| serde_json::json!({"kind": "record", "key": key, "value": {"kind": "boolean"}});
    let one = || literal(1.into());
    let two = || literal(2.into());
    let program = ir_program(
        "typescript",
        "a.ts",
        vec![
            ir_alias("Level", 1, union(vec![one(), two()])),
            ir_alias("Other", 2, ir_named("a.ts", "Level")),
            ir_alias("One", 3, record(one())),
            ir_alias("Both", 4, record(union(vec![one(), two()]))),
            ir_alias("Named", 5, record(ir_named("a.ts", "Other"))),
            ir_alias("Mixed", 6, record(union(vec![one(), literal("a".into())]))),
            ir_alias("Truth", 7, record(literal(true.into()))),
            // `Level` stands in it twice.
            ir_alias(
                "Mid",
                8,
                union(vec![ir_named("a.ts", "Level"), literal(3.into())]),
            ),
            ir_alias(
                "Twice",
                9,
                record(union(vec![
                    ir_named("a.ts", "Level"),
                    ir_named("a.ts", "Mid"),
                ])),
            ),
        ],
    );
    let s = generate(&program, "demo");
    let written: Vec<&str> = s.modules[0]
        .header
        .lines()
        .filter(|l| l.contains("IndexMap<"))
        .collect();
    assert_eq!(
        written,
        [
            "pub type One = IndexMap<String, bool>;",
            "pub type Both = IndexMap<String, bool>;",
            "pub type Named = IndexMap<String, bool>;",
            "pub type Truth = IndexMap<bool, bool>;",
            "pub type Twice = IndexMap<String, bool>;",
        ]
    );
    assert_eq!(
        s.notes,
        [
            // No type of its own, but a key.
            "a.ts: Mid: 타입 Mid: 유니언 타입 Level | 3",
            "a.ts: Mixed: 타입 Mixed: 유니언 타입 1 | \"a\"",
        ]
    );
}

/// Review of PR #167: `Color` and `color` are two names in TypeScript and
/// one in Rust. An imported value takes another name where the module, or
/// an import before it, has that one; a type does not bring it at all with
/// `import type`.
#[test]
fn an_imported_value_takes_another_name_where_its_own_is_taken() {
    let number = || serde_json::json!({"kind": "number"});
    let list = || serde_json::json!({"kind": "array", "element": {"kind": "number"}});
    let mutated = r#"{"mutated": true}"#;
    let name =
        |n: &str, alias: &str| serde_json::json!({"name": n, "alias": alias, "type_only": false});
    let import = |file: &str, names: Vec<serde_json::Value>| serde_json::json!({"from": format!("./{file}"), "file": file, "names": names});
    let module = |file: &str, imports: Vec<serde_json::Value>, items: Vec<serde_json::Value>| serde_json::json!({"file": file, "imports": imports, "items": items, "statements": []});
    let program = Program::from_json(
        &serde_json::json!({
            "schema_version": 2, "lang": "typescript", "frontend": "typescript 6.0.3",
            "unsupported": [],
            "modules": [
                module("a.ts", vec![], vec![
                    ir_const("Color", 1, list(), "{}"),
                    ir_alias("Color", 2, number()),
                    ir_const("Seen", 3, list(), mutated),
                    ir_const("free", 4, list(), "{}"),
                ]),
                module("b.ts", vec![], vec![ir_const("Free", 1, list(), "{}")]),
                module("c.ts", vec![
                    import("a.ts", vec![name("Color", "Color"), name("Seen", "Seen"), name("free", "free")]),
                    import("b.ts", vec![name("Free", "Free")]),
                ], vec![
                    ir_const("color", 1, list(), "{}"),
                    ir_const("color2", 2, list(), "{}"),
                    ir_const("seen", 3, list(), mutated),
                ]),
                module("d.ts", vec![
                    import("a.ts", vec![name("Color", "Color"), name("Seen", "Paint")]),
                ], vec![
                    // Nothing changes it: it has no `SEEN_STATE` (issue #223).
                    ir_const("SEEN", 1, number(), r#"{"literal": 1}"#),
                ]),
            ],
        })
        .to_string(),
    )
    .unwrap();
    let s = generate(&program, "demo");
    let uses = |file: &str| -> Vec<String> {
        let module = s.modules.iter().find(|m| m.ts_file == file).unwrap();
        let lines = module.header.lines().filter(|l| l.contains("::{"));
        lines.skip(1).map(str::to_string).collect()
    };
    assert_eq!(
        uses("c.ts"),
        [
            "use crate::a::{Color, SEEN_STATE as SEEN_STATE2, color as color3, free, seen as seen2};",
            "use crate::b::{free as free2};",
        ]
    );
    assert_eq!(
        uses("d.ts"),
        ["use crate::a::{Color, SEEN_STATE, color, seen as paint};"]
    );
    assert_eq!(
        s.notes,
        [
            "c.ts: a.ts에서 가져오는 Color: Rust 이름 color이(가) 이 모듈에 이미 있어 값은 color3로 가져옵니다",
            "c.ts: a.ts에서 가져오는 Seen: Rust 이름 seen이(가) 이 모듈에 이미 있어 값은 seen2로 가져옵니다",
            "c.ts: a.ts에서 가져오는 Seen: Rust 이름 SEEN_STATE이(가) 이 모듈에 이미 있어 값은 SEEN_STATE2로 가져옵니다",
            "c.ts: b.ts에서 가져오는 Free: Rust 이름 free이(가) 이 모듈에 이미 있어 값은 free2로 가져옵니다",
        ]
    );
}

/// Issue #156: the first value of an error's `name` is the field's, also of
/// a class it extends (`name = "NotFound"` became `"Error"`).
#[test]
fn error_classes_have_the_names_they_set() {
    let error = |name: &str, chain: &[&str], init: Option<&str>| {
        let mut class = ir_class(name, 1, vec![]);
        class["error_chain"] = chain.into();
        if let [_, parent, _, ..] = chain {
            class["extends"] = ir_named("e.ts", parent);
        }
        if let Some(init) = init {
            let mut field = ir_field("name", serde_json::json!({"kind": "string"}));
            field["is_static"] = false.into();
            field["private"] = false.into();
            field["initializer"] = init.into();
            class["fields"] = serde_json::json!([field]);
        }
        class
    };
    // What the constructor of a class gives `name`.
    let sets = |name: &str, chain: &[&str], source: &str| {
        let mut class = error(name, chain, None);
        class["sets_name"] = source.into();
        class
    };
    let program = ir_program(
        "typescript",
        "e.ts",
        vec![
            sets("Base", &["Base", "Error"], "constructor.name"),
            error("Child", &["Child", "Base", "Error"], None),
            error(
                "Grandchild",
                &["Grandchild", "Child", "Base", "Error"],
                None,
            ),
            sets("Fixed", &["Fixed", "Error"], "\"FixedError\""),
            error("Same", &["Same", "Fixed", "Error"], None),
            sets("Given", &["Given", "Error"], "name"),
            error("Named", &["Named", "Given", "Error"], None),
            error("Lost", &["Lost", "Error"], Some("\"Lost\"")),
            error("Gone", &["Gone", "Lost", "Error"], None),
            error("Late", &["Late", "Error"], Some("makeName()")),
            error("Plain", &["Plain", "Error"], None),
        ],
    );
    let s = generate(&program, "demo");
    let body = |owner: &str| {
        let id = format!("e::{owner}::new");
        let slot = s.slots.iter().find(|slot| slot.id == id).unwrap();
        slot.rule_body.clone()
    };
    let written = |owner: &str, name: &str| {
        Some(format!(
            "{{\n    {owner} {{\n        name: \"{name}\".to_string(),\n        message: message.to_string(),\n    }}\n}}"
        ))
    };
    // A field the class declares comes after `message`, as in JavaScript.
    assert_eq!(
        body("Lost").as_deref(),
        Some(
            "{\n    Lost {\n        message: message.to_string(),\n        name: \"Lost\".to_string(),\n    }\n}"
        )
    );
    // So does one it inherits (issue #388).
    assert_eq!(
        body("Gone").as_deref(),
        Some(
            "{\n    Gone {\n        message: message.to_string(),\n        name: \"Lost\".to_string(),\n    }\n}"
        )
    );
    assert_eq!(body("Plain"), written("Plain", "Error"));
    assert_eq!(body("Child"), written("Child", "Child"));
    assert_eq!(body("Grandchild"), written("Grandchild", "Grandchild"));
    assert_eq!(body("Same"), written("Same", "FixedError"));
    // Not a value the rules can write: the model does.
    assert_eq!(body("Late"), None);
    assert_eq!(body("Named"), None);
}

/// An error class as the frontends give it: `above` are the classes up to
/// the language's own (`Error`), the first of them in the file `file`.
fn ir_error(
    name: &str,
    line: usize,
    (file, above): (&str, &[&str]),
    fields: Vec<serde_json::Value>,
) -> serde_json::Value {
    let mut class = ir_class(name, line, fields);
    let chain: Vec<&str> = [name].into_iter().chain(above.iter().copied()).collect();
    class["error_chain"] = serde_json::json!(chain);
    class["extends"] = match above {
        [parent, _, ..] => ir_named(file, parent),
        _ => serde_json::Value::Null,
    };
    class
}

/// A field of a class with the value as written.
fn ir_class_field(name: &str, ty: serde_json::Value, init: Option<&str>) -> serde_json::Value {
    serde_json::json!({"name": name, "ty": ty, "optional": false, "readonly": false,
        "is_static": false, "private": false, "initializer": init})
}

/// `class` with a constructor of `params`, whose source is `source`.
fn with_constructor(
    mut class: serde_json::Value,
    params: &[(&str, serde_json::Value)],
    source: &str,
) -> serde_json::Value {
    let none = || serde_json::json!({});
    let params = params.iter().map(|(name, ty)| (*name, ty.clone(), none()));
    let method = ir_method("constructor", params.collect(), "void", none());
    class["constructor"] = method["function"].clone();
    class["constructor"]["snippet"]["source"] = source.into();
    class
}

/// The signature and the body the rules wrote of the constructor `id`.
fn constructor<'s>(s: &'s Skeleton, id: &str) -> (&'s str, Option<&'s str>) {
    let slot = s.slot(id).unwrap_or_else(|| panic!("no slot {id}"));
    (
        slot.signature.as_deref().unwrap(),
        slot.rule_body.as_deref(),
    )
}

/// Issue #388: of `class A extends Error { code = 1 }` and `class B extends
/// A {}` the struct `B` had no `code`, and `new B("x", 404)` of a class that
/// inherits its constructor had no place for the 404. The rules wrote the
/// constructor, so nothing said so. A class has the fields of the error
/// classes above it, and one without a constructor has theirs.
#[test]
fn an_error_class_has_the_fields_and_the_constructor_of_those_above_it() {
    let (text, number) = (|| ir_kind("string"), || ir_kind("number"));
    let error = |name: &str, line, above: &[&str], fields| {
        let file = if ["Http", "Named", "Kinded", "Placed"].contains(&above[0]) {
            "e.ts"
        } else {
            "a.ts"
        };
        ir_error(name, line, (file, above), fields)
    };
    let mut http = with_constructor(
        error(
            "Http",
            1,
            &["Error"],
            vec![
                ir_class_field("status", number(), None),
                ir_class_field("tags", ir_array(text()), Some("[]")),
            ],
        ),
        &[("message", text()), ("status", number())],
        "constructor(message: string, readonly status: number) {\n  super(message);\n  this.name = \"HttpError\";\n}",
    );
    http["sets_name"] = "\"HttpError\"".into();
    let mut named = with_constructor(
        error("Named", 2, &["Error"], vec![]),
        &[("limit", number())],
        "constructor(limit: number) {\n  super(`over ${limit}`);\n  this.name = this.constructor.name;\n  if (limit < 0) throw new Error(\"below 0\");\n}",
    );
    named["sets_name"] = "constructor.name".into();
    named["constructor"]["throws"] = true.into();
    let kinded = with_constructor(
        error(
            "Kinded",
            3,
            &["Error"],
            vec![ir_class_field("kind", text(), None)],
        ),
        &[("message", text())],
        "constructor(message: string) {\n  super(message);\n  this.kind = this.constructor.name;\n}",
    );
    let place = || ir_object(vec![ir_field("line", ir_kind("number"))]);
    let placed = with_constructor(
        error(
            "Placed",
            4,
            &["Error"],
            vec![ir_class_field("place", place(), None)],
        ),
        &[("message", text()), ("place", place())],
        "constructor(message: string, readonly place: { line: number }) { super(message); }",
    );
    let hidden = |name: &str, line, above: &[&str]| {
        let mut field = ir_class_field("seen", number(), Some("0"));
        field["private"] = true.into();
        let mut class = error(name, line, above, vec![field]);
        class["snippet"]["source"] = "class { #seen = 0 }".into();
        class
    };
    let items = vec![
        error(
            "A",
            1,
            &["Error"],
            vec![ir_class_field("code", number(), Some("1"))],
        ),
        error("B", 2, &["A", "Error"], vec![]),
        // Two classes up. `code` is one field, where `A` has it.
        error(
            "C",
            3,
            &["B", "A", "Error"],
            vec![
                ir_class_field("extra", text(), Some("\"x\"")),
                ir_class_field("code", number(), Some("2")),
            ],
        ),
        error("NotFound", 4, &["Http", "Error"], vec![]),
        error("Deep", 5, &["NotFound", "Http", "Error"], vec![]),
        // Its own values come after what the constructor does.
        error(
            "Forbidden",
            6,
            &["Http", "Error"],
            vec![
                ir_class_field("why", text(), Some("\"no entry\"")),
                ir_class_field("status", number(), Some("403")),
            ],
        ),
        error("Renamed", 7, &["Named", "Error"], vec![]),
        with_constructor(
            error("Gone", 8, &["A", "Error"], vec![]),
            &[("what", text())],
            "constructor(what: string) { super(what); }",
        ),
        // `declare code: number`, or a field that is `undefined` from then on.
        error(
            "Again",
            9,
            &["A", "Error"],
            vec![ir_class_field("code", number(), None)],
        ),
        error("Typed", 10, &["Kinded", "Error"], vec![]),
        error("Moved", 11, &["Placed", "Error"], vec![]),
        hidden("Hides", 12, &["Error"]),
        hidden("HidesToo", 13, &["Hides", "Error"]),
        // `declare message: string`: the constructor above takes no message.
        error(
            "Told",
            14,
            &["Named", "Error"],
            vec![ir_class_field("message", text(), None)],
        ),
    ];
    let program = Program::from_json(
        &serde_json::json!({
            "schema_version": 2, "lang": "typescript", "frontend": "typescript",
            "modules": [
                {"file": "a.ts", "statements": [], "items": items, "imports": []},
                {"file": "e.ts", "statements": [], "items": [http, named, kinded, placed],
                    "imports": []},
            ],
            "unsupported": []
        })
        .to_string(),
    )
    .unwrap();
    let s = generate(&program, "demo");
    let code = declarations(&s);
    let builtin = "    pub name: String,\n    pub message: String,\n";
    for (name, own) in [
        ("B", "    pub code: f64,\n"),
        ("C", "    pub code: f64,\n    pub extra: String,\n"),
        (
            "NotFound",
            "    pub status: f64,\n    pub tags: Vec<String>,\n",
        ),
        ("Gone", "    pub code: f64,\n"),
        ("Again", "    pub code: f64,\n"),
        ("Moved", "    pub place: MovedPlace,\n"),
        ("HidesToo", "    #[serde(skip)]\n    pub seen: f64,\n"),
    ] {
        let expect = format!("pub struct {name} {{\n{builtin}{own}}}");
        assert!(code.contains(&expect), "{expect}\n{code}");
    }
    let http = "pub fn new(message: &str, status: f64) -> Self";
    for (name, signature, body) in [
        (
            "B",
            "pub fn new(message: &str) -> Self",
            Some(
                "{\n    B {\n        name: \"Error\".to_string(),\n        message: message.to_string(),\n        code: 1.0,\n    }\n}",
            ),
        ),
        (
            "C",
            "pub fn new(message: &str) -> Self",
            Some(
                "{\n    C {\n        name: \"Error\".to_string(),\n        message: message.to_string(),\n        code: 2.0,\n        extra: \"x\".to_string(),\n    }\n}",
            ),
        ),
        (
            "NotFound",
            http,
            Some(
                "{\n    let base = crate::e::Http::new(message, status);\n    NotFound {\n        name: base.name,\n        message: base.message,\n        status: base.status,\n        tags: base.tags,\n    }\n}",
            ),
        ),
        (
            "Deep",
            http,
            Some(
                "{\n    let base = NotFound::new(message, status);\n    Deep {\n        name: base.name,\n        message: base.message,\n        status: base.status,\n        tags: base.tags,\n    }\n}",
            ),
        ),
        (
            "Forbidden",
            http,
            Some(
                "{\n    let base = crate::e::Http::new(message, status);\n    Forbidden {\n        name: base.name,\n        message: base.message,\n        status: 403.0,\n        tags: base.tags,\n        why: \"no entry\".to_string(),\n    }\n}",
            ),
        ),
        (
            "Renamed",
            "pub fn new(limit: f64) -> Result<Self, Exception>",
            Some(
                "{\n    let base = crate::e::Named::new(limit)?;\n    Ok(Renamed {\n        name: \"Renamed\".to_string(),\n        message: base.message,\n    })\n}",
            ),
        ),
        ("Gone", "pub fn new(what: &str) -> Self", None),
        ("Again", "pub fn new(message: &str) -> Self", None),
        // `kind` is the name of the class that is made, and a type without a
        // name is a struct of each module: the model writes these.
        ("Typed", "pub fn new(message: &str) -> Self", None),
        (
            "Moved",
            "pub fn new(message: &str, place: &ConstructorPlace) -> Self",
            None,
        ),
        (
            "Told",
            "pub fn new(limit: f64) -> Result<Self, Exception>",
            None,
        ),
    ] {
        let id = format!("a::{name}::new");
        assert_eq!(constructor(&s, &id), (signature, body), "{name}");
    }
    // What the model needs of the other file is in the request.
    let hints = |id: &str| s.slot(id).unwrap().hints.join("\n");
    assert!(
        hints("a::Typed::new").starts_with("`Typed` has the fields of the classes it extends"),
        "{}",
        hints("a::Typed::new")
    );
    assert_eq!(hints("a::NotFound::new"), "");
    assert_eq!(
        s.notes,
        [
            "a.ts: HidesToo: 상위 클래스의 필드를 struct에 넣지 못했습니다: seen(HidesToo에도 같은 이름이 있고 한쪽이 비공개임)"
        ]
    );
    let (passed, report) = cargo_check(&s);
    assert!(passed, "{report}");
}

/// Issue #388, Python: the same rules, but a field is there once `__init__`
/// has run, so a class whose own does not call the one above has only the
/// class attributes of those above it. The `__init__` made for a dataclass
/// takes the fields of the dataclasses above it too: the model writes it.
#[test]
fn a_python_exception_has_the_fields_its_init_gives_it() {
    let (text, int) = (|| ir_kind("string"), || ir_kind("int"));
    let error =
        |name: &str, line, above: &[&str], fields| ir_error(name, line, ("a.py", above), fields);
    let code = |init| ir_class_field("code", ir_kind("int"), init);
    let path = || ir_class_field("path", ir_kind("string"), None);
    let attribute = |name: &str, init: &str| {
        let mut field = ir_class_field(name, ir_kind("int"), Some(init));
        field["is_static"] = true.into();
        field
    };
    let dataclass = |mut class: serde_json::Value, field: &str| {
        class["decorators"] = serde_json::json!(["dataclass"]);
        let source = class["snippet"]["source"].as_str().unwrap().to_string();
        with_constructor(class, &[(field, ir_kind("int"))], &source)
    };
    // `message` is `str(exc)`, which is its own.
    let mut worded = error("Worded", 16, &["AppError", "Exception"], vec![]);
    worded["methods"] = serde_json::json!([ir_method(
        "__str__",
        vec![],
        "string",
        serde_json::json!({})
    )]);
    let items = vec![
        with_constructor(
            error("AppError", 1, &["Exception"], vec![code(None)]),
            &[("message", text()), ("code", int())],
            "def __init__(self, message: str, code: int) -> None:\n    super().__init__(message)\n    self.code: int = code",
        ),
        error("NotFound", 2, &["AppError", "Exception"], vec![]),
        worded,
        error("Reworded", 17, &["Worded", "AppError", "Exception"], vec![]),
        // `code = 5` of the class is not what `__init__` sets.
        error(
            "Fixed",
            3,
            &["AppError", "Exception"],
            vec![code(Some("5"))],
        ),
        with_constructor(
            error("Calls", 4, &["AppError", "Exception"], vec![path()]),
            &[("path", text())],
            "def __init__(self, path: str):\n    super().__init__(path, 404)\n    self.path = path",
        ),
        with_constructor(
            error("Leaves", 5, &["AppError", "Exception"], vec![path()]),
            &[("path", text())],
            "def __init__(self, path: str):\n    Exception.__init__(self, path)\n    self.path = path",
        ),
        error("Below", 6, &["Leaves", "AppError", "Exception"], vec![]),
        // An attribute of the class, which needs no `__init__`.
        error("Plain", 7, &["Exception"], vec![code(Some("1"))]),
        error("Other", 8, &["Plain", "Exception"], vec![code(Some("2"))]),
        with_constructor(
            error("Keeps", 9, &["Plain", "Exception"], vec![path()]),
            &[("path", text())],
            "def __init__(self, path: str):\n    self.path = path",
        ),
        error(
            "Hides",
            10,
            &["Plain", "Exception"],
            vec![attribute("code", "3")],
        ),
        // `self.status` is the one of the class that is made.
        with_constructor(
            error(
                "Status",
                11,
                &["Exception"],
                vec![
                    attribute("status", "500"),
                    ir_class_field("text", text(), None),
                ],
            ),
            &[("message", text())],
            "def __init__(self, message: str):\n    super().__init__(message)\n    self.text = f\"{self.status}: {message}\"",
        ),
        error(
            "Missing",
            12,
            &["Status", "Exception"],
            vec![attribute("status", "404")],
        ),
        dataclass(error("Data", 13, &["Exception"], vec![code(None)]), "code"),
        error("Same", 14, &["Data", "Exception"], vec![]),
        // `message: str = "own"`, which hides `str(exc)` of the class above.
        error(
            "Own",
            18,
            &["AppError", "Exception"],
            vec![ir_class_field("message", text(), Some("\"own\""))],
        ),
        dataclass(
            error(
                "More",
                15,
                &["Data", "Exception"],
                vec![ir_class_field("line", int(), None)],
            ),
            "line",
        ),
    ];
    let s = generate(&ir_program("python", "a.py", items), "demo");
    let code = declarations(&s);
    for (name, own) in [
        ("NotFound", "    pub code: i64,\n"),
        ("Calls", "    pub code: i64,\n    pub path: String,\n"),
        ("Leaves", "    pub path: String,\n"),
        ("Below", "    pub path: String,\n"),
        ("Keeps", "    pub code: i64,\n    pub path: String,\n"),
        ("Same", "    pub code: i64,\n"),
        ("More", "    pub code: i64,\n    pub line: i64,\n"),
    ] {
        let expect = format!("pub struct {name} {{\n    pub message: String,\n{own}}}");
        assert!(code.contains(&expect), "{expect}\n{code}");
    }
    let app = "pub fn new(message: &str, code: i64) -> Self";
    for (name, signature, body) in [
        (
            "NotFound",
            app,
            Some(
                "{\n    let base = AppError::new(message, code);\n    NotFound {\n        message: base.message,\n        code: base.code,\n    }\n}",
            ),
        ),
        ("Fixed", app, None),
        ("Own", app, None),
        ("Worded", app, None),
        ("Reworded", app, None),
        (
            "Below",
            "pub fn new(path: &str) -> Self",
            // `Leaves` gives the exception itself to `Exception.__init__`.
            None,
        ),
        (
            "Other",
            "pub fn new(message: &str) -> Self",
            Some(
                "{\n    Other {\n        message: message.to_string(),\n        code: 2,\n    }\n}",
            ),
        ),
        ("Hides", "pub fn new(message: &str) -> Self", None),
        ("Missing", "pub fn new(message: &str) -> Self", None),
        ("Same", "pub fn new(code: i64) -> Self", None),
    ] {
        let id = format!("a::{name}::new");
        assert_eq!(constructor(&s, &id), (signature, body), "{name}");
    }
    assert_eq!(
        s.notes,
        [
            "a.py: More의 생성자의 시그니처를 규칙으로 정하지 못해 모델이 함수 전체를 씁니다: dataclass More의 __init__은 상위 dataclass Data의 필드도 받음"
        ]
    );
    assert_eq!(s.slot("a::More::new").unwrap().signature, None);
    let (passed, report) = cargo_check(&s);
    assert!(passed, "{report}");
}

/// Issue #388: the core of a partial conversion may leave out the module of
/// the class above. What that one has is not known then: the notes say so,
/// and the model writes the constructor.
#[test]
fn an_error_class_whose_parent_is_not_there_says_what_it_is_without() {
    let class = ir_error("NotFound", 1, ("gone.ts", &["AppError", "Error"]), vec![]);
    let s = generate(
        &ir_program_unchecked("typescript", "a.ts", vec![class]),
        "demo",
    );
    assert!(
        declarations(&s)
            .contains("pub struct NotFound {\n    pub name: String,\n    pub message: String,\n}")
    );
    let slot = s.slot("a::NotFound::new").unwrap();
    assert_eq!((&slot.signature, &slot.rule_body), (&None, &None));
    assert_eq!(
        s.notes,
        [
            "a.ts: NotFound: 상위 클래스 AppError을(를) 찾지 못해 그 필드를 struct에 넣지 못했습니다",
            "a.ts: NotFound의 생성자의 시그니처를 규칙으로 정하지 못해 모델이 함수 전체를 씁니다: 상위 클래스 AppError을(를) 찾지 못함"
        ]
    );
}

/// Issue #388: a field of an error class whose type is not known
/// (`self.details = details or {}`) refused every class below, which had a
/// struct before they had its fields. They have one without that field, and
/// the notes and the request say so. The same when the type is refused only
/// later, and when a class of the program is what holds the exception.
#[test]
fn an_error_class_is_there_without_a_field_above_it_that_has_no_type() {
    let error =
        |name: &str, line, above: &[&str], fields| ir_error(name, line, ("a.py", above), fields);
    let list = |name: &str| ir_array(ir_named("a.py", name));
    let app = with_constructor(
        error(
            "AppError",
            1,
            &["Exception"],
            vec![
                ir_class_field("code", ir_kind("int"), None),
                ir_class_field("details", ir_kind("unknown"), None),
                ir_class_field("batch", ir_named("a.py", "Batch"), None),
            ],
        ),
        &[("message", ir_kind("string")), ("code", ir_kind("int"))],
        "def __init__(self, message: str, code: int):\n    super().__init__(message)\n    self.code = code\n    self.details = {}",
    );
    let items = vec![
        app,
        error("Late", 2, &["AppError", "Exception"], vec![]),
        with_constructor(
            error("Missing", 3, &["Late", "AppError", "Exception"], vec![]),
            &[("name", ir_kind("string"))],
            "def __init__(self, name: str):\n    super().__init__(name, 404)",
        ),
        ir_class(
            "Batch",
            4,
            vec![
                ir_class_field("errors", list("Late"), None),
                ir_class_field("raw", ir_kind("unknown"), None),
            ],
        ),
    ];
    let s = generate(&ir_program("python", "a.py", items), "demo");
    let code = declarations(&s);
    for name in ["Late", "Missing"] {
        let expect =
            format!("pub struct {name} {{\n    pub message: String,\n    pub code: i64,\n}}");
        assert!(code.contains(&expect), "{expect}\n{code}");
    }
    assert!(!code.contains("pub struct AppError"), "{code}");
    let app = "pub fn new(message: &str, code: i64) -> Self";
    assert_eq!(constructor(&s, "a::Late::new"), (app, None));
    let unknown = "타입 힌트도 실행 중 관찰한 타입도 없음";
    let of_batch = format!("필드 raw: {unknown}");
    let left_out = |name: &str| {
        format!(
            "a.py: {name}: 상위 클래스의 필드를 struct에 넣지 못했습니다: details({unknown}), batch({of_batch})"
        )
    };
    assert_eq!(
        s.notes,
        [
            format!("a.py: AppError: 필드 details: {unknown}"),
            format!("a.py: Batch: {of_batch}"),
            left_out("Late"),
            left_out("Missing"),
        ]
    );
    for name in ["Late", "Missing"] {
        let hints = s.slot(&format!("a::{name}::new")).unwrap().hints.join("\n");
        assert!(
            hints.ends_with("The struct has no place for `details`, `batch`."),
            "{hints}"
        );
    }
    let (passed, report) = cargo_check(&s);
    assert!(passed, "{report}");
}

/// Review of PR #393: 2,000 fields and 2,000 classes below them, a source of
/// 74 KB, gave 156 MB of Rust in 20 s. The inherited fields of a program
/// have a limit, and a class past it says what it is without. A name of the
/// source is cut in a reason that stands at every class below.
#[test]
fn the_fields_that_error_classes_inherit_have_a_limit() {
    let program = |classes: usize| {
        let long = "x".repeat(10_000);
        let fields = (0..300).map(|n| ir_class_field(&format!("f{n}"), ir_kind("int"), None));
        let mut items = vec![with_constructor(
            ir_error("App", 1, ("a.py", &["Exception"]), fields.collect()),
            &[(long.as_str(), ir_kind("unknown"))],
            "def __init__(self, x): ...",
        )];
        items.extend((0..classes).map(|n| {
            let above: &[&str] = &["App", "Exception"];
            ir_error(&format!("E{n}"), n + 2, ("a.py", above), vec![])
        }));
        generate(&ir_program_unchecked("python", "a.py", items), "demo")
    };
    let few = program(2);
    assert_eq!(few.modules[0].header.matches("pub f299: i64").count(), 3);
    assert!(few.notes.iter().all(|note| note.contains("시그니처")));
    let many = program(400);
    let header = &many.modules[0].header;
    assert!(header.len() < 2 * super::types::INHERITED_BYTES);
    let whole = header.matches("pub f299: i64").count();
    assert!((100..400).contains(&whole), "{whole}");
    let last = "a.py: E399: 상위 클래스의 필드를 struct에 넣지 못했습니다: f0(프로그램의 물려받은 필드가 너무 많음(4MiB까지)), ";
    let note = many.notes.iter().find(|note| note.starts_with(last));
    assert!(
        note.is_some_and(|note| note.ends_with(" 외 295개")),
        "{note:?}"
    );
    assert!(header.contains("pub struct E399 {\n    pub message: String,\n}"));
    let below = many.notes.iter().filter(|note| note.starts_with("a.py: E"));
    let longest = below.map(String::len).max();
    assert!(longest < Some(1_000), "{longest:?}");
}

/// Review of PR #393: the class between two others that has only a method
/// was left out of the request, and the constructor two classes up gives
/// `status` what that method returns. Every class above is shown, once for
/// all that extend it, and not again in the file that is shown whole.
#[test]
fn a_request_shows_the_classes_above_in_other_files_once() {
    let source = |mut class: serde_json::Value, source: &str| {
        class["snippet"]["source"] = source.into();
        class
    };
    let error =
        |name: &str, line, file: &str, above: &[&str]| ir_error(name, line, (file, above), vec![]);
    let base = "class AppError extends Error {\n  status: number;\n  constructor(message: string) {\n    super(message);\n    this.status = this.statusCode();\n  }\n  statusCode() { return 500; }\n}";
    let http = "class NotFoundError extends AppError {\n  override statusCode() { return 404; }\n}";
    let user = "class UserNotFound extends NotFoundError {}\n";
    let mut app = with_constructor(
        source(error("AppError", 1, "base.ts", &["Error"]), base),
        &[("message", ir_kind("string"))],
        "constructor(message: string) {\n    super(message);\n    this.status = this.statusCode();\n  }",
    );
    app["fields"] = serde_json::json!([ir_class_field("status", ir_kind("number"), None)]);
    let above: &[&str] = &["NotFoundError", "AppError", "Error"];
    let below = |name: &str, line| source(error(name, line, "http.ts", above), user);
    let program = Program::from_json(
        &serde_json::json!({
            "schema_version": 2, "lang": "typescript", "frontend": "typescript",
            "modules": [
                {"file": "base.ts", "statements": [], "imports": [], "items": [app]},
                {"file": "http.ts", "statements": [], "imports": [],
                    "items": [source(error("NotFoundError", 1, "base.ts", &["AppError", "Error"]), http)]},
                {"file": "main.ts", "statements": [], "imports": [], "items": [
                    below("UserNotFound", 1), below("PageNotFound", 2),
                    source(error("Own", 3, "main.ts", &["UserNotFound", "NotFoundError", "AppError", "Error"]), "class Own")]},
            ],
            "unsupported": []
        })
        .to_string(),
    )
    .unwrap();
    let s = generate(&program, "demo");
    let main: BTreeMap<String, String> = [("main.ts".to_string(), user.to_string())].into();
    let prompt = |ids: &[&str], sources: &BTreeMap<String, String>| {
        let slots: Vec<&Slot> = ids.iter().map(|id| s.slot(id).unwrap()).collect();
        crate::fill::prompt::fill(&s, &Filled::default(), "main_ts", sources, &slots, &[])
    };
    let new = |name: &str| format!("main_ts::{name}::new");
    let (user_new, page_new, own_new) = (new("UserNotFound"), new("PageNotFound"), new("Own"));
    let all = prompt(&[&user_new, &page_new, &own_new], &main);
    let shown = format!(
        "The classes that classes of these functions extend:\n\nTypeScript `http.ts`:\n\n```ts\n{http}\n```\n\nTypeScript `base.ts`:\n\n```ts\n{base}\n```\n\n"
    );
    assert!(all.contains(&shown), "{all}");
    for text in [http, base, user.trim_end()] {
        assert_eq!(all.matches(text).count(), 1, "{text}\n{all}");
    }
    // One constructor asked for again still has them, and without the file
    // the class in it is shown too.
    assert!(prompt(&[&own_new], &main).contains(&shown));
    let alone = prompt(&[&own_new], &BTreeMap::new());
    assert!(
        alone.contains("extend:\n\nTypeScript `main.ts`:\n\n```ts\nclass UserNotFound"),
        "{alone}"
    );
}

/// Issue #226: `Exception` has a variant for each error class and no type
/// parameters of its own, so `class Failure<T> extends Error` stood in
/// `src/thrown.rs` without its argument (E0107) and the whole crate failed.
/// It is refused with the reason, and so is a class that extends it, which
/// has its fields. A plain error class and a generic class that is no error
/// stay as they were.
#[test]
fn an_error_class_with_type_parameters_is_refused_with_the_reason() {
    let value = || {
        serde_json::json!({"name": "value", "ty": {"kind": "type_param", "name": "T"},
            "optional": false, "readonly": false, "is_static": false, "private": false,
            "initializer": null})
    };
    let error = |name: &str, line: usize, above: &[&str], fields| {
        let mut class = ir_class(name, line, fields);
        let chain: Vec<&str> = [name].into_iter().chain(above.iter().copied()).collect();
        class["error_chain"] = serde_json::json!(chain);
        class["extends"] = match above {
            ["Failure", ..] => ir_applied("Failure", vec![ir_kind("number")]),
            [parent, _, ..] => ir_named("a.ts", parent),
            _ => serde_json::json!({"kind": "error"}),
        };
        class
    };
    let items = vec![
        ir_generic(error("Failure", 1, &["Error"], vec![value()]), &["T"]),
        error("Sub", 2, &["Failure", "Error"], vec![]),
        error("Deep", 3, &["Sub", "Failure", "Error"], vec![]),
        error("Plain", 4, &["Error"], vec![]),
        ir_generic(ir_class("Holder", 5, vec![value()]), &["T"]),
        ir_function(
            "describe",
            6,
            ir_applied("Failure", vec![ir_kind("string")]),
        ),
    ];
    let s = generate(&ir_program("typescript", "a.ts", items), "demo");
    let refused = "타입 매개변수가 있는 오류 클래스는 지원하지 않습니다";
    for note in [
        format!("a.ts: Failure: 클래스 Failure: {refused}"),
        format!("a.ts: Sub: 클래스 Sub: 상위 클래스 Failure: {refused}"),
        format!("a.ts: Deep: 클래스 Deep: 상위 클래스 Failure: {refused}"),
        format!(
            "a.ts: describe의 시그니처를 규칙으로 정하지 못해 모델이 함수 전체를 씁니다: 매개변수 a: 클래스 Failure: {refused}"
        ),
    ] {
        assert!(s.notes.contains(&note), "{note}\n{:?}", s.notes);
    }
    assert_eq!(s.notes.len(), 4, "{:?}", s.notes);
    let files = s.render_alone().files;
    let thrown = &files["src/thrown.rs"];
    assert!(
        thrown
            .contains("pub enum Exception {\n    Plain(crate::a::Plain),\n    /// A runtime error"),
        "{thrown}"
    );
    let code = &files["src/a.rs"];
    for expect in [
        "pub struct Plain {\n    pub name: String,\n    pub message: String,\n}",
        "pub struct Holder<T> {\n    pub value: T,\n}",
    ] {
        assert!(code.contains(expect), "{expect}\n{code}");
    }
    for gone in ["Failure", "Sub", "Deep"] {
        assert!(
            !code.contains(gone) && !thrown.contains(gone),
            "{gone}\n{code}"
        );
    }
    let (passed, report) = cargo_check(&s);
    assert!(passed, "{report}");
}

/// Issue #156: the method written in the source keeps `set_size`, and a
/// class brings its static fields along where it is imported.
#[test]
fn accessors_and_static_fields_are_written() {
    let number = || serde_json::json!({"kind": "number"});
    let text = || serde_json::json!({"kind": "string"});
    let mutated = r#"{"mutated": true}"#;
    let method = |name: &str, accessor: &str, is_static: bool, params: &[&str]| {
        let params: Vec<serde_json::Value> = params
            .iter()
            .map(|p| {
                serde_json::json!({"name": p, "ty": number(), "optional": false, "rest": false,
                    "default": null, "pattern": null, "mutated": false})
            })
            .collect();
        let mut m = serde_json::json!({
            "function": {"name": name, "exported": false, "type_params": [], "params": params,
                "returns": if params.is_empty() { number() } else { serde_json::json!({"kind": "void"}) },
                "generator": false, "is_async": false, "arrow": false, "throws": false,
                "snippet": ir_snippet(2)},
            "is_static": is_static, "private": false, "mutates_this": accessor == "set",
        });
        if !accessor.is_empty() {
            m["accessor"] = accessor.into();
        }
        m
    };
    let class = |name: &str, more: serde_json::Value| {
        let mut class = ir_class(name, 1, vec![]);
        for (key, value) in more.as_object().unwrap() {
            class[key] = value.clone();
        }
        class
    };
    let import = |name: &str, alias: &str, type_only: bool| {
        serde_json::json!([{"from": "./a.ts", "file": "a.ts",
            "names": [{"name": name, "alias": alias, "type_only": type_only}]}])
    };
    let module = |file: &str, imports: serde_json::Value, items: Vec<serde_json::Value>| serde_json::json!({"file": file, "imports": imports, "items": items, "statements": []});
    let mut hidden = ir_const("Tray.#own", 4, text(), mutated);
    hidden["exported"] = false.into();
    let program = Program::from_json(
        &serde_json::json!({
            "schema_version": 2, "lang": "typescript", "frontend": "typescript 6.0.3",
            "unsupported": [],
            "modules": [
                module("a.ts", serde_json::json!([]), vec![
                    class("Tray", serde_json::json!({"methods": [
                        method("size", "set", false, &["v"]),
                        method("size", "get", false, &[]),
                        method("setSize", "", false, &["v"]),
                        method("count", "get", true, &[]),
                    ]})),
                    ir_const("Tray.next", 2, number(), mutated),
                    ir_const("Tray.LIMIT", 3, number(), r#"{"literal": 10}"#),
                    hidden,
                    class("Trays", serde_json::json!({})),
                    ir_const("Trays.all", 6, text(), "{}"),
                ]),
                module("b.ts", import("Tray", "Crate", false), vec![]),
                module("c.ts", import("Tray", "Tray", true), vec![]),
            ],
        })
        .to_string(),
    )
    .unwrap();
    let s = generate(&program, "demo");
    let signatures: Vec<(&str, &str)> = s
        .slots
        .iter()
        .filter(|slot| slot.kind == SlotKind::Method)
        .map(|slot| (slot.ts_name.as_str(), slot.signature.as_deref().unwrap()))
        .collect();
    assert_eq!(
        signatures,
        [
            ("Tray.size (setter)", "pub fn set_size2(&mut self, v: f64)"),
            ("Tray.size (getter)", "pub fn size(&self) -> f64"),
            ("Tray.setSize", "pub fn set_size(&self, v: f64)"),
            ("Tray.count (getter)", "pub fn count() -> f64"),
        ]
    );
    assert_eq!(
        s.notes,
        ["a.ts: Tray.size의 setter: 메서드 set_size이(가) 이미 있어 set_size2으로 씁니다"]
    );
    let header = |file: &str| -> &str {
        let module = s.modules.iter().find(|m| m.ts_file == file).unwrap();
        &module.header
    };
    let a = header("a.ts");
    assert!(
        a.contains("/// TypeScript `Tray.LIMIT`.\npub const TRAY_LIMIT: f64 = 10.0;"),
        "{a}"
    );
    assert!(
        a.contains("pub static TRAY_NEXT_STATE: std::cell::RefCell<f64>"),
        "{a}"
    );
    let uses = |file: &str| -> Vec<String> {
        let lines = header(file).lines().filter(|l| l.contains("crate::a"));
        lines.map(str::to_string).collect()
    };
    assert_eq!(
        uses("b.ts"),
        ["use crate::a::{TRAY_LIMIT, TRAY_NEXT_STATE, Tray as Crate, tray_next};"]
    );
    assert_eq!(uses("c.ts"), ["use crate::a::{Tray};"]);
}

/// A method or function of the intermediate representation: `params` as
/// (name, type, more), `more` replacing what it names.
fn ir_method(
    name: &str,
    params: Vec<(&str, serde_json::Value, serde_json::Value)>,
    returns: &str,
    more: serde_json::Value,
) -> serde_json::Value {
    let params = params.into_iter().map(|(name, ty, more)| {
        let mut p = serde_json::json!({"name": name, "ty": ty, "optional": false, "rest": false,
            "default": null, "pattern": null, "mutated": false});
        p.as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        p
    });
    let params: Vec<serde_json::Value> = params.collect();
    let mut m = serde_json::json!({
        "function": {"name": name, "exported": false, "type_params": [], "params": params,
            "returns": ir_kind(returns), "generator": false, "is_async": false, "arrow": false,
            "throws": more["throws"] == true, "snippet": ir_snippet(2)},
        "is_static": false, "private": false, "mutates_this": more["mutates_this"] == true,
    });
    if !more["returns"].is_null() {
        m["function"]["returns"] = more["returns"].clone();
    }
    for key in ["accessor", "returns_this"] {
        if !more[key].is_null() {
            m[key] = more[key].clone();
        }
    }
    m
}

/// Issue #157: the class's own method stays as it is, and its `impl` of
/// the trait makes up for the parameters it leaves out, the value nobody
/// asks for and the error it cannot throw. What cannot be made up for
/// refuses the interface, and with it what names it.
#[test]
fn a_class_does_what_the_trait_asks_or_the_interface_is_refused() {
    let none = || serde_json::json!({});
    let kind = |k: &str| ir_kind(k);
    let row = || ir_array(ir_kind("string"));
    let optional = || serde_json::json!({"optional": true});
    let mutated = || serde_json::json!({"mutated": true});
    let throws = || serde_json::json!({"throws": true});
    // (the interface's method, the class's, the body or the reason)
    let cases = [
        (
            ir_method(
                "go",
                vec![("a", kind("string"), none()), ("b", kind("number"), none())],
                "void",
                none(),
            ),
            ir_method("go", vec![("x", kind("string"), none())], "void", none()),
            Ok("fn go(&self, a: &str, b: f64) {\n        Job::go(self, a)\n    }"),
        ),
        (
            ir_method("go", vec![], "void", none()),
            ir_method(
                "go",
                vec![("x", kind("string"), optional())],
                "number",
                none(),
            ),
            Ok("fn go(&self) {\n        Job::go(self, None);\n    }"),
        ),
        (
            ir_method(
                "go",
                vec![("a", kind("string"), none())],
                "number",
                throws(),
            ),
            ir_method(
                "go",
                vec![("a", kind("string"), optional())],
                "number",
                none(),
            ),
            Ok(
                "fn go(&self, a: &str) -> Result<f64, Exception> {\n        Ok(Job::go(self, Some(a)))\n    }",
            ),
        ),
        (
            ir_method("go", vec![("a", row(), mutated())], "void", throws()),
            ir_method("go", vec![("a", row(), none())], "string", throws()),
            Ok(
                "fn go(&self, a: &mut Vec<String>) -> Result<(), Exception> {\n        Job::go(self, a).map(|_| ())\n    }",
            ),
        ),
        (
            ir_method(
                "new",
                vec![],
                "number",
                serde_json::json!({"mutates_this": true}),
            ),
            ir_method("new", vec![], "number", none()),
            Ok("fn new(&mut self) -> f64 {\n        Job::new2(self)\n    }"),
        ),
        (
            ir_method("go", vec![("a", kind("string"), none())], "void", none()),
            ir_method("go", vec![("a", kind("number"), none())], "void", none()),
            Err(
                "클래스 Job: 메서드 go: 매개변수 a: 클래스의 타입 f64이(가) interface의 &str과(와) 다름",
            ),
        ),
        (
            ir_method("go", vec![], "void", none()),
            ir_method("go", vec![("a", kind("number"), none())], "void", none()),
            Err("클래스 Job: 메서드 go: interface에 없는 매개변수 a"),
        ),
        (
            ir_method("go", vec![], "number", none()),
            ir_method("go", vec![], "string", none()),
            Err(
                "클래스 Job: 메서드 go: 클래스의 반환 타입 String이(가) interface의 f64과(와) 다름",
            ),
        ),
        (
            // `go(): this` gives the class's object, `&mut Job` in Rust.
            ir_method(
                "go",
                vec![],
                "void",
                serde_json::json!({"mutates_this": true, "returns": ir_named("a.ts", "Step")}),
            ),
            ir_method(
                "go",
                vec![],
                "void",
                serde_json::json!({"mutates_this": true, "returns_this": true, "returns": ir_named("a.ts", "Job")}),
            ),
            Err("클래스 Job: 메서드 go: 객체의 일부를 돌려주는 메서드"),
        ),
        (
            ir_method("go", vec![("a", kind("unknown"), none())], "void", none()),
            ir_method("go", vec![("a", kind("unknown"), none())], "void", none()),
            Err("메서드 go: 타입이 unknown/any인 매개변수"),
        ),
        (
            ir_method("go", vec![("a", kind("bigint"), none())], "void", none()),
            ir_method("go", vec![], "void", none()),
            Err("메서드 go: 매개변수 a: bigint"),
        ),
    ];
    for (asked, own, expected) in cases {
        let mut step = ir_interface("Step", 1, vec![]);
        step["methods"] = serde_json::json!([asked]);
        step["objects"] = serde_json::json!({
            "classes": [{"name": "Job", "file": "a.ts"}], "changed": []});
        let mut job = ir_class("Job", 2, vec![]);
        job["methods"] = serde_json::json!([own]);
        let holder = ir_interface("Plan", 3, vec![ir_field("step", ir_named("a.ts", "Step"))]);
        let s = generate(
            &ir_program("typescript", "a.ts", vec![step, job, holder]),
            "demo",
        );
        let header = &s.modules[0].header;
        match expected {
            Ok(body) => {
                assert!(header.contains(body), "{body}\n{header}");
                assert!(header.contains("impl Step for Job {"), "{header}");
                assert_eq!(s.notes, Vec::<String>::new());
            }
            Err(reason) => {
                let reasons = reasons(&s);
                assert_eq!(reasons["Step"], format!("interface Step: {reason}"));
                assert_eq!(
                    reasons["Plan"],
                    format!("필드 step: interface Step: {reason}")
                );
                assert!(
                    !header.contains("Step") && !header.contains("Plan"),
                    "{header}"
                );
                assert!(
                    header.contains("pub struct Job"),
                    "the class stays: {header}"
                );
            }
        }
    }
}

/// Issue #157: a `RefCell` borrowed for a whole call stops the program at
/// the next borrow, so an interface that would need that is refused. Where
/// nothing changes the objects there is no `RefCell`.
#[test]
fn a_shared_object_is_not_borrowed_while_other_code_runs() {
    for mutates in [true, false] {
        let method = ir_method(
            "go",
            vec![],
            "void",
            serde_json::json!({"mutates_this": mutates}),
        );
        let mut step = ir_interface("Step", 1, vec![]);
        step["methods"] = serde_json::json!([method]);
        step["objects"] = serde_json::json!({
            "classes": [{"name": "Job", "file": "a.ts"}], "changed": [], "lent": "a.ts:9"});
        let mut job = ir_class("Job", 2, vec![]);
        job["methods"] = serde_json::json!([method]);
        let used = ir_function("run", 3, ir_named("a.ts", "Step"));
        let s = generate(
            &ir_program("typescript", "a.ts", vec![step, job, used]),
            "demo",
        );
        let signature = s.slots.last().unwrap().signature.as_deref();
        if mutates {
            assert_eq!(signature, None);
            assert_eq!(
                reasons(&s)["Step"],
                "interface Step: 다른 이름도 가진 객체를 부르는 동안 내내 빌려주는 자리가 있음(a.ts:9)"
            );
        } else {
            assert_eq!(signature, Some("pub fn run(a: &dyn Step)"));
            assert_eq!(s.notes, Vec::<String>::new());
        }
    }
}

/// Issues #157 and #189: no JSON text gives an object of a trait. Its
/// methods are not among its fields, which alone would pass.
#[test]
fn json_does_not_give_an_object_of_a_trait() {
    for is_trait in [true, false] {
        let mut step = ir_interface("Step", 1, vec![]);
        let mut job = ir_class("Job", 2, vec![]);
        if is_trait {
            let method = ir_method("go", vec![], "void", serde_json::json!({}));
            step["methods"] = serde_json::json!([method]);
            step["objects"] = serde_json::json!({
                "classes": [{"name": "Job", "file": "a.ts"}], "changed": []});
            job["methods"] = serde_json::json!([method]);
        } else {
            step["fields"] = serde_json::json!([ir_field("id", ir_kind("number"))]);
        }
        let plan = ir_interface("Plan", 3, vec![ir_field("step", ir_named("a.ts", "Step"))]);
        let row = ir_interface("Row", 4, vec![ir_field("id", ir_kind("number"))]);
        let mut program = ir_program("typescript", "a.ts", vec![step, job, plan, row]);
        program.json_reads = ["Step", "Plan", "Row"]
            .map(|name| crate::ir::JsonRead {
                file: "a.ts".to_string(),
                line: 9,
                ty: serde_json::from_value(ir_named("a.ts", name)).unwrap(),
                keys_unseen: false,
            })
            .to_vec();
        let s = generate(&program, "demo");
        let header = &s.modules[0].header;
        let read: Vec<&str> = s.json_reads.whole.iter().map(String::as_str).collect();
        if is_trait {
            assert_eq!(read, ["Row"]);
            assert!(header.contains("impl Step for Job {"), "{header}");
        } else {
            assert_eq!(read, ["Plan", "Row", "Step"]);
        }
        assert_eq!(
            header.matches("serde::Deserialize").count(),
            read.len(),
            "{header}"
        );
    }
}

/// Issue #157: a property of the interface is the class's field, given by
/// value when nothing can be changed in it, to change when the program
/// does; or a getter that only reads.
#[test]
fn a_property_of_a_trait_is_a_field_or_a_getter() {
    let field = |name: &str, ty: serde_json::Value| {
        let mut field = ir_field(name, ty);
        field["is_static"] = false.into();
        field["private"] = false.into();
        field["initializer"] = serde_json::Value::Null;
        field
    };
    let list = || ir_array(ir_kind("string"));
    let getter = |returns: &str, more: &str| {
        let mut more: serde_json::Value = serde_json::from_str(more).unwrap();
        more["accessor"] = "get".into();
        ir_method("v", vec![], returns, more)
    };
    let next = || ir_or_null("Job");
    // (the property, the changed ones, the class's fields and methods, the
    // code or the reason)
    type Members = Vec<serde_json::Value>;
    type Case<'a> = (
        serde_json::Value,
        &'a [&'a str],
        (Members, Members),
        Result<&'a str, &'a str>,
    );
    let cases: Vec<Case> = vec![
        (
            ir_kind("number"),
            &[],
            (vec![field("v", ir_kind("number"))], vec![]),
            Ok("impl Step for Job {\n    fn v(&self) -> f64 {\n        self.v\n    }\n}"),
        ),
        (
            ir_or_null_kind("string"),
            &[],
            (
                vec![
                    field("w", ir_kind("number")),
                    field("v", ir_or_null_kind("string")),
                ],
                vec![],
            ),
            Ok("    fn v(&self) -> Option<String> {\n        self.v.clone()\n    }\n}"),
        ),
        (
            list(),
            &["v"],
            (vec![field("v", list())], vec![]),
            Ok(
                "    fn v(&self) -> &Vec<String> {\n        &self.v\n    }\n    fn v_mut(&mut self) -> &mut Vec<String> {\n        &mut self.v\n    }\n}",
            ),
        ),
        (
            ir_kind("string"),
            &[],
            (vec![], vec![getter("string", "{}")]),
            Ok("    fn v(&self) -> String {\n        Job::v(self)\n    }\n}"),
        ),
        (
            ir_kind("string"),
            &[],
            (vec![], vec![getter("string", r#"{"throws": true}"#)]),
            Err("값을 바꾸거나 던지거나 객체를 주는 getter"),
        ),
        (
            ir_kind("string"),
            &["v"],
            (vec![], vec![getter("string", "{}")]),
            Err("값을 바꾸거나 던지거나 객체를 주는 getter"),
        ),
        (
            ir_kind("string"),
            &[],
            (vec![field("v", ir_kind("number"))], vec![]),
            Err("클래스의 타입 f64이(가) interface의 String과(와) 다름"),
        ),
        (
            next(),
            &[],
            (vec![field("v", next())], vec![]),
            Err("클래스 자신에 닿는 타입"),
        ),
        (
            ir_kind("string"),
            &[],
            (vec![], vec![]),
            Err("클래스에 없음"),
        ),
    ];
    for (ty, changed, (fields, methods), expected) in cases {
        let mut step = ir_interface("Step", 1, vec![ir_field("v", ty)]);
        step["objects"] = serde_json::json!({
            "classes": [{"name": "Job", "file": "a.ts"}], "changed": changed});
        let mut job = ir_class("Job", 2, fields);
        job["methods"] = methods.into();
        let used = ir_function("run", 3, ir_named("a.ts", "Step"));
        let s = generate(
            &ir_program("typescript", "a.ts", vec![step, job, used]),
            "demo",
        );
        let header = &s.modules[0].header;
        match expected {
            Ok(code) => {
                assert!(header.contains(code), "{code}\n{header}");
                let value = if changed.is_empty() {
                    "`Rc<dyn Step>`, made with `Rc::new(object)`"
                } else {
                    "`Rc<std::cell::RefCell<dyn Step>>`"
                };
                assert!(header.contains(value), "{value}\n{header}");
                assert_eq!(
                    header.contains("Compute its arguments in a `let` before"),
                    !changed.is_empty(),
                    "{header}"
                );
                assert_eq!(
                    s.slots.last().unwrap().signature.as_deref(),
                    Some("pub fn run(a: &dyn Step)")
                );
            }
            Err(reason) => {
                let expected = format!("interface Step: 클래스 Job: 필드 v: {reason}");
                assert!(
                    s.notes.iter().any(|n| n.ends_with(&expected)),
                    "{expected}\n{:?}",
                    s.notes
                );
                assert!(!header.contains("trait Step"), "{header}");
                assert_eq!(s.slots.last().unwrap().signature, None);
            }
        }
    }
}

/// `kind` or `null`.
fn ir_or_null_kind(kind: &str) -> serde_json::Value {
    ir_union(vec![ir_kind(kind), ir_kind("null")])
}

/// Review of PR #122: an alias that names itself, straight or through
/// other aliases (Python: `A: TypeAlias = "A"`), has no type at its end.
/// The rules followed it until the stack ran out; now each alias on the
/// way says so, and so does what uses one.
#[test]
fn an_alias_that_names_itself_stops_with_the_reason() {
    let own = ir_program(
        "python",
        "a.py",
        vec![
            ir_alias("A", 1, ir_named("a.py", "A")),
            ir_function("f", 2, ir_named("a.py", "A")),
        ],
    );
    let s = generate(&own, "demo");
    assert_eq!(
        s.notes,
        [
            "a.py: A: 타입 A: 자기 자신을 가리키는 별칭 A",
            "a.py: f의 시그니처를 규칙으로 정하지 못해 모델이 함수 전체를 씁니다: 매개변수 a: 타입 A: 자기 자신을 가리키는 별칭 A",
        ]
    );

    // A circle of two, and a third alias that leads into it.
    let pair = ir_program(
        "python",
        "a.py",
        vec![
            ir_alias("A", 1, ir_named("a.py", "B")),
            ir_alias("B", 2, ir_named("a.py", "A")),
            ir_alias("C", 3, ir_named("a.py", "A")),
        ],
    );
    let s = generate(&pair, "demo");
    assert_eq!(
        s.notes,
        [
            "a.py: A: 타입 A: 자기 자신을 가리키는 별칭 B",
            "a.py: B: 타입 B: 자기 자신을 가리키는 별칭 B",
            "a.py: C: 타입 C: 자기 자신을 가리키는 별칭 B",
        ]
    );

    // Through intersections: each alias is the other and a field more.
    let and_field = |name: &str, field: &str| {
        let more = ir_object(vec![ir_field(field, serde_json::json!({"kind": "number"}))]);
        serde_json::json!({"kind": "intersection", "types": [ir_named("a.ts", name), more]})
    };
    let crossed = ir_program(
        "typescript",
        "a.ts",
        vec![
            ir_alias("A", 1, and_field("B", "x")),
            ir_alias("B", 2, and_field("A", "y")),
            ir_interface("Uses", 3, vec![ir_field("u", and_field("A", "z"))]),
        ],
    );
    let s = generate(&crossed, "demo");
    assert_eq!(
        s.notes,
        [
            "a.ts: A: 타입 A: 자기 자신을 가리키는 별칭 B",
            "a.ts: B: 타입 B: 자기 자신을 가리키는 별칭 A",
            "a.ts: Uses: 필드 u: 자기 자신을 가리키는 별칭 A",
        ]
    );
}

/// The aliases next to the ones above that do end, with what the rules
/// wrote for them before issue #91 (this test passes on that code): an
/// alias of an alias of an object type, and an intersection that reaches
/// the same alias twice.
#[test]
fn aliases_of_aliases_are_the_type_at_their_end() {
    let number = || serde_json::json!({"kind": "number"});
    let derive = "#[derive(Debug, Clone, PartialEq, serde::Serialize)]";
    let and_field = |name: &str, field: &str| {
        let more = ir_object(vec![ir_field(field, number())]);
        serde_json::json!({"kind": "intersection", "types": [ir_named("a.ts", name), more]})
    };
    let program = ir_program(
        "typescript",
        "a.ts",
        vec![
            ir_alias("A", 1, ir_named("a.ts", "B")),
            ir_alias("B", 2, ir_named("a.ts", "C")),
            ir_alias(
                "C",
                3,
                ir_object(vec![ir_field("v", number()), ir_field("w", number())]),
            ),
            ir_alias("Left", 4, and_field("A", "v")),
            ir_alias("Right", 5, and_field("B", "r")),
            ir_alias(
                "Both",
                6,
                serde_json::json!({"kind": "intersection", "types": [ir_named("a.ts", "Left"), ir_named("a.ts", "Right")]}),
            ),
        ],
    );
    let s = generate(&program, "demo");
    assert_eq!(s.notes, [] as [&str; 0]);
    let object = |name: &str, fields: &[&str]| {
        let fields: String = fields
            .iter()
            .map(|f| format!("    pub {f}: f64,\n"))
            .collect();
        format!("{derive}\npub struct {name} {{\n{fields}}}")
    };
    // A field of a later part takes the place of an earlier one of its
    // name, at the end (`Left`); a part reached twice is read twice.
    assert_eq!(
        declarations(&s),
        [
            object("A", &["v", "w"]),
            object("B", &["v", "w"]),
            object("C", &["v", "w"]),
            object("Left", &["w", "v"]),
            object("Right", &["v", "w", "r"]),
            object("Both", &["v", "w", "r"]),
        ]
        .join("\n\n")
    );
}

/// A chain of `n` types in a Python file: `n - 1` aliases, each of the
/// next (`A0` is `A1`), and a class at its end; and a function that
/// takes `A0`.
fn alias_chain(n: usize) -> Program {
    let mut items: Vec<serde_json::Value> = (0..n - 1)
        .map(|i| {
            let next = ir_named("a.py", &format!("A{}", i + 1));
            ir_alias(&format!("A{i}"), i + 1, next)
        })
        .collect();
    items.push(serde_json::json!({
        "item": "class", "name": format!("A{}", n - 1), "exported": true,
        "type_params": [], "extends": null, "error_chain": [],
        "fields": [{"name": "v", "ty": {"kind": "int"}, "optional": false,
            "readonly": false, "is_static": false, "private": false,
            "initializer": null}],
        "constructor": null, "methods": [], "snippet": ir_snippet(n)
    }));
    items.push(ir_function("f", n + 1, ir_named("a.py", "A0")));
    ir_program_unchecked("python", "a.py", items)
}

/// A chain of aliases, each of the next and the last of a class, is read
/// from each alias to its end once. The rules followed the rest of the
/// chain again for every alias on it, by a function calling itself per
/// alias: 2000, 4000 and 8000 aliases took 1.1, 4.1 and 17 s through
/// the program (twice the aliases, four times as long), 16000 ran out of
/// stack, and before issue #91 so did 1000.
///
/// In time: a chain of 2000 takes less than 5 times as long as 16 chains
/// of 125 ([`part_and_whole`]). Measured: 1.3 times (0.02 s and 0.03 s),
/// and 17 to 20 times on the rules that followed the rest again (0.05 s
/// and 0.9 to 1.2 s), so the limit is more than 3 times away from both.
/// The sizes are what those rules could follow on this thread's 2 MiB:
/// 4000 ran out of it.
/// And off the stack: 32000 aliases on the same thread.
#[test]
fn a_long_chain_of_aliases_is_followed_once() {
    let followed = |n: usize, s: &Skeleton| {
        assert!(s.notes.is_empty(), "{n}: {}", s.notes[0]);
        let header = &s.modules[0].header;
        assert_eq!(header.matches("pub type A").count(), n - 1, "{n}");
        let last = format!("pub type A{} = A{};", n - 2, n - 1);
        assert!(header.contains(&last), "{n}");
    };
    let part = alias_chain(125);
    assert_eq!(read_back(&part), part);
    let ((part_took, small), (whole_took, large)) =
        part_and_whole(&part, 16, &alias_chain(2000), 9);
    followed(125, &small);
    followed(2000, &large);
    let times = format!("alias chain: 16 times 125 {part_took:.4}s, 2000 {whole_took:.4}s");
    eprintln!("{times}");
    assert!(whole_took < 5.0 * part_took, "{times}");
    followed(32_000, &generate(&alias_chain(32_000), "demo"));
}

/// What a declaration does before and after it needs another one keeps
/// its place (issue #91 changed how the rules wait, not the order; the
/// crate outline in the prompts is these declarations in this order).
/// `First` names its anonymous `own` type, then needs `Far` (another
/// file) and `Later`, then names `tail`: `FirstOwn` is printed before
/// `Later` and `FirstTail` after it. `Later` is declared while `First` is
/// open, so it takes `First` for an ordinary struct; its function field
/// leaves both without `Debug`. The three hold each other by value, each
/// in a `Box` (issue #154). `Bad` stops at its `bigint` field before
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
         #[derive(Clone)]\npub struct Later {\n    pub back: Box<First>,\n    pub f: Rc<dyn Fn() -> f64>,\n\
         #[derive(Debug, Clone, PartialEq, serde::Serialize)]\npub struct FirstTail {\n    pub q: String,\n\
         #[derive(Clone)]\npub struct First {\n    pub own: FirstOwn,\n    pub far: Box<crate::b::Far>,\n    pub later: Box<Later>,\n    pub tail: FirstTail,\n\
         #[derive(Debug, Clone, PartialEq, serde::Serialize)]\npub struct Mid {\n    pub v: f64,\n\
         #[derive(Debug, Clone, PartialEq, serde::Serialize)]\npub struct Unused {\n    pub v: f64,",
        "{}",
        header("a")
    );
    assert_eq!(
        types(&header("b")),
        "#[derive(Clone)]\npub struct Far {\n    pub back: Box<crate::a::Later>,",
        "{}",
        header("b")
    );
    assert_eq!(
        s.notes,
        [
            "a.ts: Bad: 필드 k: bigint",
            "a.ts: Later: 자기 자신을 담는 타입이라 Box(값을 힙에 따로 두는 Rust 타입)에 담은 필드: Later.back, First.far, First.later, Far.back",
            types::OWNED_NOTE,
        ]
    );
}

/// Review of PR #122 (second round): the way back is cut where the type
/// meets itself again, not at the field that leads there. Between the
/// two the rules may write a type out: `interface T { wrap: (o: { depth:
/// number }) => T & { i: number } }` reads the argument of `wrap` for `T`
/// and again inside the unnamed result, before the result meets itself
/// in its own `wrap`, so the reason names that result and not `T`. (The
/// rules before the issue followed `T` until the stack ran out.) `T` is
/// refused in each of the three programs, so none of the structs written
/// on the way stays (issue #150).
#[test]
fn the_way_back_is_cut_where_a_type_meets_itself_again() {
    let number = || serde_json::json!({"kind": "number"});
    let bigint = || serde_json::json!({"kind": "bigint"});
    let object = |name: &str, ty: serde_json::Value| ir_object(vec![ir_field(name, ty)]);
    // `(o: { depth: number }) => returns`
    let wrap = |returns: serde_json::Value| {
        serde_json::json!({"kind": "function", "returns": returns, "params": [{
            "name": "o", "ty": object("depth", number()), "optional": false, "rest": false,
            "default": null, "pattern": null, "mutated": false}]})
    };
    let and_i = |ty: serde_json::Value| {
        let i = object("i", number());
        serde_json::json!({"kind": "intersection", "types": [ty, i]})
    };
    let of = |field: serde_json::Value| {
        let t = ir_interface("T", 1, vec![ir_field("wrap", field)]);
        generate(&ir_program("typescript", "a.ts", vec![t]), "demo")
    };
    let itself = of(wrap(and_i(ir_named("a.ts", "T"))));
    let at_the_place = of(wrap(and_i(object("wrap", wrap(bigint())))));
    let at_the_field = of(wrap(and_i(object("wrap", bigint()))));

    assert_eq!(
        itself.notes,
        ["a.ts: T: 필드 wrap: 필드 wrap: 자기 자신을 담는 이름 없는 객체 타입 TWrapResult"]
    );
    assert_eq!(
        at_the_place.notes,
        ["a.ts: T: 필드 wrap: 필드 wrap: bigint"]
    );
    assert_eq!(at_the_field.notes, at_the_place.notes);
    for s in [&itself, &at_the_place, &at_the_field] {
        assert_eq!(declarations(s), "");
    }
}

/// A chain of `n` interfaces in a TypeScript file, each holding the next
/// in its field `field` and the last a `bigint`, which the rules do not
/// move: every one is refused, with the way to that `bigint` as its
/// reason.
fn refused_chain(n: usize, field: &str) -> Vec<serde_json::Value> {
    let mut items: Vec<serde_json::Value> = (0..n - 1)
        .map(|i| {
            let next = ir_named("a.ts", &format!("E{}", i + 1));
            ir_interface(&format!("E{i}"), i + 1, vec![ir_field(field, next)])
        })
        .collect();
    let bigint = serde_json::json!({"kind": "bigint"});
    let last = vec![ir_field("v", bigint)];
    items.push(ir_interface(&format!("E{}", n - 1), n, last));
    items
}

/// The reasons in the notes of `s` (`a.ts: E7: reason`), by the name of
/// what was refused.
fn reasons(s: &Skeleton) -> BTreeMap<String, String> {
    s.notes
        .iter()
        .map(|note| {
            let rest = note.strip_prefix("a.ts: ").expect("a note of a.ts");
            let (name, reason) = rest.split_once(": ").expect("a name and a reason");
            (name.to_string(), reason.to_string())
        })
        .collect()
}

/// Why a type is refused names every step of the way to what the rules do
/// not move: a field, or an alias, in front of the reason of the type it
/// holds. Short ways are written whole, word for word as before long ones
/// lost their middle ([`the_reason_of_a_long_way_leaves_out_its_middle`]):
/// this test passes on the code before that too.
#[test]
fn the_reason_of_a_short_way_names_every_step() {
    let chain = ir_program("typescript", "a.ts", refused_chain(3, "f"));
    assert_eq!(
        generate(&chain, "demo").notes,
        [
            "a.ts: E0: 필드 f: 필드 f: 필드 v: bigint",
            "a.ts: E1: 필드 f: 필드 v: bigint",
            "a.ts: E2: 필드 v: bigint",
        ]
    );
    // Aliases, each of the next, and a field that holds the first.
    let held = vec![ir_field("held", ir_named("a.ts", "A0"))];
    let aliases = ir_program(
        "typescript",
        "a.ts",
        vec![
            ir_alias("A0", 1, ir_named("a.ts", "A1")),
            ir_alias("A1", 2, ir_named("a.ts", "A2")),
            ir_alias("A2", 3, serde_json::json!({"kind": "bigint"})),
            ir_interface("Holds", 4, held),
        ],
    );
    assert_eq!(
        generate(&aliases, "demo").notes,
        [
            "a.ts: A0: 타입 A0: 타입 A1: 타입 A2: bigint",
            "a.ts: A1: 타입 A1: 타입 A2: bigint",
            "a.ts: A2: 타입 A2: bigint",
            "a.ts: Holds: 필드 held: 타입 A0: 타입 A1: 타입 A2: bigint",
        ]
    );
}

/// Review of PR #122 (security): every type on a chain of refused types
/// keeps its own reason, and each was the reason of the next with a step
/// in front, whole, so the reasons of a chain of n took the square of n
/// in memory and on the screen: 637 MB for 8000 interfaces through
/// `suggest` and none left for 16000 (before issue #91 such a chain ran
/// out of stack at a thousand). Now a step and a reason of more than
/// 2000 bytes together leave out the middle: the step (its first 100
/// characters), `...` and the last 500 bytes of the reason, from where a
/// character starts. No reason is longer than a step and 2000 bytes.
#[test]
fn the_reason_of_a_long_way_leaves_out_its_middle() {
    let n = 2000;
    let named = |name: &str| ir_named("a.ts", name);
    let a = |count: usize| "a".repeat(count);
    let step = "필드 f: ";
    let end = "필드 v: bigint";
    // `E1801` is 198 fields above the `bigint`: 1996 bytes, the longest
    // reason of this chain that is written whole.
    let (last, long) = (format!("E{}", n - 1), format!("E{}", n - 199));
    let mut items = refused_chain(n, "f");
    // A step and a reason of 2000 bytes together (`필드 ` is 7 bytes,
    // the reason of the last interface 16) and of 2001; a step of 100
    // characters and one of 101, in front of the long reason.
    let limits = [
        ("Whole", a(1977), &last),
        ("Cut", a(1978), &last),
        ("Head100", a(97), &long),
        ("Head101", a(98), &long),
    ];
    for (at, (name, field, holds)) in limits.into_iter().enumerate() {
        let field = vec![ir_field(&field, named(holds))];
        items.push(ir_interface(name, n + 1 + at, field));
    }
    let s = generate(&ir_program("typescript", "a.ts", items), "demo");
    let found = reasons(&s);
    assert_eq!(found.len(), n + 4);
    let longest = found
        .iter()
        .max_by_key(|(_, reason)| reason.len())
        .expect("a reason");
    assert_eq!((longest.0.as_str(), longest.1.len()), ("Whole", 2002));

    // `k` fields above the `bigint`: whole up to 198 of them (1996
    // bytes); then the field, `...` and the last 500 bytes of the reason
    // below, which begin in the middle of a step; and 149 fields further
    // up (1994 bytes) the same again.
    let tail = format!(" f: {}{end}", step.repeat(48));
    let way = |k: usize| match k.checked_sub(199) {
        None => format!("{}{end}", step.repeat(k)),
        Some(more) => format!("{}필드 f: ... {tail}", step.repeat(more % 149)),
    };
    assert_eq!(
        [198, 199, 347, 348].map(|k| way(k).len()),
        [1996, 514, 1994, 514]
    );
    for i in 0..n {
        assert_eq!(found[&format!("E{i}")], way(n - 1 - i), "E{i}");
    }
    assert_eq!(found["Whole"], format!("필드 {}: {end}", a(1977)));
    assert_eq!(found["Cut"], format!("필드 {}: ... {end}", a(97)));
    assert_eq!(found["Head100"], format!("필드 {}: ... {tail}", a(97)));
    assert_eq!(found["Head101"], found["Head100"]);

    // Where the last 500 bytes would begin inside a character they begin
    // after it: `가` is three bytes, and 166 fields above the `bigint`
    // the 500th byte from the end is its second.
    let wide = ir_program("typescript", "a.ts", refused_chain(167, "가"));
    let found = reasons(&generate(&wide, "demo"));
    let step = "필드 가: ";
    assert_eq!(found["E1"], format!("{}{end}", step.repeat(165)));
    assert_eq!(found["E1"].len(), 1996);
    assert_eq!(
        found["E0"],
        format!("필드 가: ... : {}{end}", step.repeat(40))
    );

    // Aliases, each of the next and the last of a `bigint`: a step per
    // alias. `A1858` is the last one written whole (1994 bytes), and the
    // 500 bytes kept of it begin inside the name `A1964`.
    let mut items: Vec<serde_json::Value> = (0..n - 1)
        .map(|i| ir_alias(&format!("A{i}"), i + 1, named(&format!("A{}", i + 1))))
        .collect();
    let bigint = serde_json::json!({"kind": "bigint"});
    items.push(ir_alias(&format!("A{}", n - 1), n, bigint));
    let s = generate(&ir_program("typescript", "a.ts", items), "demo");
    let found = reasons(&s);
    assert_eq!(found.len(), n);
    for (name, reason) in &found {
        assert!(reason.len() <= 2002, "{name}: {} bytes", reason.len());
        assert!(reason.starts_with(&format!("타입 {name}: ")), "{name}");
        assert!(reason.ends_with("타입 A1999: bigint"), "{name}");
    }
    let steps =
        |from: usize| -> String { (from..n - 1).map(|i| format!("타입 A{i}: ")).collect() };
    assert_eq!(found["A1858"], format!("{}타입 A1999: bigint", steps(1858)));
    assert_eq!(found["A1858"].len(), 1994);
    assert_eq!(
        found["A1857"],
        format!("타입 A1857: ... 64: {}타입 A1999: bigint", steps(1965))
    );
}

/// `items` and `statements` (their lines) as `main.ts`, next to a module
/// that imports `names` from it.
fn ir_main(items: Vec<serde_json::Value>, statements: &[usize], names: &[&str]) -> Program {
    let names: Vec<_> = names
        .iter()
        .map(|n| serde_json::json!({"name": n, "alias": n, "type_only": false}))
        .collect();
    let statements: Vec<_> = statements.iter().map(|line| ir_snippet(*line)).collect();
    let value = serde_json::json!({
        "schema_version": 2, "lang": "typescript", "frontend": "typescript 6.0.3",
        "unsupported": [],
        "modules": [
            {"file": "main.ts", "imports": [], "statements": statements, "items": items,
             "file_modes": [{"call": "mkdirSync", "line": 4, "options": null, "mode": null, "bound": 511}]},
            {"file": "use.ts", "statements": [], "items": [],
             "imports": [{"from": "./main.ts", "file": "main.ts", "names": names}]},
        ],
    });
    Program::from_json(&value.to_string()).unwrap()
}

/// What `main` runs, without the runtime's own lines.
fn main_steps(main: &str) -> Vec<&str> {
    main.lines()
        .filter(|l| l.starts_with("    main_ts::"))
        .map(str::trim)
        .collect()
}

/// Issue #155: `main` runs the top-level statements and the constants
/// computed at their place in source order, a slot for each run of
/// statements between two such constants.
#[test]
fn main_runs_statements_and_the_constants_between_them_in_source_order() {
    let string = || serde_json::json!({"kind": "string"});
    let odd = || serde_json::json!({"kind": "other", "text": "Odd"});
    let in_order = r#"{"in_order": true}"#;
    let both = r#"{"in_order": true, "mutated": true}"#;
    let pair = r#"{"in_order": true, "pattern": ["left", "right"]}"#;
    let items = vec![
        ir_const("early", 1, string(), in_order),
        ir_const("match", 2, string(), in_order),
        ir_const("lazy", 2, string(), "{}"),
        ir_const("cache", 5, string(), both),
        ir_const("odd", 6, odd(), in_order),
        ir_const("left", 9, string(), pair),
        ir_const("right", 9, string(), pair),
        ir_const("late", 11, string(), in_order),
    ];
    let program = ir_main(items, &[3, 4, 8, 10], &["early", "cache", "odd", "right"]);
    let s = generate(&program, "app");
    let steps = [
        "main_ts::early();",
        "main_ts::r#match();",
        "main_ts::module_init();",
        "main_ts::CACHE_STATE.with(|_| ());",
        "main_ts::ODD_STATE.with(|_| ());",
        "main_ts::module_init_2();",
        "main_ts::left();",
        "main_ts::module_init_3();",
        "main_ts::late();",
    ];
    let alone = s.render_alone();
    assert_eq!(main_steps(&alone.files["src/main.rs"]), steps);
    // The state of a constant whose type the model writes is not there
    // before the model's function is.
    let unwritten = s.render(&Filled::default());
    let without: Vec<&str> = steps
        .into_iter()
        .filter(|l| !l.contains("ODD_STATE"))
        .collect();
    assert_eq!(main_steps(&unwritten.files["src/main.rs"]), without);
    // Each run holds its own statements, and only the one with the folder
    // may make one.
    let runs: Vec<(&str, &str, bool)> = s
        .slots
        .iter()
        .filter(|slot| slot.kind == SlotKind::ModuleInit)
        .map(|slot| (slot.id.as_str(), slot.ts_name.as_str(), slot.writes_files))
        .collect();
    assert_eq!(
        runs,
        [
            (
                "main_ts::module_init",
                "(top-level statements, lines 3-4)",
                true
            ),
            (
                "main_ts::module_init_2",
                "(top-level statements, lines 8-8)",
                false
            ),
            (
                "main_ts::module_init_3",
                "(top-level statements, lines 10-10)",
                false
            ),
        ]
    );
    let header = &s
        .modules
        .iter()
        .find(|m| m.name == "main_ts")
        .unwrap()
        .header;
    for expect in [
        "static EARLY_CELL: std::cell::OnceCell<String> = const { std::cell::OnceCell::new() };",
        "pub fn early() -> String {\n    EARLY_CELL.with(|cell| cell.get_or_init(init_value_of_early).clone())\n}",
        "pub fn r#match() -> String {\n    MATCH_CELL.with(|cell| cell.get_or_init(init_value_of_match).clone())\n}",
        "static LEFT_RIGHT_VALUES: std::cell::OnceCell<(String, String)>",
        "LEFT_RIGHT_VALUES.with(|cell| cell.get_or_init(init_values_of_left_right).1.clone())",
        "pub static CACHE_STATE: std::cell::RefCell<String> = std::cell::RefCell::new(cache());",
    ] {
        assert!(header.contains(expect), "{expect}\n{header}");
    }
    assert!(!header.contains("LAZY"), "{header}");
    let user = &s
        .modules
        .iter()
        .find(|m| m.name == "use_ts")
        .unwrap()
        .header;
    assert!(
        user.contains("use crate::main_ts::{CACHE_STATE, ODD_STATE, cache, early, odd, right};"),
        "{user}"
    );
    let asked = |id: &str| crate::fill::prompt::describe_slot(s.slot(id).unwrap());
    assert!(
        asked("main_ts::init_value_of_early")
            .contains("the value of the TypeScript constant `early`: src/main.rs runs it once"),
        "{}",
        asked("main_ts::init_value_of_early")
    );
    assert!(
        asked("main_ts::init_values_of_left_right")
            .contains("gives the names left, right, as a tuple in that order"),
        "{}",
        asked("main_ts::init_values_of_left_right")
    );
    let run = s.slot("main_ts::module_init_2").unwrap();
    assert!(
        asked(&run.id).contains(&format!("and no others, in order; main() calls it once at start, between the constants computed before and after them:\n```ts\n{}\n```", run.ts_source)),
        "{}",
        asked(&run.id)
    );
}

/// Issue #373: many constants may ask for one name (`one_two_six`,
/// `oneTwo_six`, `oneTwoSix`). Each gets the next number that is free, in
/// the order they are written; none counts up from 2 again.
#[test]
fn constants_that_ask_for_one_name_are_numbered_in_order() {
    let number = || serde_json::json!({"kind": "number"});
    let mut constants = Vec::new();
    for way in 0..64 {
        let mut name = "aa".to_string();
        for (i, word) in ["bb", "cc", "dd", "ee", "ff", "gg"].iter().enumerate() {
            if way >> i & 1 == 1 {
                name += &names::pascal(word);
            } else {
                name += &format!("_{word}");
            }
        }
        constants.push(name);
    }
    let mut items: Vec<_> = (1..)
        .zip(&constants)
        .map(|(line, name)| ir_const(name, line, number(), r#"{"mutated": true}"#))
        .collect();
    // A literal has the third of the names.
    items.push(ir_const(
        "AA_BB_CC_DD_EE_FF_GG_STATE3",
        65,
        number(),
        r#"{"literal": 7}"#,
    ));
    let s = generate(&ir_main(items, &[], &[]), "app");
    let given: Vec<(String, String)> = (s.slots.iter())
        .filter(|slot| slot.kind == SlotKind::SharedConstant)
        .map(|slot| (slot.name.clone(), slot.state_name()))
        .collect();
    let numbered = |name: &str, n: usize| match n {
        1 => name.to_string(),
        n => format!("{name}{n}"),
    };
    let want: Vec<(String, String)> = (1..=64)
        .map(|i| {
            let state = if i < 3 { i } else { i + 1 };
            (
                numbered("aa_bb_cc_dd_ee_ff_gg", i),
                numbered("AA_BB_CC_DD_EE_FF_GG_STATE", state),
            )
        })
        .collect();
    assert_eq!(given, want);
}

/// Issues #240 and #252: the names the rules make (`_STATE`, `_CELL`,
/// `_VALUES`, `init_value_of_`) are not names the module has already, nor
/// one another's. The first to ask for a name has it.
#[test]
fn names_the_rules_make_are_declared_once() {
    let string = || serde_json::json!({"kind": "string"});
    let number = || serde_json::json!({"kind": "number"});
    let changes = r#"{"mutated": true}"#;
    let in_order = r#"{"in_order": true}"#;
    let one = r#"{"pattern": ["x", "y_z"]}"#;
    let two = r#"{"pattern": ["x_y", "z"]}"#;
    let items = vec![
        ir_const("count", 1, number(), changes),
        ir_const("Count", 2, number(), changes),
        ir_const("COUNT_STATE", 3, number(), r#"{"literal": 7}"#),
        ir_const("Id.next", 4, number(), changes),
        ir_const("idNext", 5, number(), changes),
        ir_const("lines", 6, string(), in_order),
        ir_const("LINES_CELL", 7, string(), r#"{"literal": "a"}"#),
        ir_const("initValueOfLines", 8, string(), "{}"),
        ir_const("x", 9, string(), one),
        ir_const("y_z", 9, string(), one),
        ir_const("x_y", 10, string(), two),
        ir_const("z", 10, string(), two),
        // Computed at its place, with no state of its own.
        ir_const("shelf", 11, string(), in_order),
        ir_const("Shelf", 12, string(), changes),
    ];
    let program = ir_main(items, &[], &["count", "Count", "COUNT_STATE", "idNext"]);
    let s = generate(&program, "app");
    let main = &s.render_alone().files["src/main_ts.rs"];
    let mut declared: Vec<&str> = main
        .lines()
        .filter_map(|line| {
            let line = line.trim_start();
            let line = line.strip_prefix("pub ").unwrap_or(line);
            let name = ["static ", "const ", "fn "]
                .iter()
                .find_map(|kind| line.strip_prefix(kind))?;
            name.split([':', '(']).next()
        })
        .collect();
    declared.sort_unstable();
    assert_eq!(
        declared,
        [
            "COUNT_STATE",
            "COUNT_STATE2",
            "COUNT_STATE3",
            "ID_NEXT_STATE",
            "ID_NEXT_STATE2",
            "LINES_CELL",
            "LINES_CELL2",
            "SHELF_CELL",
            "SHELF_STATE",
            "X_Y_Z_VALUES",
            "X_Y_Z_VALUES2",
            "count",
            "count2",
            "id_next",
            "id_next2",
            "init_value_of_lines",
            "init_value_of_lines2",
            "init_value_of_shelf",
            "init_values_of_x_y_z",
            "init_values_of_x_y_z2",
            "lines",
            "shelf",
            "shelf2",
            "x",
            "x_y",
            "y_z",
            "z",
        ],
        "{main}"
    );
    for expect in [
        "pub const COUNT_STATE: f64 = 7.0;",
        "pub static COUNT_STATE2: std::cell::RefCell<f64> = std::cell::RefCell::new(count());",
        "pub static COUNT_STATE3: std::cell::RefCell<f64> = std::cell::RefCell::new(count2());",
        "pub static ID_NEXT_STATE2: std::cell::RefCell<f64> = std::cell::RefCell::new(id_next2());",
        "LINES_CELL2.with(|cell| cell.get_or_init(init_value_of_lines2).clone())",
        "X_Y_Z_VALUES2.with(|cell| cell.get_or_init(init_values_of_x_y_z2).0.clone())",
    ] {
        assert!(main.contains(expect), "{expect}\n{main}");
    }
    let user = &s
        .modules
        .iter()
        .find(|m| m.name == "use_ts")
        .unwrap()
        .header;
    assert!(
        user.contains(
            "use crate::main_ts::{COUNT_STATE, COUNT_STATE2, COUNT_STATE3, ID_NEXT_STATE2, count, count2, id_next2};"
        ),
        "{user}"
    );
    let asked = crate::fill::prompt::describe_slot(s.slot("main_ts::count2").unwrap());
    assert!(
        asked.contains("The value lives in the thread-local `COUNT_STATE3` the module declares"),
        "{asked}"
    );
}

/// Issue #239 for a Python constant with the hint of a function type that is
/// computed at its place (issue #294): the call that makes the function runs
/// there, once.
#[test]
fn a_python_constant_that_a_call_makes_is_made_once_at_its_place() {
    let param = |name: &str| {
        serde_json::json!({"name": name, "ty": ir_kind("int"), "optional": false, "rest": false,
            "default": null, "pattern": null, "mutated": false})
    };
    let made = serde_json::json!({"kind": "function", "params": [param("arg0")],
        "returns": ir_kind("int")});
    let value = serde_json::json!({
        "schema_version": 2, "lang": "python", "frontend": "python 3.13.5", "unsupported": [],
        "modules": [{"file": "main.py", "imports": [],
            "statements": [ir_snippet(1), ir_snippet(5)],
            "items": [
                ir_const("late", 3, made.clone(), r#"{"in_order": true}"#),
                ir_const("plain", 4, made, "{}")]}],
    });
    let program = Program::from_json(&value.to_string()).unwrap();
    let s = generate(&program, "app");
    let header = &s
        .modules
        .iter()
        .find(|m| m.name == "main_py")
        .unwrap()
        .header;
    for part in [
        "    pub static LATE_CELL: Rc<dyn Fn(i64) -> i64> = init_value_of_late();\n",
        "/// Python `late`, made once, at its place among the top-level statements (`src/main.rs`).\npub fn late(arg0: i64) -> i64 {\n    LATE_CELL.with(|made| made.clone())(arg0)\n}\n",
    ] {
        assert!(header.contains(part), "{part}\n{header}");
    }
    assert!(!header.contains("PLAIN_CELL"), "{header}");
    let main = &s.render_alone().files["src/main.rs"];
    let places: Vec<usize> = [
        "main_py::module_init();",
        "main_py::LATE_CELL.with(|_| ());",
        "main_py::module_init_2();",
    ]
    .iter()
    .map(|step| main.find(step).unwrap_or_else(|| panic!("{step}\n{main}")))
    .collect();
    assert!(places.is_sorted(), "{main}");
}

/// Issue #294: Python's `main` runs the constants computed at their place
/// between the statements as well, in each module that the entry file
/// loads, and the name of a slot for statements is no function's.
#[test]
fn a_python_main_runs_the_constants_between_the_statements() {
    let string = || serde_json::json!({"kind": "string"});
    let unknown = || serde_json::json!({"kind": "unknown"});
    let in_order = r#"{"in_order": true}"#;
    let both = r#"{"in_order": true, "mutated": true}"#;
    let import = |file: &str, name: &str| {
        serde_json::json!({"from": file, "file": format!("{file}.py"), "names": [
            {"name": name, "alias": name, "type_only": false}]})
    };
    let value = serde_json::json!({
        "schema_version": 2, "lang": "python", "frontend": "python 3.13.5", "unsupported": [],
        "modules": [
            {"file": "config.py", "imports": [], "statements": [],
             "items": [ir_const("token", 1, string(), in_order)]},
            {"file": "main.py", "imports": [import("config", "token")],
             "statements": [ir_snippet(3), ir_snippet(6), ir_snippet(7)],
             "main_guard": ir_snippet(9),
             "items": [
                ir_const("name", 4, string(), in_order),
                ir_const("plain", 4, string(), "{}"),
                ir_const("cart", 5, string(), both),
                ir_const("odd", 8, unknown(), in_order),
                ir_function("module_init_2", 2, string())]},
            {"file": "other.py", "imports": [], "statements": [ir_snippet(2)],
             "items": [ir_const("late", 1, string(), in_order)]},
        ],
    });
    let program = Program::from_json(&value.to_string()).unwrap();
    let s = generate(&program, "app");
    let steps = |main: &str| -> Vec<String> {
        let lines = main.lines().map(str::trim);
        lines
            .filter(|l| l.contains("::") && l.ends_with(';') && !l.starts_with("py::"))
            .map(str::to_string)
            .collect()
    };
    let expected = [
        "config::token();",
        "main_py::module_init();",
        "main_py::name();",
        "main_py::CART_STATE.with(|_| ());",
        "main_py::module_init_2();",
        "main_py::ODD_STATE.with(|_| ());",
        "main_py::main_guard();",
    ];
    assert_eq!(steps(&s.render_alone().files["src/main.rs"]), expected);
    // Before the model has written `odd`, whose type is not known.
    let unwritten = s.render(&Filled::default());
    let without: Vec<&str> = expected
        .into_iter()
        .filter(|l| !l.contains("ODD_STATE"))
        .collect();
    assert_eq!(steps(&unwritten.files["src/main.rs"]), without);
    let module = s.modules.iter().find(|m| m.name == "main_py").unwrap();
    assert!(
        module
            .header
            .contains("/// Python `name`, computed at its place among the top-level statements"),
        "{}",
        module.header
    );
    let ids: Vec<&str> = s.slots.iter().map(|slot| slot.id.as_str()).collect();
    assert!(ids.contains(&"main_py::module_init_2_"), "{ids:?}");
    // The prompt of the whole module: `describe_slot` is TypeScript's.
    let asked = |id: &str| {
        let slots = [s.slot(id).unwrap()];
        let nothing = Filled::default();
        crate::fill::prompt::fill(&s, &nothing, "main_py", &BTreeMap::new(), &slots, &[])
    };
    let name = asked("main_py::init_value_of_name");
    assert!(
        name.contains("the value of the Python constant `name`: src/main.rs runs it once, at its place among the top-level statements"),
        "{name}"
    );
    let run = asked("main_py::module_init_2");
    assert!(
        run.contains("computed before and after them:\n```python\n"),
        "{run}"
    );
}

/// One run of statements is `module_init` as it was, also with constants
/// computed before or after all of it.
#[test]
fn one_run_of_statements_keeps_its_name_and_its_words() {
    let string = || serde_json::json!({"kind": "string"});
    let items = vec![
        ir_const("early", 1, string(), r#"{"in_order": true}"#),
        ir_const("late", 9, string(), r#"{"in_order": true}"#),
    ];
    let s = generate(&ir_main(items, &[3, 4], &[]), "app");
    assert_eq!(
        main_steps(&s.main_rs()),
        [
            "main_ts::early();",
            "main_ts::module_init();",
            "main_ts::late();"
        ]
    );
    let slot = s.slot("main_ts::module_init").unwrap();
    assert_eq!(slot.ts_name, "(top-level statements)");
    assert_eq!(
        crate::fill::prompt::describe_slot(slot),
        "- `pub fn module_init()` (free function, TypeScript `(top-level statements)`). It runs the module's top-level statements, in order; main() calls it once at start."
    );
}

/// Security review of PR #215: `function module_init_2()` has the name of a
/// slot for top-level statements. Every number after it made such a name
/// again, and the rules tried them all: a billion.
#[test]
fn names_like_the_slots_for_statements_are_given_others_in_time() {
    let number = || serde_json::json!({"kind": "number"});
    let program = ir_program(
        "typescript",
        "main.ts",
        vec![
            ir_function("module_init_2", 1, number()),
            ir_function("module_init", 2, number()),
            ir_const("module_init_3", 3, number(), "{}"),
            ir_function("module_Init_2", 4, number()),
            ir_function("module_init_2_", 5, number()),
            ir_function("module_init_x", 6, number()),
            ir_function("module_init_4294967296", 7, number()),
        ],
    );
    let (done, names) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let s = generate(&program, "demo");
        let names: Vec<(String, String)> = s
            .slots
            .iter()
            .map(|slot| (slot.ts_name.clone(), slot.name.clone()))
            .collect();
        let _ = done.send(names);
    });
    let names = names
        .recv_timeout(std::time::Duration::from_secs(20))
        .expect("the names in 20 seconds");
    let name = |ts: &str| -> &str {
        let slot = names.iter().find(|(name, _)| name == ts);
        &slot.unwrap_or_else(|| panic!("{ts}: {names:?}")).1
    };
    assert_eq!(name("module_init_2"), "module_init_2_");
    assert_eq!(name("module_init"), "module_init2");
    assert_eq!(name("module_init_3"), "module_init_3_");
    assert_eq!(name("module_Init_2"), "module_init_2_2");
    assert_eq!(name("module_init_x"), "module_init_x");
    // More than a slot's number can be.
    assert_eq!(name("module_init_4294967296"), "module_init_4294967296");
    let all: BTreeSet<&String> = names.iter().map(|(_, name)| name).collect();
    assert_eq!(all.len(), names.len(), "{names:?}");
}

/// Issue #155: without a Rust type for one name of a destructuring there is
/// no value to keep for them together: none is declared, and the report
/// says why, also where another module imports one.
#[test]
fn a_destructuring_with_a_name_of_no_rust_type_is_left_out_with_the_reason() {
    let pair = r#"{"in_order": true, "pattern": ["left", "right"]}"#;
    let items = vec![
        ir_const("left", 1, serde_json::json!({"kind": "string"}), pair),
        ir_const("right", 1, serde_json::json!({"kind": "bigint"}), pair),
    ];
    let s = generate(&ir_main(items, &[3], &["left"]), "app");
    assert_eq!(
        s.notes,
        [
            "main.ts: 최상위 구조 분해(left, right)의 right 타입을 정하지 못해 묶은 이름을 모두 옮기지 못했습니다: bigint",
            "use.ts: ./main.ts에서 가져오는 left를 찾지 못했습니다",
        ]
    );
    let ids: Vec<&str> = s.slots.iter().map(|slot| slot.id.as_str()).collect();
    assert_eq!(ids, ["main_ts::module_init"]);
    assert_eq!(main_steps(&s.main_rs()), ["main_ts::module_init();"]);
}

/// The first value of a `let` with a literal is written by the rules when
/// the literal is a value of its Rust type.
#[test]
fn literal_first_values_of_typescript_state_are_the_rules() {
    let state = |literal: &str| format!(r#"{{"mutated": true, "literal": {literal}}}"#);
    let maybe =
        serde_json::json!({"kind": "union", "types": [{"kind": "number"}, {"kind": "null"}]});
    let items = vec![
        ir_const("n", 1, serde_json::json!({"kind": "number"}), &state("1")),
        ir_const(
            "half",
            2,
            serde_json::json!({"kind": "number"}),
            &state("0.5"),
        ),
        ir_const(
            "s",
            3,
            serde_json::json!({"kind": "string"}),
            &state(r#""a\"b""#),
        ),
        ir_const(
            "on",
            4,
            serde_json::json!({"kind": "boolean"}),
            &state("false"),
        ),
        ir_const("maybe", 5, maybe, &state("1")),
        ir_const(
            "fixed",
            6,
            serde_json::json!({"kind": "number"}),
            r#"{"literal": 1}"#,
        ),
    ];
    let s = generate(&ir_main(items, &[], &[]), "app");
    let body = |name: &str| {
        s.slot(&format!("main_ts::{name}"))
            .unwrap()
            .rule_body
            .clone()
    };
    assert_eq!(body("n").as_deref(), Some("{\n    1.0\n}"));
    assert_eq!(body("half").as_deref(), Some("{\n    0.5\n}"));
    assert_eq!(
        body("s").as_deref(),
        Some("{\n    \"a\\\"b\".to_string()\n}")
    );
    assert_eq!(body("on").as_deref(), Some("{\n    false\n}"));
    // An `Option`: the model writes it.
    assert_eq!(body("maybe"), None);
    assert!(s.slot("main_ts::fixed").is_none());
    let header = &s
        .modules
        .iter()
        .find(|m| m.name == "main_ts")
        .unwrap()
        .header;
    assert!(header.contains("pub const FIXED: f64 = 1.0;"), "{header}");
}

fn ir_kind(kind: &str) -> serde_json::Value {
    serde_json::json!({ "kind": kind })
}

fn ir_union(types: Vec<serde_json::Value>) -> serde_json::Value {
    serde_json::json!({"kind": "union", "types": types})
}

fn ir_array(element: serde_json::Value) -> serde_json::Value {
    serde_json::json!({"kind": "array", "element": element})
}

fn ir_or_null(name: &str) -> serde_json::Value {
    ir_union(vec![ir_named("a.ts", name), ir_kind("null")])
}

/// `item` with the type parameters `params`.
fn ir_generic(mut item: serde_json::Value, params: &[&str]) -> serde_json::Value {
    item["type_params"] = serde_json::json!(params);
    item
}

/// A named type of `a.ts` with type arguments.
fn ir_applied(name: &str, args: Vec<serde_json::Value>) -> serde_json::Value {
    serde_json::json!({"kind": "named", "name": name, "file": "a.ts", "args": args})
}

/// The types of the next test: every way the rules can meet a type that
/// holds itself by value, and next to each a type that must stay as it is.
fn types_that_hold_themselves() -> Vec<serde_json::Value> {
    let number = || ir_kind("number");
    let param = || serde_json::json!({"kind": "type_param", "name": "T"});
    let mut maybe = ir_field("rest", ir_named("a.ts", "Tree"));
    maybe["optional"] = true.into();
    let map = |value| serde_json::json!({"kind": "map", "key": ir_kind("string"), "value": value});
    let variant = |kind: &str, fields: Vec<serde_json::Value>| {
        let mut all = vec![ir_field("kind", ir_literal(kind))];
        all.extend(fields);
        ir_object(all)
    };
    vec![
        ir_interface(
            "Tree",
            1,
            vec![
                ir_field("left", ir_or_null("Tree")),
                maybe,
                ir_field(
                    "pair",
                    ir_union(vec![
                        serde_json::json!({"kind": "tuple", "elements": [ir_named("a.ts", "Tree"), number()]}),
                        ir_kind("null"),
                    ]),
                ),
                ir_field("kids", ir_array(ir_named("a.ts", "Tree"))),
                ir_field("by_name", map(ir_named("a.ts", "Tree"))),
                ir_field("other", ir_or_null("Leaf")),
            ],
        ),
        ir_interface("Leaf", 2, vec![ir_field("v", number())]),
        ir_interface("Garden", 3, vec![ir_field("root", ir_or_null("Tree"))]),
        ir_interface("Step", 4, vec![ir_field("body", ir_or_null("Block"))]),
        ir_interface("Block", 5, vec![ir_field("first", ir_or_null("Step"))]),
        ir_alias(
            "Expr",
            6,
            ir_union(vec![
                variant("num", vec![ir_field("v", number())]),
                variant("neg", vec![ir_field("of", ir_named("a.ts", "Expr"))]),
            ]),
        ),
        // `type List = { v: number; next: List } | null`.
        ir_alias(
            "List",
            7,
            ir_union(vec![
                ir_object(vec![
                    ir_field("v", number()),
                    ir_field("next", ir_named("a.ts", "List")),
                ]),
                ir_kind("null"),
            ]),
        ),
        ir_generic(
            ir_interface(
                "Link",
                8,
                vec![
                    ir_field("v", param()),
                    ir_field(
                        "next",
                        ir_union(vec![ir_applied("Link", vec![param()]), ir_kind("null")]),
                    ),
                ],
            ),
            &["T"],
        ),
        // A type argument is held by value by `One` and not by `Many`.
        ir_generic(
            ir_interface("One", 9, vec![ir_field("it", param())]),
            &["T"],
        ),
        ir_generic(
            ir_interface("Many", 10, vec![ir_field("all", ir_array(param()))]),
            &["T"],
        ),
        ir_interface(
            "Node",
            11,
            vec![
                ir_field(
                    "one",
                    ir_union(vec![
                        ir_applied("One", vec![ir_named("a.ts", "Node")]),
                        ir_kind("null"),
                    ]),
                ),
                ir_field("many", ir_applied("Many", vec![ir_named("a.ts", "Node")])),
            ],
        ),
    ]
}

/// Issue #154: a struct that holds itself by value has no size (E0072), so
/// one tree or linked list failed the whole crate. Every field that leads
/// back to its own type by value has a `Box`, through `null`, an optional
/// field, a tuple, an unnamed type, a union, another struct and a type
/// argument; an array, a map, a type of its own that leads nowhere and a
/// holder outside the circle have none. The whole of it passes `cargo
/// check`, and which fields have one does not depend on the order of the
/// declarations.
#[test]
fn a_field_that_holds_its_own_type_gets_a_box() {
    let items = types_that_hold_themselves();
    let mut backwards = items.clone();
    backwards.reverse();
    let s = generate(&ir_program("typescript", "a.ts", items), "demo");
    let header = &s.modules[0].header;
    for expected in [
        "pub struct Tree {\n    pub left: Option<Box<Tree>>,\n    \
         #[serde(skip_serializing_if = \"Option::is_none\")]\n    pub rest: Option<Box<Tree>>,\n    \
         pub pair: Option<Box<(Tree, f64)>>,\n    pub kids: Vec<Tree>,\n    \
         pub by_name: IndexMap<String, Tree>,\n    pub other: Option<Leaf>,\n}",
        "pub struct Leaf {\n    pub v: f64,\n}",
        "pub struct Garden {\n    pub root: Option<Tree>,\n}",
        "pub struct Step {\n    pub body: Option<Box<Block>>,\n}",
        "pub struct Block {\n    pub first: Option<Box<Step>>,\n}",
        "    Num {\n        v: f64,\n    },\n",
        "    Neg {\n        of: Box<Expr>,\n    },\n",
        "pub struct List2 {\n    pub v: f64,\n    pub next: Box<List>,\n}",
        "pub type List = Option<List2>;",
        "pub struct Link<T> {\n    pub v: T,\n    pub next: Option<Box<Link<T>>>,\n}",
        "pub struct One<T> {\n    pub it: T,\n}",
        "pub struct Many<T> {\n    pub all: Vec<T>,\n}",
        "pub struct Node {\n    pub one: Option<Box<One<Node>>>,\n    pub many: Many<Node>,\n}",
    ] {
        assert!(header.contains(expected), "{expected}\n{header}");
    }
    assert_eq!(header.matches("Box<").count(), 9, "{header}");
    assert_eq!(
        s.notes,
        [
            "a.ts: Tree: 자기 자신을 담는 타입이라 Box(값을 힙에 따로 두는 Rust 타입)에 담은 필드: Tree.left, Tree.rest, Tree.pair",
            "a.ts: Block: 자기 자신을 담는 타입이라 Box(값을 힙에 따로 두는 Rust 타입)에 담은 필드: Block.first, Step.body. 1만 개 넘게 이으면 버리거나 복사할 때 스택이 모자라 프로그램이 멈출 수 있습니다",
            "a.ts: Expr: 자기 자신을 담는 타입이라 Box(값을 힙에 따로 두는 Rust 타입)에 담은 필드: Expr.of. 1만 개 넘게 이으면 버리거나 복사할 때 스택이 모자라 프로그램이 멈출 수 있습니다",
            "a.ts: List2: 자기 자신을 담는 타입이라 Box(값을 힙에 따로 두는 Rust 타입)에 담은 필드: List2.next. 1만 개 넘게 이으면 버리거나 복사할 때 스택이 모자라 프로그램이 멈출 수 있습니다",
            "a.ts: Link: 자기 자신을 담는 타입이라 Box(값을 힙에 따로 두는 Rust 타입)에 담은 필드: Link.next. 1만 개 넘게 이으면 버리거나 복사할 때 스택이 모자라 프로그램이 멈출 수 있습니다",
            "a.ts: Node: 자기 자신을 담는 타입이라 Box(값을 힙에 따로 두는 Rust 타입)에 담은 필드: Node.one. 1만 개 넘게 이으면 버리거나 복사할 때 스택이 모자라 프로그램이 멈출 수 있습니다",
            types::OWNED_NOTE,
        ]
    );
    let (passed, report) = cargo_check(&s);
    assert!(passed, "{report}");

    let declared = |header: &str| {
        let mut all: Vec<String> = header.split("\n\n").map(str::to_string).collect();
        all.sort();
        all
    };
    let other = generate(&ir_program("typescript", "a.ts", backwards), "demo");
    assert_eq!(declared(&other.modules[0].header), declared(header));
}

/// The control of the test above: a program with no type that holds itself
/// by value has no `Box` and no note, also when its types name each other
/// in a circle through arrays, maps and functions.
#[test]
fn a_circle_with_a_size_stays_as_it_is() {
    let to_b = serde_json::json!({"kind": "function",
        "params": [{"name": "b", "ty": ir_named("a.ts", "B"), "optional": false, "rest": false,
            "default": null, "pattern": null, "mutated": false}],
        "returns": ir_named("a.ts", "A")});
    let items = vec![
        ir_interface("A", 1, vec![ir_field("b", ir_array(ir_or_null("B")))]),
        ir_interface(
            "B",
            2,
            vec![
                ir_field("a", ir_or_null("A")),
                ir_field(
                    "all",
                    serde_json::json!({"kind": "record", "key": ir_kind("string"), "value": ir_named("a.ts", "B")}),
                ),
            ],
        ),
        ir_interface("C", 3, vec![ir_field("make", to_b)]),
    ];
    let s = generate(&ir_program("typescript", "a.ts", items), "demo");
    let derive = "#[derive(Debug, Clone, PartialEq, serde::Serialize)]";
    assert_eq!(s.notes, [] as [&str; 0]);
    assert_eq!(
        declarations(&s),
        format!(
            "{derive}\npub struct B {{\n    pub a: Option<A>,\n    pub all: IndexMap<String, B>,\n}}\n\n\
             {derive}\npub struct A {{\n    pub b: Vec<Option<B>>,\n}}\n\n\
             #[derive(Clone)]\npub struct C {{\n    pub make: Rc<dyn Fn(&B) -> A>,\n}}"
        )
    );
}

/// Issue #154: what a type can derive depends on what it holds, and on a
/// circle one is asked before it is known: `Job` holds a function, so
/// neither it nor `Queue`, which holds a `Job` and was declared while `Job`
/// was being read, can derive `Debug`. `Free`, off the circle, still does.
/// In both forms of a circle, by value and through an array; a type
/// declared for a signature later asks the types as they are by then.
#[test]
fn a_type_on_a_circle_derives_what_the_whole_circle_can() {
    let run = || serde_json::json!({"kind": "function", "params": [], "returns": ir_kind("void")});
    for held in [ir_or_null("Queue"), ir_array(ir_named("a.ts", "Queue"))] {
        let items = vec![
            ir_interface(
                "Job",
                1,
                vec![ir_field("queue", held), ir_field("run", run())],
            ),
            ir_interface("Queue", 2, vec![ir_field("next", ir_or_null("Job"))]),
            ir_interface("Free", 3, vec![ir_field("v", ir_kind("number"))]),
            ir_function(
                "take",
                4,
                ir_object(vec![ir_field("queue", ir_named("a.ts", "Queue"))]),
            ),
        ];
        let s = generate(&ir_program("typescript", "a.ts", items), "demo");
        let header = &s.modules[0].header;
        for expected in [
            "#[derive(Clone)]\npub struct Job {",
            "#[derive(Clone)]\npub struct Queue {",
            "#[derive(Clone)]\npub struct TakeA {",
            "#[derive(Debug, Clone, PartialEq, serde::Serialize)]\npub struct Free {",
        ] {
            assert!(header.contains(expected), "{expected}\n{header}");
        }
        let (passed, report) = cargo_check(&s);
        assert!(passed, "{report}");
    }
}

/// Issue #154: `Exception` (`src/thrown.rs`) holds every error class, so an
/// error class that keeps another error as its cause holds itself, and it
/// needs the `Debug` that `Exception` derives. A class that is no error may
/// hold one as it is.
#[test]
fn an_error_class_with_a_cause_gets_a_box() {
    let cause = || ir_union(vec![ir_kind("error"), ir_kind("null")]);
    let class_field = |name: &str| {
        serde_json::json!({"name": name, "ty": cause(), "optional": false, "readonly": false,
            "is_static": false, "private": false, "initializer": null})
    };
    let mut error = ir_class("AppError", 1, vec![class_field("cause")]);
    error["extends"] = ir_kind("error");
    error["error_chain"] = serde_json::json!(["Error"]);
    let holder = ir_class("Log", 2, vec![class_field("last")]);
    let s = generate(
        &ir_program("typescript", "a.ts", vec![error, holder]),
        "demo",
    );
    let header = &s.modules[0].header;
    assert!(
        header.contains("    pub cause: Option<Box<Exception>>,\n"),
        "{header}"
    );
    assert!(
        header.contains("    pub last: Option<Exception>,\n"),
        "{header}"
    );
    let (passed, report) = cargo_check(&s);
    assert!(passed, "{report}");
}

/// Issue #154: a Rust alias cannot name itself (E0391). One whose type
/// names it again, itself or through another alias, is a struct around that
/// type with the same JSON; the aliases off the circle, and one that is only
/// another name for a type on it, stay `pub type`. A type the rules cannot
/// move is refused with its own reason, as before.
#[test]
fn an_alias_that_holds_itself_is_a_struct() {
    let record =
        |value| serde_json::json!({"kind": "record", "key": ir_kind("string"), "value": value});
    let named = |name: &str| ir_named("a.ts", name);
    let own_function = serde_json::json!({"kind": "function",
        "params": [{"name": "n", "ty": named("Handler"), "optional": false, "rest": false,
            "default": null, "pattern": null, "mutated": false}],
        "returns": ir_kind("void")});
    let items = vec![
        ir_alias("Nest", 1, ir_array(named("Nest"))),
        ir_alias("Folder", 2, record(named("Entries"))),
        ir_alias("Entries", 3, ir_array(named("Folder"))),
        ir_alias("Again", 4, named("Nest")),
        ir_alias("Lines", 5, record(ir_array(ir_kind("number")))),
        ir_alias(
            "Pair",
            6,
            serde_json::json!({"kind": "tuple", "elements": [ir_kind("number"), ir_or_null("Pair")]}),
        ),
        ir_alias("Handler", 7, own_function),
        ir_generic(
            ir_alias(
                "Rose",
                8,
                serde_json::json!({"kind": "tuple", "elements": [
                    {"kind": "type_param", "name": "T"},
                    ir_array(ir_applied("Rose", vec![serde_json::json!({"kind": "type_param", "name": "T"})]))
                ]}),
            ),
            &["T"],
        ),
        ir_alias(
            "Json",
            9,
            ir_union(vec![
                ir_kind("string"),
                ir_kind("number"),
                ir_array(named("Json")),
            ]),
        ),
        ir_interface("Uses", 10, vec![ir_field("nest", ir_or_null("Again"))]),
        ir_function("walk", 11, named("Folder")),
    ];
    let s = generate(&ir_program("typescript", "a.ts", items), "demo");
    let header = &s.modules[0].header;
    let plain = "#[derive(Debug, Clone, PartialEq, serde::Serialize)]\n#[serde(transparent)]\n";
    for expected in [
        format!("{plain}pub struct Nest(pub Vec<Nest>);\n"),
        "impl std::ops::Deref for Nest {\n    type Target = Vec<Nest>;\n".to_string(),
        "impl std::ops::DerefMut for Nest {\n".to_string(),
        format!("{plain}pub struct Folder(pub IndexMap<String, Entries>);\n"),
        format!("{plain}pub struct Entries(pub Vec<Folder>);\n"),
        "\npub type Again = Nest;\n".to_string(),
        "\npub type Lines = IndexMap<String, Vec<f64>>;\n".to_string(),
        format!("{plain}pub struct Pair(pub Box<(f64, Option<Pair>)>);\n"),
        "    type Target = (f64, Option<Pair>);\n".to_string(),
        "#[derive(Clone)]\npub struct Handler(pub Rc<dyn Fn(&Handler)>);\n".to_string(),
        format!("{plain}pub struct Rose<T>(pub (T, Vec<Rose<T>>));\n"),
        "impl<T> std::ops::Deref for Rose<T> {\n".to_string(),
        "pub struct Uses {\n    pub nest: Option<Again>,\n}".to_string(),
    ] {
        assert!(header.contains(&expected), "{expected}\n{header}");
    }
    assert_eq!(
        signature(&s, "a::walk").as_deref(),
        Some("pub fn walk(a: &Folder)")
    );
    assert_eq!(
        s.notes,
        [
            "a.ts: Json: 타입 Json: 유니언 타입 string | number | array",
            "a.ts: Pair: 자기 자신을 담는 타입이라 Box(값을 힙에 따로 두는 Rust 타입)에 담은 필드: Pair. 1만 개 넘게 이으면 버리거나 복사할 때 스택이 모자라 프로그램이 멈출 수 있습니다",
            types::OWNED_NOTE,
        ]
    );
    let (passed, report) = cargo_check(&s);
    assert!(passed, "{report}");
}

/// Generic types that name each other in both directions: whether `E1<T>`
/// holds a `T` by value is known once `E0<T>` is, `E2<T>` after `E1<T>`,
/// and so on to the far end, where `Holder` puts itself in. The first rule
/// for it read every generic declaration once per step (review of PR #175:
/// 2000 types took 10.8 s). 16000 types in one program take less than 4.5
/// times as long as in 16 programs of 1000 ([`part_and_whole`]).
#[test]
fn generic_types_linked_both_ways_are_read_in_time() {
    let both_ways = |n: usize| {
        let of = |i: usize, arg: serde_json::Value| {
            ir_union(vec![
                ir_applied(&format!("E{i}"), vec![arg]),
                ir_kind("null"),
            ])
        };
        let param = || serde_json::json!({"kind": "type_param", "name": "T"});
        let mut items: Vec<serde_json::Value> = (0..n)
            .map(|i| {
                let mut fields = Vec::new();
                match i {
                    0 => fields.push(ir_field("it", param())),
                    _ => fields.push(ir_field("prev", of(i - 1, param()))),
                }
                if i + 1 < n {
                    fields.push(ir_field("next", of(i + 1, param())));
                }
                ir_generic(ir_interface(&format!("E{i}"), i + 1, fields), &["T"])
            })
            .collect();
        let far = ir_field("far", of(n - 1, ir_named("a.ts", "Holder")));
        items.push(ir_interface("Holder", n + 1, vec![far]));
        ir_program_unchecked("typescript", "a.ts", items)
    };
    let (n, count) = (16_000, 16);
    let part = both_ways(n / count);
    assert_eq!(read_back(&part), part);
    let ((part_took, small), (whole_took, large)) = part_and_whole(&part, count, &both_ways(n), 3);
    for (n, s) in [(n / count, &small), (n, &large)] {
        let header = &s.modules[0].header;
        for expected in [
            "pub struct E0<T> {\n    pub it: T,\n    pub next: Option<Box<E1<T>>>,\n}".to_string(),
            format!(
                "pub struct Holder {{\n    pub far: Option<Box<E{}<Holder>>>,\n}}",
                n - 1
            ),
        ] {
            assert!(header.contains(&expected), "{n}: {expected}");
        }
    }
    let times = format!(
        "{count} times {} types {part_took:.3}s, {n} types {whole_took:.3}s",
        n / count
    );
    eprintln!("{times}");
    assert!(whole_took < 4.5 * part_took, "{times}");
}

/// `n` interfaces `<name><i>`, each with the next one or `null`: a circle,
/// or a chain whose last one holds a number.
fn linked_or_null(name: &str, n: usize, circle: bool) -> Vec<serde_json::Value> {
    let ty = |i: usize| match circle || i + 1 < n {
        true => ir_or_null(&format!("{name}{}", (i + 1) % n)),
        false => ir_kind("number"),
    };
    (0..n)
        .map(|i| ir_interface(&format!("{name}{i}"), i + 1, vec![ir_field("next", ty(i))]))
        .collect()
}

/// rustc follows 128 types inside each other and counts an `Option` as
/// one: 100 interfaces with a field `Next | null` were too many, in a
/// circle (E0320) and in a chain (their size). The crate's root raises the
/// limit for such a program, for a library of a partial conversion too. A
/// release build gives up much sooner, at 18 with a `Map` of the next (issue
/// #200), so the limit rises early.
#[test]
fn a_program_with_types_deep_inside_each_other_raises_the_limit_of_rustc() {
    let of = |items| generate(&ir_program("typescript", "a.ts", items), "demo");
    let limit = |s: &Skeleton| {
        let line = |code: &str| {
            let lines = code.lines();
            let mut lines = lines.filter(|l| l.starts_with("#![recursion_limit"));
            let first = lines.next().map(str::to_string);
            assert_eq!(lines.next(), None, "{code}");
            first
        };
        let library = crate::partial::core_crate::library_files(s);
        let found = line(&s.main_rs());
        assert_eq!(line(&library["src/lib.rs"]), found);
        found
    };
    for circle in [true, false] {
        // Two per type; the last of a chain has no `Option`.
        let (most, more) = (of(linked_or_null("E", 8, circle)), 9);
        assert_eq!(limit(&most), None, "{circle}");
        let next = limit(&of(linked_or_null("E", more, circle)));
        let depth = 2 * more - usize::from(!circle);
        assert_eq!(
            next,
            Some(format!("#![recursion_limit = \"{}\"]", 128 + 4 * depth)),
            "{circle}"
        );
    }
    // Types next to each other are not deep, and a function's are behind a
    // pointer.
    let mut wide: Vec<_> = (0..200)
        .map(|i| {
            ir_interface(
                &format!("W{i}"),
                i + 1,
                vec![ir_field("next", ir_or_null("Leaf"))],
            )
        })
        .collect();
    wide.push(ir_interface(
        "Leaf",
        201,
        vec![ir_field("v", ir_kind("number"))],
    ));
    assert_eq!(limit(&of(wide)), None);

    let mut deep = linked_or_null("Ring", 100, true);
    deep.extend(linked_or_null("Chain", 100, false));
    deep.extend((0..150).map(|i| {
        let next = ir_named("a.ts", &format!("Row{}", (i + 1) % 150));
        ir_interface(
            &format!("Row{i}"),
            i + 1,
            vec![ir_field("next", ir_array(next))],
        )
    }));
    let s = of(deep);
    let (passed, report) = cargo_check(&s);
    assert!(passed, "{report}");
}

/// The notes name what the source names: the type `Path`, whose struct is
/// `Path2`, the field `box`, `r#box` in Rust, the alias and not the field
/// `0` of its struct, a field once for a union's variants. A circle with
/// more than one way on is no list, so its note says nothing of long ones.
#[test]
fn the_notes_on_circles_use_the_names_of_the_source() {
    let step = |kind: &str| {
        ir_object(vec![
            ir_field("kind", ir_literal(kind)),
            ir_field("next", ir_or_null("Step")),
        ])
    };
    let items = vec![
        ir_interface(
            "String",
            1,
            vec![ir_field("maxDepth", ir_or_null("String"))],
        ),
        ir_interface(
            "Quoted",
            2,
            vec![
                ir_field("box", ir_or_null("Quoted")),
                ir_field("type", ir_or_null("Quoted")),
            ],
        ),
        ir_alias(
            "LL",
            3,
            serde_json::json!({"kind": "tuple", "elements": [ir_kind("number"), ir_or_null("LL")]}),
        ),
        ir_alias("Step", 4, ir_union(vec![step("push"), step("pop")])),
    ];
    let s = generate(&ir_program("typescript", "a.ts", items), "demo");
    let header = &s.modules[0].header;
    for expected in ["pub struct String2 {", "pub struct Ll(", "    pub r#box: "] {
        assert!(header.contains(expected), "{expected}\n{header}");
    }
    let note = |name: &str, fields: &str| {
        format!(
            "a.ts: {name}: 자기 자신을 담는 타입이라 Box(값을 힙에 따로 두는 Rust 타입)에 담은 필드: {fields}"
        )
    };
    let list = ". 1만 개 넘게 이으면 버리거나 복사할 때 스택이 모자라 프로그램이 멈출 수 있습니다";
    assert_eq!(
        s.notes,
        [
            note("String", "String.maxDepth") + list,
            note("Quoted", "Quoted.box, Quoted.type"),
            note("LL", "LL") + list,
            note("Step", "Step.next") + list,
            types::OWNED_NOTE.to_string(),
        ]
    );
}

/// An alias of itself is a struct with a field and no name for it, and
/// such a struct is a function of its name too: a constant of that name
/// failed the crate (E0428, review of PR #175). `const n` next to `type N`
/// is `N2`; next to a type that is a struct with named fields, or an alias
/// still, it keeps its name.
#[test]
fn a_constant_next_to_an_alias_of_itself_has_a_name_of_its_own() {
    let constant = |name: &str, line| {
        let ty = serde_json::json!({"kind": "literal", "value": 5});
        ir_const(name, line, ty, r#"{"literal": 5}"#)
    };
    let items = vec![
        ir_alias("N", 1, ir_array(ir_named("a.ts", "N"))),
        constant("n", 2),
        ir_interface("M", 3, vec![ir_field("next", ir_or_null("M"))]),
        constant("m", 4),
        ir_alias("K", 5, ir_array(ir_kind("number"))),
        constant("k", 6),
    ];
    let s = generate(&ir_program("typescript", "a.ts", items), "demo");
    let code = s.render_alone().files["src/a.rs"].clone();
    for expected in [
        "pub struct N(pub Vec<N>);",
        "pub const N2: f64 = 5.0;",
        "pub const M: f64 = 5.0;",
        "pub const K: f64 = 5.0;",
    ] {
        assert!(code.contains(expected), "{expected}\n{code}");
    }
    let (passed, report) = cargo_check(&s);
    assert!(passed, "{report}");

    // The alias in one file, the constant in another that imports it, and
    // both in a third (E0255 and E0252, issue #200).
    let import = |file: &str, name: &str| {
        serde_json::json!({"from": format!("./{file}.ts"), "file": format!("{file}.ts"),
            "names": [{"name": name, "alias": name, "type_only": false}]})
    };
    let function = ir_function("size", 2, ir_named("a.ts", "N"));
    let mut program = serde_json::to_value(ir_program(
        "typescript",
        "a.ts",
        vec![ir_alias("N", 1, ir_array(ir_named("a.ts", "N")))],
    ))
    .unwrap();
    for (file, imports, items) in [
        (
            "b.ts",
            vec![import("a", "N")],
            vec![constant("n", 3), function.clone()],
        ),
        (
            "third.ts",
            vec![import("a", "N"), import("b", "n")],
            vec![function],
        ),
    ] {
        let other = ir_program_unchecked("typescript", file, items);
        let mut module = serde_json::to_value(&other).unwrap()["modules"][0].clone();
        module["imports"] = imports.into();
        program["modules"].as_array_mut().unwrap().push(module);
    }
    let s = generate(&serde_json::from_value(program).unwrap(), "demo");
    let files = &s.render_alone().files;
    assert!(files["src/b.rs"].contains("pub const N2: f64 = 5.0;"));
    assert!(
        files["src/third.rs"].contains("use crate::b::{N2};"),
        "{}",
        files["src/third.rs"]
    );
    let (passed, report) = cargo_check(&s);
    assert!(passed, "{report}");
}

/// Issue #244: two fields of one Rust name (`x_` and `x`) are numbered in
/// the order each variant lists them, so `x` is not the same field in both.
/// The accessor `x` gave `.x_` of one variant and `.x` of the other; there
/// is none now, and a field both have under one name keeps its own.
#[test]
fn a_union_accessor_reads_one_field_of_the_program() {
    let variant = |tag: &str, first: &str, second: &str| {
        ir_object(vec![
            ir_field("k", ir_literal(tag)),
            ir_field(first, ir_kind("number")),
            ir_field(second, ir_kind("number")),
            ir_field("size", ir_kind("number")),
        ])
    };
    let union = ir_union(vec![variant("a", "x_", "x"), variant("b", "x", "x_")]);
    let items = vec![ir_alias("Pair", 1, union)];
    let s = generate(&ir_program("typescript", "a.ts", items), "demo");
    let code = s.render_alone().files["src/a.rs"].clone();
    for expected in [
        "    A {\n        #[serde(rename = \"x_\")]\n        x: f64,\n        #[serde(rename = \"x\")]\n        x2: f64,\n        size: f64,\n    },\n",
        "    B {\n        x: f64,\n        #[serde(rename = \"x_\")]\n        x2: f64,\n        size: f64,\n    },\n",
        "    pub fn size(&self) -> f64 {\n        match self {\n            Pair::A { size, .. }\n            | Pair::B { size, .. } => size.clone(),\n",
    ] {
        assert!(code.contains(expected), "{expected}\n{code}");
    }
    for gone in ["pub fn x(", "pub fn x2("] {
        assert!(!code.contains(gone), "{gone}\n{code}");
    }
    let (passed, report) = cargo_check(&s);
    assert!(passed, "{report}");
}

/// The note on a circle names six fields and counts the rest.
#[test]
fn the_note_of_a_large_circle_counts_its_fields() {
    let of = |n: usize| {
        let fields = (0..n)
            .map(|i| ir_field(&format!("f{i}"), ir_or_null("Wide")))
            .collect();
        let program = ir_program("typescript", "a.ts", vec![ir_interface("Wide", 1, fields)]);
        generate(&program, "demo").notes[0].clone()
    };
    let six = "a.ts: Wide: 자기 자신을 담는 타입이라 Box(값을 힙에 따로 두는 Rust 타입)에 담은 필드: Wide.f0, Wide.f1, Wide.f2, Wide.f3, Wide.f4, Wide.f5";
    assert_eq!(of(6), six);
    assert_eq!(of(7), format!("{six} 외 1개"));
}
