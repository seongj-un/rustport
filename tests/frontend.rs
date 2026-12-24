//! The TypeScript frontend on small fixtures (`tests/fixtures/ts/<name>/src`):
//! the intermediate representation must equal the stored snapshot
//! (`ir.json` next to `src/`). `RUSTPORT_UPDATE_SNAPSHOTS=1` rewrites the
//! snapshots instead; review the diff before committing it.
//!
//! Needs `npm ci --prefix frontends/ts` (CI does it).

use std::fs;
use std::path::{Path, PathBuf};

use rustport::frontend::extract_ts;
use rustport::ir::{CALLBACK_OUTSIDE_V1, Item, Type};

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/ts")
        .join(name)
}

fn check_snapshot(name: &str) -> rustport::ir::Program {
    let dir = fixture(name);
    let program = extract_ts(&dir.join("src")).unwrap_or_else(|e| panic!("{e:?}"));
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

fn function<'a>(
    program: &'a rustport::ir::Program,
    file: &str,
    name: &str,
) -> &'a rustport::ir::Function {
    match program.item(file, name) {
        Some(Item::Function(f)) => f,
        other => panic!("{file}: {name} is not a function: {other:?}"),
    }
}

#[test]
fn types_match_their_snapshot() {
    let program = check_snapshot("types");
    assert!(program.unsupported.is_empty(), "{:?}", program.unsupported);
    let Some(Item::TypeAlias(picked)) = program.item("shapes.ts", "Picked") else {
        panic!("no Picked")
    };
    // Pick keeps the order Style declares its fields in.
    let Type::Object { fields } = &picked.ty else {
        panic!("{:?}", picked.ty)
    };
    let names: Vec<&str> = fields.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(names, ["color", "label"]);
    let describe = function(&program, "shapes.ts", "describe");
    assert_eq!(describe.params[1].default.as_deref(), Some("1"));
    assert!(describe.params[2].rest);
    assert!(function(&program, "shapes.ts", "countUp").generator);
}

#[test]
fn classes_match_their_snapshot() {
    let program = check_snapshot("classes");
    assert!(program.unsupported.is_empty(), "{:?}", program.unsupported);
    let Some(Item::Class(not_found)) = program.item("errors.ts", "NotFound") else {
        panic!("no NotFound")
    };
    assert_eq!(not_found.error_chain, ["NotFound", "AppError", "Error"]);
    let Some(Item::Class(shop)) = program.item("shop.ts", "Shop") else {
        panic!("no Shop")
    };
    let changes: Vec<(&str, bool)> = shop
        .methods
        .iter()
        .map(|m| (m.function.name.as_str(), m.mutates_this))
        .collect();
    // discount changes an Item it reaches through this.get().
    assert_eq!(
        changes,
        [
            ("add", true),
            ("note", true),
            ("get", false),
            ("discount", true),
            ("total", false),
            ("empty", false)
        ]
    );
    let throws: Vec<(&str, bool)> = shop
        .methods
        .iter()
        .map(|m| (m.function.name.as_str(), m.function.throws))
        .collect();
    assert_eq!(
        throws,
        [
            ("add", false),
            ("note", false),
            ("get", true),
            ("discount", true),
            ("total", false),
            ("empty", false)
        ]
    );
}

/// Calls resolve to every function of the program, also one declared
/// later in the same file or in a module read later (`z.ts` after
/// `a.ts`): throws, changed parameters and `this` flow through them.
#[test]
fn calls_to_functions_declared_later_count() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("a.ts"),
        r#"import { addOne } from "./z.ts";

export function first(): number {
  return later() + 1;
}

function later(): number {
  throw new Error("x");
}

export function fill(xs: number[]): void {
  addOne(xs);
}

export class Bag {
  items: number[] = [];

  grow(): void {
    addOne(this.items);
  }
}
"#,
    )
    .unwrap();
    fs::write(
        dir.path().join("z.ts"),
        "export function addOne(xs: number[]): void {\n  xs.push(1);\n}\n",
    )
    .unwrap();
    let program = extract_ts(dir.path()).unwrap_or_else(|e| panic!("{e:?}"));
    assert!(function(&program, "a.ts", "first").throws);
    assert!(function(&program, "a.ts", "fill").params[0].mutated);
    let Some(Item::Class(bag)) = program.item("a.ts", "Bag") else {
        panic!("no Bag")
    };
    assert!(bag.methods[0].mutates_this);
}

/// A string, number or boolean is never changed in place: changing the
/// new array `split` gives (directly, through a local or a callback) does
/// not change the parameter, `this` or the constant it came from. A
/// project function passed by name to an array method is followed like an
/// inline callback.
#[test]
fn changes_to_arrays_made_from_strings_and_named_callbacks() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("a.ts"),
        r#"import { markAll } from "./z.ts";

export interface Room {
  booked: boolean;
}

export const PATH: string = ["a", "b"].join("/");

export function command(line: string): string {
  const parts = line.trim().split(/\s+/);
  const cmd = parts.shift();
  return cmd ?? "";
}

export function base(p: string): string {
  return p.split("/").pop() ?? "";
}

export function reversed(s: string | undefined): string {
  return (s ?? "").split("").reverse().join("");
}

export function rest(line: string | undefined): string {
  const parts = line?.split(",") ?? [];
  parts.shift();
  return parts.join(",");
}

export function lastPart(): string {
  return PATH.split("/").pop() ?? "";
}

export function words(line: string): number {
  let n = 0;
  line.split(" ").forEach((w) => {
    const chars = w.split("");
    chars.sort();
    n += chars.length;
  });
  return n;
}

export class Text {
  text = "b a";

  sorted(): string[] {
    return this.text.split(" ").sort();
  }
}

function markBooked(r: Room): void {
  r.booked = true;
}

const markLater = (r: Room): void => {
  r.booked = true;
};

function look(r: Room): boolean {
  return r.booked;
}

export function bookAll(rooms: Room[]): void {
  rooms.forEach(markBooked);
}

export function bookSome(rooms: Room[]): void {
  rooms.filter(look).forEach(markLater);
}

export function bookImported(rooms: Room[]): void {
  rooms.forEach(markAll);
}

export function lookAll(rooms: Room[]): boolean {
  return rooms.every(look);
}

export function count(rooms: Room[]): number {
  return rooms.reduce(tally, 0);
}

function tally(n: number, r: Room): number {
  r.booked = false;
  return n + 1;
}
"#,
    )
    .unwrap();
    fs::write(
        dir.path().join("z.ts"),
        "import type { Room } from \"./a.ts\";\n\nexport function markAll(r: Room): void {\n  r.booked = true;\n}\n",
    )
    .unwrap();
    let program = extract_ts(dir.path()).unwrap_or_else(|e| panic!("{e:?}"));
    let mutated = |name: &str| function(&program, "a.ts", name).params[0].mutated;
    for name in ["command", "base", "reversed", "rest", "words", "lookAll"] {
        assert!(!mutated(name), "{name}");
    }
    for name in ["bookAll", "bookSome", "bookImported", "count"] {
        assert!(mutated(name), "{name}");
    }
    let Some(Item::Class(text)) = program.item("a.ts", "Text") else {
        panic!("no Text")
    };
    assert!(!text.methods[0].mutates_this);
    let Some(Item::Const(path)) = program.item("a.ts", "PATH") else {
        panic!("no PATH")
    };
    assert!(!path.mutated);
}

#[test]
fn flow_matches_its_snapshot() {
    let program = check_snapshot("flow");
    assert!(program.unsupported.is_empty(), "{:?}", program.unsupported);
    let throws = |name: &str| function(&program, "util.ts", name).throws;
    assert!(throws("load"), "readFileSync throws");
    assert!(!throws("safeLoad"), "the catch keeps it in");
    assert!(throws("strict"), "the catch throws again");
    assert!(throws("parseAll"), "JSON.parse throws");
    assert!(
        function(&program, "main.ts", "main").throws,
        "fs.writeFileSync"
    );
    let mutated = |name: &str| function(&program, "util.ts", name).params[0].mutated;
    assert!(mutated("fill") && mutated("rename") && !mutated("total"));
    let main = program.module("main.ts").unwrap();
    assert_eq!(main.statements.len(), 2);
    assert_eq!(main.imports[2].file.as_deref(), Some("util.ts"));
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
        "non-.ts script",
        "import from a package",
        "enum",
        "namespace",
        "async function",
        "constructor parameter property",
        "accessor",
        "export list",
    ] {
        assert!(found.contains(&construct), "{construct}: {found:?}");
    }
}

/// An unnamed default function or class (`export default function () {}`,
/// `export default class {}`; issue #101, Argus's note 2 on PR #100's third
/// review) is listed as `export default` like a named one, not a crash of
/// the frontend: it is the item `default`, and a default class extending
/// `Error` keeps its error chain.
#[test]
fn an_unnamed_default_function_or_class_is_listed_not_a_crash() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    fs::create_dir(&src).unwrap();
    for (file, text) in [
        (
            "other.ts",
            "export default function (s: number): number {\n  return s + 1;\n}\n",
        ),
        (
            "klass.ts",
            "export default class {\n  n: number;\n  constructor(n: number) {\n    this.n = n;\n  }\n}\n",
        ),
        (
            "errk.ts",
            "export default class extends Error {\n  constructor(m: string) {\n    super(m);\n  }\n}\n",
        ),
    ] {
        fs::write(src.join(file), text).unwrap();
    }
    let program = extract_ts(&src).unwrap_or_else(|e| panic!("{e:?}"));
    let defaults: Vec<(&str, u32)> = program
        .unsupported
        .iter()
        .filter(|u| u.construct == "export default")
        .map(|u| (u.file.as_str(), u.line))
        .collect();
    assert_eq!(
        defaults,
        [("errk.ts", 1), ("klass.ts", 1), ("other.ts", 1)],
        "{:?}",
        program.unsupported
    );
    assert_eq!(function(&program, "other.ts", "default").params.len(), 1);
    for (file, chain) in [("klass.ts", &[][..]), ("errk.ts", &["default", "Error"])] {
        match program.item(file, "default") {
            Some(Item::Class(c)) => assert_eq!(c.error_chain, chain, "{file}"),
            other => panic!("{file}: {other:?}"),
        }
    }
}

/// A type and a value of one name are one symbol to the checker (issue
/// #144): the interface keeps its name where it is used, the function's
/// own type is no interface, and the value is judged by its declaration.
#[test]
fn a_type_and_a_value_of_one_name_are_read_apart() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("a.ts"),
        "export interface Point { x: number }\n\
         export function Point(x: number): Point { return { x }; }\n\
         export const made: Point = Point(1);\n\
         export const make = Point;\n\
         export interface Seen { n: number }\n\
         export const Seen = new Set<string>();\n\
         export function see(s: string): Seen { Seen.add(s); return { n: Seen.size }; }\n",
    )
    .unwrap();
    let program = extract_ts(dir.path()).unwrap_or_else(|e| panic!("{e:?}"));
    assert!(program.unsupported.is_empty(), "{:?}", program.unsupported);
    let items = &program.modules[0].items;
    let names: Vec<(&str, bool)> = items.iter().map(|i| (i.name(), i.is_type())).collect();
    assert_eq!(
        names,
        [
            ("Point", true),
            ("Point", false),
            ("made", false),
            ("make", false),
            ("Seen", true),
            ("Seen", false),
            ("see", false)
        ]
    );
    let named = |name: &str| Type::Named {
        name: name.into(),
        file: "a.ts".into(),
        args: Vec::new(),
    };
    let value = |at: usize| match &items[at] {
        Item::Const(c) => c,
        other => panic!("{other:?}"),
    };
    let returns = |at: usize| match &items[at] {
        Item::Function(f) => &f.returns,
        other => panic!("{other:?}"),
    };
    assert_eq!(*returns(1), named("Point"));
    assert_eq!(value(2).ty, named("Point"));
    let Type::Function { returns: made, .. } = &value(3).ty else {
        panic!("{:?}", value(3).ty)
    };
    assert_eq!(**made, named("Point"));
    assert_eq!(*returns(6), named("Seen"));
    // `see` changes the constant that shares its name with the interface.
    assert!(value(5).mutated);
}

/// A type declared in a function, a block or a namespace is no item of the
/// module (issue #148): it is written out where it is used, also next to an
/// item of its name, and a class of a function is only named.
#[test]
fn a_type_that_is_no_item_is_written_out() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("a.ts"),
        "export interface Row { id: string }\n\
         export function rows() {\n  interface Row { n: number; next?: Row }\n  \
         const out: Row[] = [{ n: 1 }];\n  return out;\n}\n\
         export function kind(up: boolean) {\n  type Kind = \"x\" | \"y\";\n  \
         const k: Kind = up ? \"x\" : \"y\";\n  return k;\n}\n\
         export function boxed() {\n  class Box { v = 1; }\n  return new Box();\n}\n\
         export function top(): Row { return { id: \"\" }; }\n\
         export namespace util { export type Id = string | number }\n\
         export function id(x: util.Id): util.Id { return x; }\n",
    )
    .unwrap();
    let program = extract_ts(dir.path()).unwrap_or_else(|e| panic!("{e:?}"));
    let returns = |name: &str| serde_json::to_value(&function(&program, "a.ts", name).returns);
    let returns = |name: &str| returns(name).unwrap();
    let number = serde_json::json!({"kind": "number"});
    let string = serde_json::json!({"kind": "string"});
    assert_eq!(
        returns("rows"),
        serde_json::json!({"kind": "array", "element": {"kind": "object", "fields": [
            {"name": "n", "ty": number, "optional": false, "readonly": false},
            {"name": "next", "ty": {"kind": "other", "text": "Row"}, "optional": true, "readonly": false},
        ]}})
    );
    assert_eq!(
        returns("kind"),
        serde_json::json!({"kind": "union", "types": [
            {"kind": "literal", "value": "x"}, {"kind": "literal", "value": "y"}
        ]})
    );
    assert_eq!(
        returns("boxed"),
        serde_json::json!({"kind": "other", "text": "Box"})
    );
    assert_eq!(
        returns("top"),
        serde_json::json!({"kind": "named", "name": "Row", "file": "a.ts", "args": []})
    );
    assert_eq!(
        returns("id"),
        serde_json::json!({"kind": "union", "types": [string, number]})
    );
}

/// An object type with an index signature alone is a dictionary, also as an
/// interface and as a named `Record` (issue #149); an interface with a call
/// signature alone is a function. With fields next to it, the fields are
/// read as before and the signature is reported.
#[test]
fn index_and_call_signatures_are_dictionaries_and_functions() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("a.ts"),
        "export type Counts = Record<string, number>;\n\
         export type Kind = \"a\" | \"b\";\n\
         export type ByKind = Record<Kind, number>;\n\
         export type Lines = { [word: string]: number[] };\n\
         export interface Table<T> { [key: string]: T }\n\
         export interface Names { [id: number]: string }\n\
         export interface Compare { (a: string, b: string): number }\n\
         export interface Empty {}\n\
         export interface Both { total: number; [key: string]: number }\n\
         export function size(o: { [k: string]: boolean }): number { return Object.keys(o).length; }\n",
    )
    .unwrap();
    let program = extract_ts(dir.path()).unwrap_or_else(|e| panic!("{e:?}"));
    let alias = |name: &str| match program.item("a.ts", name) {
        Some(Item::TypeAlias(a)) => (a.type_params.clone(), serde_json::to_value(&a.ty).unwrap()),
        other => panic!("{name}: {other:?}"),
    };
    let number = serde_json::json!({"kind": "number"});
    let string = serde_json::json!({"kind": "string"});
    let record = |key: &serde_json::Value, value: serde_json::Value| serde_json::json!({"kind": "record", "key": key, "value": value});
    let kind = serde_json::json!({"kind": "named", "name": "Kind", "file": "a.ts", "args": []});
    let none: Vec<String> = Vec::new();
    assert_eq!(
        alias("Counts"),
        (none.clone(), record(&string, number.clone()))
    );
    assert_eq!(
        alias("ByKind"),
        (none.clone(), record(&kind, number.clone()))
    );
    assert_eq!(
        alias("Lines"),
        (
            none.clone(),
            record(
                &string,
                serde_json::json!({"kind": "array", "element": number})
            )
        )
    );
    assert_eq!(
        alias("Table"),
        (
            vec!["T".to_string()],
            record(
                &string,
                serde_json::json!({"kind": "type_param", "name": "T"})
            )
        )
    );
    assert_eq!(
        alias("Names"),
        (none.clone(), record(&number, string.clone()))
    );
    let (_, compare) = alias("Compare");
    assert_eq!(compare["kind"], "function");
    assert_eq!(compare["params"][1]["ty"], string);
    assert_eq!(compare["returns"], number);
    let size = function(&program, "a.ts", "size");
    assert_eq!(
        serde_json::to_value(&size.params[0].ty).unwrap(),
        record(&string, serde_json::json!({"kind": "boolean"}))
    );
    for (name, fields) in [("Empty", 0), ("Both", 1)] {
        let Some(Item::Interface(i)) = program.item("a.ts", name) else {
            panic!("{name}")
        };
        assert_eq!(i.fields.len(), fields, "{name}");
    }
    let marks: Vec<(u32, &str)> = program
        .unsupported
        .iter()
        .map(|u| (u.line, u.construct.as_str()))
        .collect();
    assert_eq!(marks, [(9, "interface member other than a property")]);
}

/// A class member's name is the one the program sees (issue #147).
#[test]
fn literal_member_names_are_read_by_their_value() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("a.ts"),
        "export class Head {\n  \"content-type\" = \"x\";\n  'plain' = 1;\n  0x10 = 2;\n  \
         [\"computed\"] = 3;\n  #secret = 4;\n  \"say hi\"(): number { return this.#secret; }\n}\n",
    )
    .unwrap();
    let program = extract_ts(dir.path()).unwrap_or_else(|e| panic!("{e:?}"));
    let Some(Item::Class(class)) = program.item("a.ts", "Head") else {
        panic!("no Head")
    };
    let fields: Vec<(&str, bool)> = class
        .fields
        .iter()
        .map(|f| (f.name.as_str(), f.private))
        .collect();
    assert_eq!(
        fields,
        [
            ("content-type", false),
            ("plain", false),
            ("16", false),
            ("computed", false),
            ("secret", true)
        ]
    );
    assert_eq!(class.methods[0].function.name, "say hi");
}

/// Issue #141: a type that holds itself through `Partial`, `Pick` or `Omit`
/// ran the frontend out of stack (zod and typeorm both have one). It is
/// written out once and only named inside itself, and the rest is read.
#[test]
fn a_type_that_holds_itself_is_named_inside_itself() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    fs::create_dir(&src).unwrap();
    fs::write(
        src.join("a.ts"),
        "export interface Options { depth: number; nested?: Partial<Options> }\nexport interface Item { id: number; parent: Omit<Item, \"id\"> | null }\nexport interface A { n: number; b: Pick<B, \"a\"> }\nexport interface B { a: Readonly<A>; s: string }\nexport function twice(n: number): number {\n  return n * 2;\n}\n",
    )
    .unwrap();
    let program = extract_ts(&src).unwrap_or_else(|e| panic!("{e:?}"));
    let field = |name: &str, at: usize| {
        let item = serde_json::to_value(program.item("a.ts", name).unwrap()).unwrap();
        item["fields"][at]["ty"].clone()
    };
    let number = serde_json::json!({"kind": "number"});
    let named = |text: &str| serde_json::json!({"kind": "other", "text": text});
    let object = |fields: &[(&str, &serde_json::Value, bool)]| {
        let fields: Vec<_> = fields
            .iter()
            .map(|(name, ty, optional)| {
                serde_json::json!({"name": name, "ty": ty, "optional": optional, "readonly": false})
            })
            .collect();
        serde_json::json!({"kind": "object", "fields": fields})
    };
    assert_eq!(
        field("Options", 1),
        object(&[
            ("depth", &number, true),
            ("nested", &named("Partial<Options>"), true)
        ])
    );
    let parent = field("Item", 1);
    assert_eq!(parent["kind"], "union", "{parent}");
    let inner = &parent["types"][0]["fields"][0];
    assert_eq!(inner["name"], "parent", "{parent}");
    assert_eq!(
        inner["ty"]["types"],
        serde_json::json!([named("Omit<Item, \"id\">"), {"kind": "null"}]),
        "{parent}"
    );
    let through = &field("A", 1)["fields"][0]["ty"];
    assert_eq!(through["fields"][0]["ty"], number, "{through}");
    assert_eq!(
        through["fields"][1]["ty"],
        named("Pick<B, \"a\">"),
        "{through}"
    );
    assert_eq!(function(&program, "a.ts", "twice").params.len(), 1);
}

/// Two fields that each hold the next type double what is written at every
/// level: 20 levels were 481 MB. Past the limit a type is only named.
#[test]
fn types_that_double_at_every_level_are_cut() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    fs::create_dir(&src).unwrap();
    let mut text = String::new();
    for i in 0..20 {
        let next = i + 1;
        text +=
            &format!("export interface D{i} {{ l?: Partial<D{next}>; r?: Readonly<D{next}> }}\n");
    }
    text += "export interface D20 { n: number }\nexport function twice(n: number): number {\n  return n * 2;\n}\n";
    fs::write(src.join("a.ts"), text).unwrap();
    let program = extract_ts(&src).unwrap_or_else(|e| panic!("{e:?}"));
    let json = serde_json::to_string(&program).unwrap();
    assert!(json.len() < 32 << 20, "{} bytes", json.len());
    assert!(json.contains("\"text\":\"Partial<D"), "nothing was cut");
    assert_eq!(function(&program, "a.ts", "twice").params.len(), 1);
}

/// A type as TypeScript writes it, short: `@Row` is a named type and
/// `!text` one that was not read.
fn shown(ty: &Type) -> String {
    let all = |types: &[Type]| types.iter().map(shown).collect::<Vec<_>>();
    match ty {
        Type::Object { fields } => {
            let fields: Vec<String> = fields
                .iter()
                .map(|f| format!("{}: {}", f.name, shown(&f.ty)))
                .collect();
            format!("{{{}}}", fields.join(", "))
        }
        Type::Union { types } => all(types).join(" | "),
        Type::Tuple { elements } => format!("[{}]", all(elements).join(", ")),
        Type::Array { element } => format!("{}[]", shown(element)),
        Type::Record { key, value } => format!("Record<{}, {}>", shown(key), shown(value)),
        Type::Map { key, value } => format!("Map<{}, {}>", shown(key), shown(value)),
        Type::Function {
            params, returns, ..
        } => {
            let params: Vec<String> = params.iter().map(|p| shown(&p.ty)).collect();
            format!("({}) => {}", params.join(", "), shown(returns))
        }
        Type::Named { name, args, .. } if args.is_empty() => format!("@{name}"),
        Type::Named { name, args, .. } => format!("@{name}<{}>", all(args).join(", ")),
        Type::TypeParam { name } => name.clone(),
        Type::Other { text } => format!("!{text}"),
        Type::Literal { value } => value.to_string(),
        other => serde_json::to_value(other).unwrap()["kind"]
            .as_str()
            .unwrap()
            .to_string(),
    }
}

/// Names, each with its type as [`shown`] gives it.
type Shown = Vec<(String, String)>;

/// The types of the aliases, interfaces (their fields) and functions (what
/// they return) of the source `text`, by name, and the constructs listed as
/// unsupported.
fn types_of(text: &str) -> (Shown, Vec<(u32, String)>) {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("a.ts"), text).unwrap();
    let program = extract_ts(dir.path()).unwrap_or_else(|e| panic!("{e:?}"));
    let types = program.modules[0]
        .items
        .iter()
        .filter_map(|item| match item {
            Item::TypeAlias(a) => Some((a.name.clone(), shown(&a.ty))),
            Item::Interface(i) => {
                let fields = i.fields.clone();
                Some((i.name.clone(), shown(&Type::Object { fields })))
            }
            Item::Function(f) => Some((f.name.clone(), shown(&f.returns))),
            _ => None,
        })
        .collect();
    let unsupported = program
        .unsupported
        .iter()
        .map(|u| (u.line, u.construct.clone()))
        .collect();
    (types, unsupported)
}

fn owned(types: &[(&str, &str)]) -> Shown {
    types
        .iter()
        .map(|(name, ty)| (name.to_string(), ty.to_string()))
        .collect()
}

/// The annotation of a member says `T`; what an instantiated generic or a
/// mapped type makes of it is the checker's to say. `Out` had its two
/// fields the wrong way round.
#[test]
fn type_arguments_reach_the_members_of_types_written_out() {
    let (types, _) = types_of(
        "export namespace util { export interface Pair<A, B> { a: A; b: B } export interface Box<T> { v: T; o?: T | null } }
export type Out<A, B> = util.Pair<B, A>;
export type Many<T> = util.Box<T[]>;
export type Shape = { k: \"a\"; r: number } | { k: \"b\"; s: string };
export interface Base<T> { at: T; list: T[]; shape: Shape | null }
export interface Opts extends Base<number> { own: string }
export type Picked = Pick<Base<string>, \"at\" | \"shape\">;
type Flags<T> = { [K in keyof T]: boolean };
export function flags() { const f = {} as { v: Flags<Base<string>>[\"at\"]; all: Record<\"x\", Pick<Shape, \"k\">> }; return f; }
export function inner(n: number) { interface Row<T> { v: T; next?: Row<T> } const r: Row<number> = { v: n }; return r; }
",
    );
    let expect = owned(&[
        ("Out", "{a: B, b: A}"),
        ("Many", "{v: T[], o: null | T[]}"),
        ("Shape", "{k: \"a\", r: number} | {k: \"b\", s: string}"),
        // Where the annotation still says it, it keeps the names it uses.
        ("Base", "{at: T, list: T[], shape: @Shape | null}"),
        (
            "Opts",
            "{own: string, at: number, list: number[], shape: @Shape | null}",
        ),
        ("Picked", "{at: string, shape: @Shape | null}"),
        ("Flags", "{}"),
        (
            "flags",
            "{v: boolean, all: Record<\"x\", {k: \"a\" | \"b\"}>}",
        ),
        ("inner", "{v: number, next: !Row<number>}"),
    ]);
    assert_eq!(types, expect);
}

/// A member that must not be there (`host?: never`) is only `undefined` to
/// the checker, and the annotation still says the same. Members whose type
/// is `null`, `void` or `undefined` alone keep theirs as well.
#[test]
fn a_member_that_must_not_be_there_keeps_its_annotation() {
    let (types, unsupported) = types_of(
        r#"export interface Url { url: string; host?: never; gone: never }
export type Outcome<T> =
  | { success: true; data: T; error?: never }
  | { success: false; error: string; data?: never };
export interface Alone { a: null; b?: null; c: void; d?: void; e: undefined; f?: undefined }
export function local(n: number) {
  interface Row { ok: number; no?: never }
  const row: Row = { ok: n };
  return row;
}
"#,
    );
    assert!(unsupported.is_empty(), "{unsupported:?}");
    let expect = owned(&[
        ("Url", "{url: string, host: never, gone: never}"),
        (
            "Outcome",
            "{success: true, data: T, error: never} | {success: false, error: string, data: never}",
        ),
        (
            "Alone",
            "{a: null, b: null, c: void, d: void, e: undefined, f: undefined}",
        ),
        ("local", "{ok: number, no: never}"),
    ]);
    assert_eq!(types, expect);
}

/// A mapped type that adds `undefined` to a member changes its type. Only
/// the `undefined` of a `?` says nothing new.
#[test]
fn undefined_that_a_mapped_type_adds_is_kept() {
    let (types, _) = types_of(
        r#"interface Raw { name: string; n: number; maybe?: string; either: string | undefined }
export type Row = { [K in keyof Raw]: Raw[K] | undefined };
export type Some = Partial<Raw>;
export type All = Required<Raw>;
"#,
    );
    let expect = owned(&[
        (
            "Raw",
            "{name: string, n: number, maybe: string, either: string | undefined}",
        ),
        (
            "Row",
            "{name: undefined | string, n: undefined | number, maybe: string, either: string | undefined}",
        ),
        // Every member is optional: `undefined` is said by that.
        (
            "Some",
            "{name: string, n: number, maybe: string, either: string}",
        ),
        (
            "All",
            "{name: string, n: number, maybe: string, either: string | undefined}",
        ),
    ]);
    assert_eq!(types, expect);
}

/// A type that is two kinds of thing at once has no Rust type: the reason
/// is told instead of the part that has one.
#[test]
fn signatures_beside_other_members_are_told_not_dropped() {
    let (types, unsupported) = types_of(
        "export type Stats = { total: number; [key: string]: number };
export type Two = { [k: string]: string | number; [n: number]: string };
export interface Dict { [k: string]: number }
export interface More extends Dict { x: number }
export interface Own { x: number; [k: string]: number }
export function unnamed(s: string): { a: string; [key: string]: string } { return { a: s }; }
export function inner() { interface L { total: number; [k: string]: number } const l: L = { total: 1 }; return l; }
export type Shape = { k: \"a\"; r: number } | { k: \"b\"; s: string };
export interface ByName { [name: string]: Shape | undefined }
export interface Mapper { <T>(x: T): T }
export interface Both { (a: number): number; [key: string]: number }
export interface Make { new (a: number): Date }
export interface Plain { (a: number): string }
",
    );
    let expect = owned(&[
        ("Stats", "!Stats (an index signature beside properties)"),
        ("Two", "!Two (an index signature beside another)"),
        ("Dict", "Record<string, number>"),
        ("More", "{x: number}"),
        ("Own", "{x: number}"),
        ("unnamed", "!{ [key: string]: string; a: string; }"),
        ("inner", "!L (an index signature beside properties)"),
        ("Shape", "{k: \"a\", r: number} | {k: \"b\", s: string}"),
        // The value keeps its name, as in a `Record`.
        ("ByName", "Record<string, @Shape | undefined>"),
        ("Mapper", "!Mapper (a call signature with type parameters)"),
        (
            "Both",
            "!Both (a call or construct signature beside other members)",
        ),
        ("Make", "!Make (a construct signature)"),
        ("Plain", "(number) => string"),
    ]);
    assert_eq!(types, expect);
    assert_eq!(
        unsupported,
        [
            (4, "index signature of an extended interface".to_string()),
            (5, "interface member other than a property".to_string()),
        ]
    );
}

/// A type declared in a function that holds itself ends at itself, whatever
/// it is made of. The function type ran node out of memory (issue #168).
#[test]
fn local_types_that_hold_themselves_end_at_themselves() {
    let (types, _) = types_of(
        "export function tree(x: unknown) { interface Tree { [name: string]: Tree } return x as Tree; }
export function json(x: unknown) { type J = string | J[] | { [k: string]: J }; return x as J; }
export function pairs(x: unknown) { interface P { [k: string]: [P, P] } return x as P; }
export function step(n: number) { type Step = (next: Step) => Step; const t: Step = (a) => a; return t; }
export function two(x: unknown) { interface T { (a: T, b: T): void } return x as T; }
",
    );
    let expect = owned(&[
        ("tree", "Record<string, !Tree>"),
        ("json", "string | !J[] | Record<string, !J>"),
        ("pairs", "Record<string, [!P, !P]>"),
        ("step", "(!Step) => !Step"),
        ("two", "(!T, !T) => void"),
    ]);
    assert_eq!(types, expect);
}

/// Types that double at every level are cut whatever they are made of, and
/// so are deep ones before the JSON is too deep to read; the ordinary types
/// after them are read (issue #168).
#[test]
fn growing_types_are_cut_and_the_ones_after_them_are_read() {
    for next in [
        "[T, T]",
        "Map<T, T>",
        "(a: T) => T",
        "{ a: T; b: T }",
        "{ a: T | null }",
    ] {
        let mut text = String::from("export function f(x: unknown) {\n type T0 = { n: number };\n");
        for i in 0..24 {
            let line = next.replace('T', &format!("T{i}"));
            text += &format!(" type T{} = {line};\n", i + 1);
        }
        text += " return x as T24;\n}\nexport type Point = { x: number; y: number };\nexport type Date = { z: number };\nexport function g(): Date { return { z: 1 }; }\n";
        let (types, _) = types_of(&text);
        assert!(types[0].1.contains('!'), "{next}: nothing was cut");
        assert!(types[0].1.len() < 16 << 20, "{next}: {}", types[0].1.len());
        let expect = owned(&[
            ("Point", "{x: number, y: number}"),
            ("Date", "{z: number}"),
            ("g", "@Date"),
        ]);
        assert_eq!(types[1..], expect, "{next}");
    }
}

/// The rules know the library's `Date` by its text.
#[test]
fn a_date_of_the_project_is_not_the_librarys() {
    let (types, _) = types_of(
        "export function own() { class Date { constructor(readonly y: number) {} } return new Date(3); }
export function library() { return new Date(3); }
export function circle(x: unknown) { interface Date { self: Date } return x as Date; }
export function either<T>(x: T) { type Date = T extends string ? 1 : 2; return x as unknown as Date; }
",
    );
    let expect = owned(&[
        ("own", "!Date (of the project)"),
        ("library", "!Date"),
        ("circle", "{self: !Date (of the project)}"),
        ("either", "!Date (of the project)"),
    ]);
    assert_eq!(types, expect);
}

/// Half a character in a member name is JSON nobody reads; the name is
/// listed and written as the source has it. And a type of an imported
/// name does not hide the import.
#[test]
fn half_characters_and_types_before_an_import_do_not_hide_the_rest() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("a.ts"),
        "type unlinkSync = string;\nimport { unlinkSync } from \"node:fs\";\nexport class A { \"\\uD800\" = 1; \"ok-name\" = 2; }\nexport interface B { \"\\uDC00x\": number }\nexport function rm(path: string): void { unlinkSync(path); }\n",
    )
    .unwrap();
    let program = extract_ts(dir.path()).unwrap_or_else(|e| panic!("{e:?}"));
    let Some(Item::Class(a)) = program.item("a.ts", "A") else {
        panic!("{program:?}");
    };
    let names: Vec<&str> = a.fields.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(names, ["\"\\uD800\"", "ok-name"]);
    let unsupported: Vec<(u32, &str)> = program
        .unsupported
        .iter()
        .map(|u| (u.line, u.construct.as_str()))
        .collect();
    assert_eq!(
        unsupported,
        [
            (3, "member name with half a character"),
            (4, "member name with half a character"),
            (5, "file operation outside the v1 range (unlinkSync)"),
        ]
    );
}

/// The IR of a project of one file, `main.ts`.
fn read_main(text: &str) -> rustport::ir::Program {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    fs::create_dir(&src).unwrap();
    fs::write(src.join("main.ts"), text).unwrap();
    extract_ts(&src).unwrap_or_else(|e| panic!("{e:?}"))
}

/// The constants of `main.ts`: name, type, `mutated`, `in_order`.
fn constants(program: &rustport::ir::Program) -> Vec<(String, Type, bool, bool)> {
    let consts = program.modules[0].items.iter().filter_map(|i| match i {
        Item::Const(c) => Some((c.name.clone(), c.ty.clone(), c.mutated, c.in_order)),
        _ => None,
    });
    consts.collect()
}

/// Issue #155: a top-level `let` or `var` is a constant, state when
/// something assigns it (each way there is to), and `undefined` until then
/// without a first value.
#[test]
fn top_level_lets_are_constants_and_state_when_assigned() {
    let text = "let plain = 1;\nlet set = 1;\nlet added = 1;\nlet counted = 1;\nlet swapped = 1;\nlet looped = \"\";\nlet held: number[] = [];\nlet late: string;\nlet maybe: string | undefined;\nvar old = true;\nlet arrow = (n: number) => n + 1;\nlet other = (n: number) => n + 1;\nexport function change(): void {\n  let plain = 3;\n  plain = 4;\n  set = 2;\n  added += 2;\n  counted++;\n  [swapped] = [2];\n  for (looped of [\"a\"]) held.push(1);\n  late = \"x\";\n  other = arrow;\n}\n";
    let program = read_main(text);
    assert!(program.unsupported.is_empty(), "{:?}", program.unsupported);
    let number = || Type::Number;
    let late = || Type::Union {
        types: vec![Type::String, Type::Undefined],
    };
    let maybe = Type::Union {
        types: vec![Type::Undefined, Type::String],
    };
    let found = constants(&program);
    let function = found.iter().find(|c| c.0 == "other").unwrap().1.clone();
    assert!(matches!(function, Type::Function { .. }), "{function:?}");
    let numbers = Type::Array {
        element: Box::new(Type::Number),
    };
    let expect = [
        ("plain", number(), false),
        ("set", number(), true),
        ("added", number(), true),
        ("counted", number(), true),
        ("swapped", number(), true),
        ("looped", Type::String, true),
        ("held", numbers, true),
        ("late", late(), true),
        // Never assigned: still `undefined`, which its type says already.
        ("maybe", maybe, false),
        ("old", Type::Boolean, false),
        ("other", function, true),
    ];
    let expect: Vec<_> = expect
        .into_iter()
        .map(|(name, ty, mutated)| (name.to_string(), ty, mutated, false))
        .collect();
    assert_eq!(found, expect);
    // Assigned nowhere, a function in a `let` is that function.
    assert_eq!(
        function_of(&program, "arrow").params[0].ty,
        Type::Number,
        "{program:?}"
    );
}

fn function_of<'a>(program: &'a rustport::ir::Program, name: &str) -> &'a rustport::ir::Function {
    function(program, "main.ts", name)
}

/// A top-level destructuring gives a constant for each name it binds, and
/// `undefined` where the checker does not say a value may be missing.
#[test]
fn top_level_destructuring_binds_a_constant_for_each_name() {
    let text = "interface Box { at: { x: number; y?: number }; tags: string[]; pair: [number, boolean] }\ndeclare function box(): Box;\nconst [first = \"x\", , third, ...more] = \"a b\".split(\" \");\nconst { at: { x, y: height = 2 }, tags: [tag], pair: [one, two], ...rest } = box();\nconst counts: Record<string, number> = { a: 1 };\nconst { a, b = 0 } = counts;\nlet [low, high] = [1, 2];\nconst { length } = \"abc\";\nconst { floor, max } = Math;\nexport function swap(): void {\n  [low, high] = [high, low];\n}\n";
    let program = read_main(text);
    let missing = |ty: Type| Type::Union {
        types: vec![ty, Type::Undefined],
    };
    let text_of = |i: &Item| serde_json::to_value(i).unwrap();
    let rest = program.item("main.ts", "rest").map(text_of).unwrap();
    assert_eq!(rest["ty"]["kind"], "object", "{rest}");
    assert_eq!(rest["ty"]["fields"], serde_json::json!([]), "{rest}");
    let found: Vec<_> = constants(&program)
        .into_iter()
        .filter(|c| c.0 != "rest" && c.0 != "counts")
        .map(|(name, ty, mutated, _)| (name, ty, mutated))
        .collect();
    let strings = Type::Array {
        element: Box::new(Type::String),
    };
    let expect = [
        ("first", Type::String, false),
        ("third", missing(Type::String), false),
        ("more", strings, false),
        ("x", Type::Number, false),
        ("height", Type::Number, false),
        ("tag", missing(Type::String), false),
        // A tuple (`[1, 2]` below is one too) has its elements.
        ("one", Type::Number, false),
        ("two", Type::Boolean, false),
        ("a", missing(Type::Number), false),
        ("b", Type::Number, false),
        ("low", Type::Number, true),
        ("high", Type::Number, true),
        ("length", Type::Number, false),
    ]
    .map(|(name, ty, mutated)| (name.to_string(), ty, mutated));
    assert_eq!(found, expect);
    let pattern = |name: &str| match program.item("main.ts", name) {
        Some(Item::Const(c)) => c.pattern.clone(),
        other => panic!("{name}: {other:?}"),
    };
    assert_eq!(pattern("third"), ["first", "third", "more"]);
    assert_eq!(
        pattern("rest"),
        ["x", "height", "tag", "one", "two", "rest"]
    );
    // One name needs no list.
    assert!(pattern("length").is_empty());
    // `floor` is the runtime's function under another name.
    assert!(program.item("main.ts", "floor").is_none());
    assert_eq!(
        program.notes,
        [
            "main.ts:9: floor, max: 런타임 함수를 꺼낸 이름이라 상수로 두지 않습니다. 쓰는 자리에서 그 함수를 부릅니다"
        ]
    );
    assert_eq!(program.unsupported.len(), 1, "{:?}", program.unsupported);
    assert_eq!(program.unsupported[0].construct, "overload signature");
}

/// Declarations the rules have no place for are listed with their reason.
#[test]
fn top_level_variables_without_a_place_are_listed() {
    let program = read_main(
        "var twice = 1;\nvar twice = 2;\ndeclare let ambient: number;\nconst {} = { a: 1 };\nexport const ok = 1;\n",
    );
    let found: Vec<(u32, &str)> = program
        .unsupported
        .iter()
        .map(|u| (u.line, u.construct.as_str()))
        .collect();
    assert_eq!(
        found,
        [
            (1, "top-level var declared more than once"),
            (2, "top-level var declared more than once"),
            (3, "declare let or var"),
            (4, "top-level destructuring that binds no name"),
        ]
    );
    assert_eq!(constants(&program).len(), 1);
}

/// Issue #155: a first value that reads what the program changes, or does
/// something besides giving a value, is computed at its place; any other
/// is not.
#[test]
fn first_values_that_depend_on_when_they_run_are_computed_in_order() {
    let text = "import { readFileSync } from \"node:fs\";\nlet next = 1;\nconst table = new Map([[\"a\", 1]]);\nfunction pure(n: number): number {\n  const seen: number[] = [];\n  for (let i = 0; i < n; i++) seen.push(i);\n  return seen.length;\n}\nfunction take(): number {\n  return next++;\n}\nfunction through(): number {\n  return pure(take());\n}\nfunction strict(s: string): number {\n  if (s === \"\") throw new Error(\"empty\");\n  return s.length;\n}\nclass Quiet {\n  size = 1;\n}\nclass Loud {\n  constructor() {\n    console.log(\"made\");\n  }\n}\nconst quiet1 = pure(3) + (table.get(\"a\") ?? 0);\nconst quiet2 = [3, 1].map((x) => x * 2).sort();\nconst quiet3 = new Quiet();\nconst quiet4 = { next: 1 };\nconst timed1 = next;\nconst timed2 = through();\nconst timed3 = readFileSync(\"a\", \"utf8\");\nconst timed4 = strict(\"a\");\nconst timed5 = new Loud();\nconst timed6 = Math.random();\nconst timed7 = { next };\nconst [timed8, timed9] = [take(), 1];\nconst after = timed2 + 1;\n";
    let program = read_main(text);
    let order: Vec<(String, bool)> = constants(&program)
        .into_iter()
        .map(|(name, _, _, in_order)| (name, in_order))
        .collect();
    let expect = [
        ("next", false),
        ("table", false),
        ("quiet1", false),
        ("quiet2", false),
        ("quiet3", false),
        ("quiet4", false),
        ("timed1", true),
        ("timed2", true),
        ("timed3", true),
        ("timed4", true),
        ("timed5", true),
        ("timed6", true),
        ("timed7", true),
        ("timed8", true),
        ("timed9", true),
        // Read after `timed2` is there, whenever it is read.
        ("after", false),
    ]
    .map(|(name, in_order)| (name.to_string(), in_order));
    assert_eq!(order, expect);
}

/// Issue #155: a function called only by the first value of a `let`, a
/// destructuring or one of its defaults runs when the program does, so
/// what it calls outside the v1 range is listed as such, as for a `const`.
#[test]
fn first_values_of_lets_and_patterns_reach_the_functions_they_call() {
    for value in [
        "const got = stamp();",
        "let got = stamp();",
        "var got = stamp();",
        "const { at } = stamp();",
        "const [got = stamp()] = [];",
        "const { a: { at } = stamp() } = {} as { a?: { at: number } };",
        "let got = { stamp };",
    ] {
        let program = read_main(&format!(
            "function stamp(): {{ at: number }} {{\n  return {{ at: Date.now() }};\n}}\n{value}\n"
        ));
        let found: Vec<(u32, &str)> = program
            .unsupported
            .iter()
            .map(|u| (u.line, u.construct.as_str()))
            .collect();
        assert_eq!(
            found,
            [(2, "local time outside the v1 range (Date.now)")],
            "{value}"
        );
        assert!(program.notes.is_empty(), "{value}: {:?}", program.notes);
    }
    // Called by nothing: a note only.
    let program = read_main(
        "function stamp(): { at: number } {\n  return { at: Date.now() };\n}\nlet got = 1;\n",
    );
    assert!(program.unsupported.is_empty(), "{:?}", program.unsupported);
    assert_eq!(program.notes.len(), 1, "{:?}", program.notes);
}

/// Review of PR #215: a pattern on the left of an assignment changes what
/// its targets are members of, as `xs[0] = 1` does: swapped elements,
/// nested targets, defaults and the rest, and the variable of a loop.
#[test]
fn the_targets_of_a_pattern_are_changed() {
    let program = read_main(
        r#"const deck = [1, 2, 3];
const nested = [{ n: [1] }];
const still = [1, 2, 3];
function swap(xs: number[], i: number): void { [xs[i], xs[0]] = [xs[0], xs[i]]; }
function through(ys: number[]): void { swap(ys, 1); }
function named(from: { a: number }, to: { a: number }): void { ({ a: to.a } = from); }
function rest(xs: number[], out: { all: number[] }): void { [, ...out.all] = xs; }
function looped(xs: number[], box: { x: number }): void { for (box.x of xs) console.log(box.x); }
function local(xs: number[]): number { let a = 1, b = 2; [a, b] = [b, a]; return a + xs[0]; }
function shuffle(): void { [deck[0], deck[1]] = [deck[1], deck[0]]; }
function deep(xs: number[][]): void { [[nested[0].n[0] = 1]] = xs; }
"#,
    );
    let mutated: Vec<(String, bool)> = constants(&program)
        .into_iter()
        .map(|(name, _, mutated, _)| (name, mutated))
        .collect();
    let expect = [("deck", true), ("nested", true), ("still", false)];
    assert_eq!(mutated, expect.map(|(name, is)| (name.to_string(), is)));
    let changed = |name: &str| -> Vec<bool> {
        let function = function_of(&program, name);
        function.params.iter().map(|p| p.mutated).collect()
    };
    assert_eq!(changed("swap"), [true, false]);
    assert_eq!(changed("through"), [true]);
    assert_eq!(changed("named"), [false, true]);
    assert_eq!(changed("rest"), [false, true]);
    assert_eq!(changed("looped"), [false, true]);
    assert_eq!(changed("local"), [false]);
}

/// Review of PR #215: two top-level names for one object are two values in
/// Rust. When the object changes and both are used, the second is listed
/// and the first is state. Else both stay: nothing changes the object,
/// only one name of it is used, the names are of two of its parts, or the
/// change comes before there are two names.
#[test]
fn a_second_name_for_an_object_that_changes_is_refused() {
    for (text, kept, refused) in [
        (
            "interface Item { v: number; next: Item | null }
let head: Item = { v: 1, next: null };
let tail = head;
function push(v: number): void { const item: Item = { v, next: null }; tail.next = item; tail = item; }
function count(): number { let n = 0; for (let p: Item | null = head; p; p = p.next) n++; return n; }
push(2);
console.log(count());
",
            vec![("head", true)],
            vec![3],
        ),
        (
            "const store = { todos: [] as string[], name: \"s\" };
const { todos, name } = store;
function add(t: string): void { todos.push(t); }
add(name);
console.log(store.todos.length);
",
            vec![("store", true)],
            vec![2],
        ),
        // The first is the one that changes.
        (
            "const rooms = [{ n: 1 }];
const best = rooms.find((r) => r.n > 0) ?? rooms[0];
const last = [...rooms][0];
rooms[0].n = 2;
console.log(best.n, last.n);
",
            vec![("rooms", true)],
            vec![2, 3],
        ),
        // The same part of a value nothing else uses, through another name.
        (
            "const data = { rows: [1], cols: [1] };
const a = data.rows;
const b = a;
b.push(2);
console.log(a);
",
            vec![("data", true)],
            vec![2, 3],
        ),
        (
            "const base = { a: [1], n: 1 };
const same = base.a;
const n = base.n;
console.log(base, same, n);
",
            vec![("base", false), ("same", false), ("n", false)],
            vec![],
        ),
        (
            "const data = { rows: [1], cols: [1] };
const rows = data.rows;
const { cols } = data;
rows.push(2);
console.log(rows, cols);
",
            vec![("data", false), ("rows", true), ("cols", false)],
            vec![],
        ),
        (
            "const names = [\"b\", \"a\"];
const sorted = names.sort();
const copy = [...names];
const made = names.map((n) => ({ n }))[0];
copy.push(\"c\");
made.n = \"d\";
console.log(names, sorted, copy, made);
",
            vec![
                ("names", true),
                ("sorted", false),
                ("copy", true),
                ("made", true),
            ],
            vec![],
        ),
    ] {
        let program = read_main(text);
        let found = constants(&program);
        let names: Vec<(&str, bool)> = found
            .iter()
            .map(|(name, _, mutated, _)| (name.as_str(), *mutated))
            .collect();
        assert_eq!(names, kept, "{text}");
        let lines: Vec<u32> = program.unsupported.iter().map(|u| u.line).collect();
        assert_eq!(lines, refused, "{text}");
        for u in &program.unsupported {
            let construct = "second top-level name for an object that changes";
            assert_eq!(u.construct, construct, "{text}");
        }
    }
}

/// Review of PR #215: `const best = rows[0]` is a value of its own while
/// only `rows` changes (`rows.push(..)`), or what changed `rows[0]` ran
/// before there was a `best`; a change of the element itself is refused, by
/// whatever way it is reached.
#[test]
fn a_part_of_an_object_is_refused_only_when_the_part_changes() {
    let rows = "export interface Row { id: number; done: boolean; tags: string[]; next?: Row }
const rows: Row[] = [{ id: 1, done: false, tags: [] }, { id: 2, done: false, tags: [] }];
";
    let list = "export interface Row { id: number; done: boolean; next?: Row }
const head: Row = { id: 1, done: false, next: { id: 2, done: false } };
const second = head.next!;
";
    let changes_the_part = [
        "rows[0]!.done = true;",
        "for (const r of rows) r.done = true;",
        "rows.forEach((r) => { r.done = true; });",
        "Object.assign(rows[0]!, { done: true });",
        "rows.filter((r) => r.id > 0).forEach((r) => { r.done = true; });",
        "rows.map((r) => r).forEach((r) => { r.done = true; });",
        "for (const [, r] of rows.entries()) r.done = true;",
        "for (let i = 0; i < rows.length; i++) rows[i]!.done = true;",
        r#"rows[0]!.tags.push("x");"#,
        "const f = () => { const r = rows.find((x) => x.id === 1)!; r.done = true; }; f();",
        "function mark(r: Row): void { r.done = true; } mark(rows[0]!);",
        "function markAll(rs: Row[]): void { for (const r of rs) r.done = true; } markAll(rows);",
        "rows.forEach(finish); function finish(r: Row): void { r.done = true; }",
        r#"for (const { tags } of rows) tags.push("x");"#,
        "[rows[0]!.done] = [true];",
        "function g(): void { const [r] = rows; r!.done = true; } g();",
        "function h(): void { const all = rows; all[0]!.done = true; } h();",
        "function k(): void { const { [0]: r } = rows; r!.done = true; } k();",
        "rows.reduce((n, r) => { r.done = true; return n + 1; }, 0);",
        "rows.sort((a, b) => b.id - a.id)[0]!.done = true;",
        "rows.some((r) => (r.done = true));",
        "delete (rows[0] as Partial<Row>).done;",
    ];
    let changes_the_rows = [
        "rows.push({ id: 3, done: false, tags: [] });",
        "rows.length = 1;",
        "rows[0] = { id: 9, done: true, tags: [] };",
        "[rows[0], rows[1]] = [rows[1]!, rows[0]!];",
    ];
    let mut cases: Vec<(String, Vec<u32>, Vec<&str>)> = Vec::new();
    for change in changes_the_part {
        let text = format!(
            "{rows}const best = rows[0]!;\n{change}\nconsole.log(best.done, rows.length);\n"
        );
        cases.push((text, vec![3], vec![]));
    }
    for change in changes_the_rows {
        let text = format!(
            "{rows}const best = rows[0]!;\n{change}\nconsole.log(best.done, rows.length);\n"
        );
        cases.push((text, vec![], vec!["best"]));
    }
    // A name that moves along the object, or may be either.
    for change in [
        "function go(): void { let p: Row | undefined = head; while (p) { p.done = true; p = p.next; } } go();",
        "for (let p: Row | undefined = head; p; p = p.next) p.done = true;",
        "(process.argv.length > 2 ? head : head.next!).done = true;",
        "function go(): void { const p = head.next ?? head; p.done = true; } go();",
    ] {
        let text = format!("{list}{change}\nconsole.log(second.done, head.done);\n");
        cases.push((text, vec![3], vec![]));
    }
    // Above the second name, but kept to be run below it.
    for above in [
        "const hooks: (() => void)[] = []; hooks.push(() => { rows[0]!.done = true; });",
        r#"const commands = new Map<string, () => void>(); commands.set("done", () => { rows[0]!.done = true; });"#,
        "const seen = new Set<() => void>(); seen.add(() => { rows[0]!.done = true; });",
        "const hooks: (() => void)[] = []; hooks.unshift(() => { rows[0]!.done = true; });",
        "const hooks: (() => void)[] = [() => {}]; hooks.splice(0, 1, () => { rows[0]!.done = true; });",
        "const undo: (() => void)[] = []; for (const r of rows) undo.push(() => { r.done = true; });",
        "const undo: (() => void)[] = []; rows.forEach((r) => undo.push(() => { r.done = true; }));",
        "const undo: (() => void)[] = []; undo.push(...rows.map((r) => () => { r.done = true; }));",
        "rows.forEach(async (r) => { await null; r.done = true; });",
        "rows.reduce((run, r) => (r.id > 1 ? run : run), () => { rows[0]!.done = true; })();",
    ] {
        let text = format!(
            "{rows}{above}\nconst best = rows[0]!;\nconsole.log(best.done, rows.length);\n"
        );
        cases.push((text, vec![4], vec![]));
    }
    // What a method gives may be `best`, and it changes.
    for given in [
        "rows.shift()!",
        "rows.pop()!",
        "rows.splice(0, 1)[0]!",
        "rows.at(-1)!",
        "rows.values().next().value!",
        "rows.reduce((a, b) => (a.id > b.id ? a : b))",
        "rows.reduce((a: Row | null, b) => a ?? b, null)!",
    ] {
        let text = format!(
            "{rows}const best = rows[0]!;\nconst given = {given};\ngiven.done = true;\nconsole.log(best.done, rows.length);\n"
        );
        cases.push((text, vec![3, 4], vec![]));
    }
    for (text, refused, in_order) in [
        // Before there is a second name; the loop at the top level is over.
        // Taken out of the array, each has one name.
        (
            "export const queue = [{ id: 1, done: false }, { id: 2, done: false }];
const a = queue.shift()!;
const [b] = queue.splice(0, 1);
a.done = true;
queue.push({ id: 3, done: true });
console.log(a.done, b!.done, queue.length);
",
            vec![],
            vec!["a", "b"],
        ),
        (
            "export const base = { size: 1 };
const all = Object.assign(base, { size: 2 });
all.size += 1;
console.log(base.size, all.size);
",
            vec![2],
            vec![],
        ),
        (
            r#"export const nodes = new Map<string, { name: string; to: string[] }>();
for (const name of ["AA", "BB"]) nodes.set(name, { name, to: [] });
nodes.forEach((node) => { node.to.push("BB"); });
const start = nodes.get("AA")!;
function walk(at: { to: string[] }): number { return at.to.length + nodes.size; }
console.log(walk(start));
"#,
            vec![],
            vec!["start"],
        ),
        (
            "export const rows: { id: number }[] = [];
for (const id of [1, 2]) rows.push({ id });
rows.sort((a, b) => b.id - a.id);
const best = rows[0]!;
console.log(best.id, rows.length);
",
            vec![],
            vec!["best"],
        ),
        (
            "export const tasks = [{ id: 1 }];
const first = tasks[0]!;
function add(id: number): void { tasks.push({ id }); }
add(2);
console.log(first.id, tasks.length);
",
            vec![],
            vec!["first"],
        ),
        (
            r#"export const person = { age: 1, tags: ["a"] };
const tags = person.tags;
person.age += 1;
console.log(tags, person);
"#,
            vec![],
            vec!["tags"],
        ),
        (
            "export const root = { kids: [] as number[] };
root.kids.push(1);
const cwd = root;
console.log(root, cwd);
",
            vec![],
            vec!["cwd"],
        ),
        // Written above, run below.
        (
            "export const rows = [{ done: false }];
const finish = [() => { rows[0]!.done = true; }];
const best = rows[0]!;
finish[0]!();
console.log(best.done, rows.length);
",
            vec![3],
            vec!["finish"],
        ),
        // Line 2 is refused for itself: the kept function holds a copy of
        // `row` and changes it (issue #158).
        (
            "export const rows = [{ done: false }];
function later(row: { done: boolean }): () => void { return () => { row.done = true; }; }
const run = later(rows[0]!);
const best = rows[0]!;
run();
console.log(best.done, rows.length);
",
            vec![2, 4],
            vec!["run"],
        ),
        // Two names for the whole of it: any change is one of both.
        (
            "export const root = { size: 0 };
let cwd = root;
root.size = 1;
console.log(cwd.size, root.size);
",
            vec![2],
            vec![],
        ),
    ] {
        cases.push((text.to_string(), refused, in_order));
    }
    // One program: every case is a module of its own.
    let dir = tempfile::tempdir().unwrap();
    for (i, (text, ..)) in cases.iter().enumerate() {
        fs::write(dir.path().join(format!("case{i}.ts")), text).unwrap();
    }
    let program = extract_ts(dir.path()).unwrap_or_else(|e| panic!("{e:?}"));
    for (i, (text, refused, in_order)) in cases.iter().enumerate() {
        let file = format!("case{i}.ts");
        let found = program.unsupported.iter().filter(|u| u.file == file);
        let lines: Vec<u32> = found.map(|u| u.line).collect();
        assert_eq!(&lines, refused, "{text}");
        let items = &program.module(&file).unwrap().items;
        let computed_once: Vec<&str> = items
            .iter()
            .filter_map(|item| match item {
                Item::Const(c) if c.in_order => Some(c.name.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(&computed_once, in_order, "{text}");
    }
}

/// Review of PR #215: a function the code does not name (held by a
/// parameter or a local name, passed on as a value) is held by a constant.
/// One that prints is computed in order, so what runs a function of it is
/// too, once; a value that runs none, or none such, is not.
#[test]
fn values_a_given_function_computes_are_computed_in_order() {
    let program = read_main(
        r#"const handlers: Record<string, () => number> = { list: () => { console.log("list"); return 2; } };
function dispatch(table: Record<string, () => number>, name: string): number {
  const handler = table[name];
  return handler === undefined ? 1 : handler();
}
const code = dispatch(handlers, "list");
const steps = [{ run: () => { console.log("run"); return 1; } }];
const ran = steps.map((step) => step.run());
const printer = { print: (n: number) => { console.log(n); return n; } };
const { print } = printer;
const passed = [1].map(printer.print);
const taken = [1].map(print);
let hits = 0;
const hooks = { hit: (n: number) => { hits += n; return hits; } };
const hit = [1].map(hooks.hit);
const after = code + 1;
const pure = { twice: (n: number) => n * 2 };
const doubled = [1].map(pure.twice);
const order = ["b", "a"].sort((a, b) => (a < b ? -1 : 1));
function digits(text: string): number[] { return text.split("").map(Number); }
const split = digits(String(code));
const shown = ["a"].forEach(console.log);
"#,
    );
    let in_order: Vec<String> = constants(&program)
        .into_iter()
        .filter(|(.., in_order)| *in_order)
        .map(|(name, ..)| name)
        .collect();
    assert_eq!(
        in_order,
        [
            "handlers", "code", "steps", "ran", "printer", "passed", "taken", "hooks", "hit",
            "shown"
        ]
    );
}

/// Review of PR #215: the files a destructuring's first value and defaults
/// write are recorded with its names, whose value one function computes.
#[test]
fn the_file_calls_of_a_destructuring_are_recorded() {
    let program = read_main(
        r#"import { mkdirSync, writeFileSync } from "node:fs";
const [made, n] = [mkdirSync("d", { mode: 0o700 }), 1];
const { x = writeFileSync("x", "y") } = { x: undefined };
const [p, q] = [1, 2];
"#,
    );
    let calls: Vec<(&str, Vec<&str>)> = program.modules[0]
        .items
        .iter()
        .filter_map(|item| match item {
            Item::Const(c) => {
                let calls = c.file_modes.iter().map(|m| m.call.as_str()).collect();
                Some((c.name.as_str(), calls))
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        calls,
        [
            ("made", vec!["mkdirSync"]),
            ("n", vec!["mkdirSync"]),
            ("x", vec!["writeFileSync"]),
            ("p", vec![]),
            ("q", vec![]),
        ]
    );
}

#[test]
fn the_frontend_reads_nothing_outside_the_source_folder() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    fs::create_dir(&src).unwrap();
    fs::write(
        dir.path().join("outside.ts"),
        "export const SECRET_MARKER_7f3a = \"leak\";\n",
    )
    .unwrap();
    fs::write(
        src.join("main.ts"),
        "import { SECRET_MARKER_7f3a } from \"../outside.ts\";\nexport const copy: string = SECRET_MARKER_7f3a;\n",
    )
    .unwrap();
    let program = extract_ts(&src).unwrap_or_else(|e| panic!("{e:?}"));
    let text = serde_json::to_string(&program).unwrap();
    assert!(!text.contains("leak"), "{text}");
    assert!(
        program
            .unsupported
            .iter()
            .any(|u| u.construct == "import from outside the source folder"),
        "{:?}",
        program.unsupported
    );
}

#[test]
fn syntax_errors_stop_the_frontend() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("bad.ts"), "export function (: {\n").unwrap();
    let err = extract_ts(dir.path()).unwrap_err();
    assert!(
        err.message()
            .contains("TypeScript 프런트엔드가 소스를 읽지 못했습니다"),
        "{}",
        err.message()
    );
}

const CALLBACK_USES: &str = r#"type Fn = (n: number) => number;
const table: Record<string, (n: number) => number> = {};
const list: ((n: number) => number)[] = [];

function kept1(f: (n: number) => number): void { list.push(f); }
function kept2(f: (n: number) => number): void { table["x"] = f; }
function kept3(f: (n: number) => number): { g: (n: number) => number } { return { g: f }; }
function kept4(f: (n: number) => number): ((n: number) => number)[] { const all = [f]; return all; }
function kept5(f: (n: number) => number): (n: number) => number { const g = f; return g; }
function kept6(f: (n: number) => number): (n: number) => number { return function (n) { return f(n); }; }
function kept7(f: (n: number) => number): (n: number) => number { function inner(n: number): number { return f(n) + 1; } return inner; }
function kept8(f: (n: number) => number): void { kept1(f); }
function kept9(f?: (n: number) => number): (n: number) => number { return f ?? ((n) => n); }
function kept10(f: (n: number) => number): void { all(f); }
function kept11(f: (n: number) => number): void { useAlias(f); }
function kept12(f: (n: number) => number): void { const run = () => f(1); list.push(run); }
function kept13(f: (n: number) => number, on: boolean): void { let g: ((n: number) => number) | undefined; if (on) g = f; if (g) list.push(g); }
function kept14(f: (n: number) => number): boolean { return list.includes(f); }
function kept15(f: (n: number) => number): Job { return new Job(f); }

function called1(f: (n: number) => number): number { return f(1); }
function called2(f?: (n: number) => number): number { return f ? f(1) : 0; }
function called3(f?: (n: number) => number): number { return f?.(1) ?? 0; }
function called4(f: ((n: number) => number) | undefined): number { if (f === undefined) return 0; return f(1); }
function called5(f: (n: number) => number): number[] { return [1, 2].map(f); }
function called6(f: (n: number) => number): number[] { return [1, 2].map((n) => f(n) + 1); }
function called7(f: (n: number) => number): number { return called1(f); }
function called8(f: (n: number) => number): number { const twice = (n: number) => f(f(n)); return twice(2); }
function called9(f: (n: number) => number): number { const walk = (n: number): number => (n > 3 ? n : walk(f(n))); return walk(0); }
function called10(f: (n: number) => number): number { const g = f; return g(2); }
function called11(cmp: (a: number, b: number) => number): number[] { return [3, 1].sort(cmp); }
function called12(f: (n: number) => number): number { function go(n: number): number { return f(n); } return go(1); }
function called13(f: (n: number) => number): string { return typeof f; }
function called14(f: (n: number) => number): number { return (f as Fn)(1); }
function called15(f: (n: number) => number): number { return called1((n) => f(n)); }
function called16(f: (n: number) => number, n: number): number { return n === 0 ? 0 : called16(f, n - 1); }

function all(...fs: ((n: number) => number)[]): void { list.push(...fs); }
function useAlias(f: Fn): number { return f(1); }
class Job {
  constructor(private readonly work: (n: number) => number) {}
  run(): number { return this.work(1); }
}
"#;

/// A function parameter is `kept` when the function may be there after the
/// call: in a container, a field, a result, another function that is, a
/// library call that is not known to be done with it, or a parameter that
/// is kept or shares its value (`Rc`). One that is only called, asked for
/// or given to a parameter that only calls it is not (issue #158).
#[test]
fn function_parameters_that_outlive_the_call_are_kept() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("main.ts"), CALLBACK_USES).unwrap();
    let program = extract_ts(dir.path()).unwrap_or_else(|e| panic!("{e:?}"));
    let mut seen = 0;
    for item in &program.modules[0].items {
        let Item::Function(f) = item else { continue };
        let kept = f.name.starts_with("kept");
        if kept || f.name.starts_with("called") {
            assert_eq!(f.params[0].kept, kept, "{}", f.name);
            seen += 1;
        }
    }
    assert_eq!(seen, 31);
    let Some(Item::Class(job)) = program.item("main.ts", "Job") else {
        panic!("no Job")
    };
    assert!(job.constructor.as_ref().unwrap().params[0].kept);
}

/// What the functions of a type do, a call through the type does: they
/// change their arguments and throw. Each type has its own functions, by
/// what they take (issue #158).
#[test]
fn a_function_type_does_what_its_functions_do() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("main.ts"),
        r#"interface Row { n: number }
interface Entry { run: (row: Row, by: number) => void }
const TABLE: Record<string, Entry> = { up: { run: (row, by) => { row.n += by; } }, stop: { run: stop } };
function stop(row: Row, by: number): void { if (by > 9) throw new Error(`${row.n}`); }

export function change(row: Row, f: (r: Row) => void): void { f(row); }
export function each(rows: Row[], visit: (r: Row, i: number) => number): void { rows.forEach((r, i) => { visit(r, i); }); }
export function look(row: Row, f: (r: Row, name: string) => number): number { return f(row, "a"); }
export function risky(run: () => string): string { return run(); }
export function safe(run: () => boolean): boolean { return run(); }
export function caught(run: () => string): string { try { return run(); } catch { return ""; } }
export function play(row: Row, name: string): void { TABLE[name].run(row, 1); }
function bump(r: Row): void { r.n += 1; }

export function main(): void {
  const row: Row = { n: 1 };
  change(row, bump);
  each([row], (r) => r.n);
  look(row, (r) => r.n);
  risky(() => { throw new Error("no"); });
  safe(() => { try { throw new Error("no"); } catch { return true; } });
}
"#,
    )
    .unwrap();
    let program = extract_ts(dir.path()).unwrap_or_else(|e| panic!("{e:?}"));
    // (function, whether it changes its first parameter, whether it throws,
    // the same of the type of its function parameter).
    for (name, mutated, throws, of_type) in [
        ("change", true, false, Some((true, false))),
        ("each", false, false, Some((false, false))),
        ("look", false, false, Some((false, false))),
        ("risky", false, true, Some((false, true))),
        ("safe", false, false, Some((false, false))),
        ("caught", false, false, Some((false, true))),
        ("play", true, true, None),
    ] {
        let f = function(&program, "main.ts", name);
        assert_eq!((f.params[0].mutated, f.throws), (mutated, throws), "{name}");
        let found = f.params.iter().find_map(|p| match &p.ty {
            Type::Function { params, throws, .. } => {
                Some((params.first().is_some_and(|p| p.mutated), *throws))
            }
            _ => None,
        });
        assert_eq!(found, of_type, "{name}");
    }
}

const KEPT_OVER_CHANGES: &str = r#"interface Store { items: string[] }
interface Config { verbose: boolean }
type Command = () => string;

function changed(store: Store): Record<string, Command> {
  return {
    add: () => { store.items.push("x"); return "ok"; }, // refused
    list: () => store.items.join(","), // refused
  };
}
function through(store: Store): Command {
  const { items } = store;
  return () => { items.push("x"); return ""; }; // refused
}
function lister(store: Store): Command { return () => store.items.join(","); }
function twice(store: Store): Command { return lister(store); }
function logger(config: Config): (s: string) => string { return (s) => (config.verbose ? s : ""); }
function prefixed(prefix: string, n: number): Command { return () => prefix + n; }
function called(store: Store): void { [1, 2].forEach(() => { store.items.push("y"); }); }
function local(store: Store): void { const add = (s: string): void => { store.items.push(s); }; add("z"); }
function fill(store: Store): void { store.items.push("f"); }

class App {
  readonly name = "app";
  private store: Store = { items: [] };
  private commands = new Map<string, Command>();
  constructor() {
    this.commands.set("add", () => this.add()); // refused
    this.commands.set("name", () => this.name);
  }
  add(): string { this.store.items.push("a"); return ""; }
  each(xs: string[]): void { xs.forEach((x) => { this.store.items.push(x); }); }
  list(): Command { return lister(this.store); } // refused
}
class Greeter {
  private prefix: string;
  constructor(prefix: string) { this.prefix = prefix; }
  maker(): (s: string) => string { return (s) => this.greet(s); }
  greet(s: string): string { return this.prefix + s; }
}
class Holder {
  private run: Command;
  constructor(store: Store) { this.run = lister(store); }
  go(): string { return this.run(); }
}

function after(): string { const store: Store = { items: [] }; const list = twice(store); // refused
  store.items.push("a"); return list(); }
function given(): string { const store: Store = { items: [] }; const h = new Holder(store); // refused
  fill(store); return h.go(); }
function looped(): string { let out = ""; const store: Store = { items: [] };
  for (const x of ["a", "b"]) { store.items.push(x);
    out += lister(store)(); // refused
  } return out; }
function typed(make: (s: Store) => Command): string { const store: Store = { items: [] };
  const list = make(store); // refused
  fill(store); return list(); }
function before(): string { const store: Store = { items: [] }; fill(store); return lister(store)(); }
function made(): string { const config: Config = { verbose: false }; config.verbose = true; return logger(config)("x"); }
function fresh(): string { let out = ""; for (const x of ["a", "b"]) { const store: Store = { items: [] }; store.items.push(x); out += lister(store)(); } return out; }

const shared: Store = { items: [] };
const showShared = lister(shared); // refused
fill(shared);
console.log(changed(shared), through(shared), prefixed("a", 1), called(shared), local(shared), new App(), new Greeter("a").maker()("b"));
console.log(after(), given(), looped(), typed(lister), before(), made(), fresh(), showShared());
"#;

/// A kept function holds a copy of the parameters and the object it uses.
/// Where those change (in the function that makes it, in the class, or
/// after the call that gives them), the copy would not show it, so each is
/// marked as outside v1; where they do not, nothing is (issue #158).
/// The lines of `source` with a stored callback outside the v1 range, and
/// those it marks with `// refused`.
fn refused_lines(source: &str) -> (Vec<usize>, Vec<usize>) {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("main.ts"), source).unwrap();
    let program = extract_ts(dir.path()).unwrap_or_else(|e| panic!("{e:?}"));
    let found = program
        .unsupported
        .iter()
        .filter(|u| u.construct.starts_with(CALLBACK_OUTSIDE_V1))
        .map(|u| u.line as usize)
        .collect();
    let expected = (1..)
        .zip(source.lines())
        .filter(|(_, line)| line.contains("// refused"))
        .map(|(n, _)| n)
        .collect();
    (found, expected)
}

#[test]
fn kept_functions_over_what_changes_are_refused() {
    let (found, expected) = refused_lines(KEPT_OVER_CHANGES);
    assert_eq!(expected.len(), 10);
    assert_eq!(found, expected);
}

/// Functions and objects seen to stay by other ways than a field of the
/// class: `this` without a class, tables, a list taken out of a field.
const SEEN_TO_STAY: &str = r#"interface Store { items: string[] }
type Command = () => string;
const shown: Command[] = [];
function keep(store: Store): void { shown.push(() => store.items.join(",")); }
function fill(store: Store): void { store.items.push("f"); }

const app = { items: ["a"], start(): void { keep(this); this.items.push("b"); } }; // refused
const given = { name: "g", items: ["a"], start(): void { keep(this); fill(this); } }; // refused
const part = { store: { items: ["a"] }, start(): void { keep(this.store); } }; // refused
const still = { list: ["a"], items: ["a", "b"], start(): void { keep(this); } };
const fixed = { size: 1, items: ["a"].map(() => "b"), at: { items: [] as string[] }, start(): void { note(this.size); } };
function note(n: number): void { shown.push(() => String(n)); }

class Shell {
  private n = 0;
  private readonly names: string[] = [];
  private readonly title = { text: "t" };
  private readonly runs = new Map<string, Command[]>();
  constructor() { this.names.push("shell"); }
  readonly up = (): string => { this.n += 1; return ""; }; // refused
  all(): Record<string, Command> { return { up: () => { this.n += 1; return ""; } }; } // refused
  table(): Command[] {
    const table: Command[] = [];
    table.push(() => { this.n += 1; return ""; }); // refused
    return table;
  }
  each(names: string[]): Command[] { return names.map((name) => () => name + this.n); } // refused
  late(name: string): void { const all = this.runs.get(name) ?? []; all.push(() => String(this.n)); } // refused
  own(): void { shown.push(() => this.title.text + this.names[0]); }
}
function before(store: Store): Command { store.items.push("x"); return () => store.items.join(","); }
function after(store: Store): Command { const show = (): string => store.items.join(","); store.items.push("x"); return show; } // refused
part.store.items.push("z");
for (const o of [app, given, part, still, fixed]) o.start();
const shell = new Shell();
shell.late("a"); shell.own();
console.log(shell.up(), shell.all(), shell.table(), shell.each(["a"]).length, before({ items: [] })(), after({ items: [] })());
console.log(shown.map((f) => f()).join(";"));
"#;

#[test]
fn functions_seen_to_stay_are_refused_where_what_they_use_changes_later() {
    let (found, expected) = refused_lines(SEEN_TO_STAY);
    assert_eq!(expected.len(), 9);
    assert_eq!(found, expected);
}

/// Top-level variables and destructured names (issue #155) are read where they
/// are at every call of a function that names them. A function that was given
/// one holds a copy.
const OVER_TOP_LEVEL_NAMES: &str = r#"interface Store { items: string[]; n: number }
type Job = () => string;
const shown: Job[] = [];
function keep(store: Store): void { shown.push(() => store.items.join(",")); }
function made(): { left: Store; right: Store; list: Store[] } {
  return { left: { items: ["l"], n: 0 }, right: { items: ["r"], n: 0 }, list: [{ items: ["x"], n: 0 }] };
}
function add(store: Store): void { store.items.push("add"); }

let total = 0;
let name = "a";
let current: Store = { items: ["c"], n: 0 };
let later: Store = { items: ["d"], n: 0 };
var old: Store = { items: ["o"], n: 0 };
const { left, right, list: [first] } = made();
const { left: still } = made();
let handler: (s: string) => string = (s) => s + "1";

// What a callback names at the top of a module is read there at every call.
shown.push(() => { total += 1; return `${total} ${name} ${current.items.length} ${left.n} ${handler("h")}`; });
keep(current); // refused
keep(later);
keep(old); // refused
keep(left); // refused
keep(right); // refused
keep(first); // refused
keep(still);
name = "b";
current.items.push("e");
later = { items: ["new"], n: 1 };
function change(): void { old.items.push("p"); right.items = ["q"]; first.items = []; }
add(left);
handler = (s) => { if (s === "") throw new Error("empty"); return s + "2"; };
change();
console.log(shown.map((f) => f()).join(" | "), later.n);
"#;

#[test]
fn kept_functions_read_top_level_variables_and_hold_what_they_were_given() {
    let (found, expected) = refused_lines(OVER_TOP_LEVEL_NAMES);
    assert_eq!(expected.len(), 5);
    assert_eq!(found, expected);
}

/// More ways to stay: `yield`, `Object.assign`, an interface, a function in a function,
/// and functions over an object the program can reach by another name. No
/// matter who made the object, a function that changes its copy stops.
const MORE_WAYS_TO_STAY: &str = r#"type Handler = (n: number) => void;
class Store { count = 0; add(n: number): void { this.count += n; } }
interface Bus { on(handler: Handler): void }
interface Sink { put: (handler: Handler) => void }
interface Each { each: (visit: Handler) => void }
const handlers: Handler[] = [];
const stores: Store[] = [];
const shared = new Store();
const sink: Sink = { put: (handler) => { handlers.push(handler); } };
const once: Each = { each: (visit) => { visit(1); } };

function byDefault(store: Store = shared): void { handlers.push((n) => store.add(n)); } // refused
function byPattern({ store = shared }: { store?: Store }): void { handlers.push((n) => store.add(n)); } // refused
function givenBack(store: Store): Store { handlers.push((n) => store.add(n)); return store; } // refused
function listed(store: Store): void { stores.push(store); handlers.push((n) => store.add(n)); } // refused
function bind(store: Store): void { handlers.push((n) => store.add(n)); } // refused
class App {
  store: Store;
  constructor(store: Store) {
    this.store = store;
    handlers.push((n) => store.add(n)); // refused
  }
}
class Plain { hear(handler: Handler): void { handler(1); } }
class Later extends Plain {
  heard: Handler[] = [];
  hear(handler: Handler): void { this.heard.push(handler); }
}
class Hub implements Bus {
  own: Handler[] = [];
  n = 0;
  on(handler: Handler): void { this.own.push(handler); }
  all(list: Handler[]): void { list.forEach((handler) => this.own.push(handler)); }
  *each(): Generator<Handler> { yield (n) => { this.n += n; }; } // refused
  assign(): void { Object.assign(this, { extra: () => this.n }); } // refused
  start(bus: Bus): void { bus.on((n) => { this.n += n; }); } // refused
  many(): void { this.all([(n) => { this.n += n; }]); } // refused
  inner(): void { const make = () => (n: number) => { this.n += n; }; this.own.push(make()); } // refused
  innerOnce(): void { const make = () => (n: number) => { this.n += n; }; make()(1); }
  put(to: Sink): void { to.put((n) => { this.n += n; }); } // refused
  visit(of: Each): void { of.each((n) => { this.n += n; }); }
  over(plain: Plain): void { plain.hear((n) => { this.n += n; }); } // refused
}

byDefault(); byPattern({}); listed(new Store()); [shared].forEach(bind);
const back = givenBack(new Store());
const app = new App(new Store());
const hub = new Hub();
hub.start(hub); hub.many(); hub.inner(); hub.innerOnce(); hub.assign(); hub.put(sink); hub.visit(once); hub.over(new Later());
for (const handler of [...hub.each(), ...hub.own, ...handlers]) handler(1);
console.log(hub.n, shared.count, back.count, stores[0].count, app.store.count);
"#;

#[test]
fn a_kept_function_that_changes_its_copy_is_refused_whoever_made_the_object() {
    let (found, expected) = refused_lines(MORE_WAYS_TO_STAY);
    assert_eq!(expected.len(), 13);
    assert_eq!(found, expected);
}

/// Functions given back that change an item of their parameter, or give
/// back one more function: used at once by their caller, and still refused.
const CHANGES_AN_ITEM: &str = r#"interface Item { id: number; done: boolean }
class Store { items: Item[] = []; by = new Map<string, number[]>(); }
function each(store: Store): (id: number) => void {
  return () => { store.items.forEach((t) => { t.done = true; }); }; // refused
}
function found(store: Store): (id: number) => void {
  return (id) => { store.items.find((t) => t.id === id)!.done = true; }; // refused
}
function got(store: Store): (id: number) => void {
  return (id) => { store.by.get("a")!.push(id); }; // refused
}
function set(store: Store): (id: number) => void {
  return () => { Object.assign(store, { items: [] }); }; // refused
}
function pushed(store: Store): (id: number) => void {
  return (id) => { store.items.push({ id, done: false }); }; // refused
}
function read(store: Store): (id: number) => boolean {
  return (id) => store.items.some((t) => t.id === id);
}
class App {
  n = 0;
  up(): void { this.n += 1; }
  mk(): (s: string) => () => string { return (s) => () => s + this.n; } // refused
  mks(): (() => string)[] { return [() => String(this.n)]; } // refused
  fmt(): (s: string) => string { return (s) => s + this.n; } // refused
  *lines(): Generator<string> { const f = this.fmt(); yield f("a"); yield f("b"); }
}
const store = new Store();
const ids = [1, 2];
ids.forEach(each(store)); ids.forEach(found(store)); ids.forEach(got(store)); ids.forEach(set(store)); ids.forEach(pushed(store));
console.log(ids.map(read(store)));
const app = new App();
const f = app.mk()("n="); app.up(); console.log(f(), Array.from(app.mks()).map((g) => g()), [...app.lines()]);
"#;

#[test]
fn a_function_that_changes_an_item_of_its_parameter_is_refused() {
    let (found, expected) = refused_lines(CHANGES_AN_ITEM);
    assert_eq!(expected.len(), 8);
    assert_eq!(found, expected);
}

/// What a kept function uses against what changes, part by part: another
/// member of the same object may change, the one it uses may not, by
/// whatever name.
const OTHER_PARTS: &str = r#"interface Row { n: number }
interface Config { rows: string[]; items: Row[]; name: string; n: number }
interface Head { title: string; n: number }
interface Page { lines: string[]; head: Head; title: string; n: number }
interface Tool { show: () => string; n: number }
interface Named { readonly total: number }
class Shop implements Named {
  n = 0;
  name = "s";
  page: Page = { lines: ["a"], head: { title: "h", n: 0 }, title: "t", n: 0 };
  get total(): number { return this.n; }
  show(): string { return this.name; }
  giveLines(): void { keepRows(this.page.lines); } // refused
  giveTitle(): void { keepTitle(this.page); }
  giveHead(): void { keepHead(this.page.head); }
  edit(): void {
    this.page.n = 2;
    this.page["n"] = 3;
    this.page.lines.push("late");
    this.page.head = { title: "", n: 1 };
  }
}
class Door {
  open = false;
  label = "front";
  toggle(): void { this.open = !this.open; }
  giveLabel(): void { keepLabel(this); }
  giveOpen(): void { keepOpen(this); } // refused
}
const kept: (() => unknown)[] = [];
function make(): Config { return { rows: ["a"], items: [{ n: 0 }], name: "c", n: 0 }; }
function flags(argv: string[]): (name: string) => boolean { return (name) => argv.includes(name); }
function keepRows(rows: string[]): void { kept.push(() => rows.length); }
function keepName(cfg: Config): void { kept.push(() => cfg.name); }
function keepOn(cfg: Config): void { keepName(cfg); }
function keepTaken(cfg: Config): void { kept.push(() => { const { name } = cfg; return name; }); }
function keepPattern({ name }: Config): void { kept.push(() => name); }
function keepTitle(page: Page): void { kept.push(() => page.title); }
function keepHead(head: Head): void { kept.push(() => head.title); }
function keepLabel(door: Door): void { kept.push(() => door.label); }
function keepOpen(door: Door): void { kept.push(() => door.open); }
function keepTotal(item: Named): void { kept.push(() => item.total); }

function otherMember(shop: Shop): void { kept.push(() => shop.name); shop.n += 1; }
function sameMember(shop: Shop): void { kept.push(() => shop.name); shop.name = "late"; } // refused
function byAccessor(shop: Shop): void { kept.push(() => shop.total); shop.n += 1; } // refused
function byMethod(shop: Shop): void { kept.push(() => shop.show()); shop.name = "late"; } // refused
function byWhole(shop: Shop): void { kept.push(() => shop); shop.n += 1; } // refused
function byItem(cfg: Config): void { kept.push(() => cfg.items[0].n); cfg.name = "late"; }
// Another member changes, and the one that is used by another name.
function byLoop(cfg: Config): void {
  kept.push(() => cfg.items[0].n); // refused
  cfg.n += 1;
  for (const item of cfg.items) item.n = 5;
}
function byEach(cfg: Config): void {
  kept.push(() => cfg.items[0].n); // refused
  cfg.n += 1;
  cfg.items.forEach((item) => { item.n = 5; });
}
function runs(show: () => string): string { return show(); }
function mark(item: Row): void { item.n = 5; }
function byNamed(cfg: Config): void {
  kept.push(() => cfg.items[0].n); // refused
  cfg.n += 1;
  cfg.items.forEach(mark);
}
function byFind(cfg: Config): void {
  kept.push(() => cfg.items[0].n); // refused
  cfg.n += 1;
  const found = cfg.items.find((item) => item.n === 0) ?? { n: 0 };
  found.n = 5;
}
function byAssign(cfg: Config): void {
  kept.push(() => cfg.items[0].n); // refused
  cfg.n += 1;
  Object.assign(cfg.items[0], { n: 5 });
}
function byTarget(cfg: Config): void {
  kept.push(() => cfg.items[0].n); // refused
  cfg.n += 1;
  [cfg.items[0].n] = [5];
}
// A function in a member may hold all of its object.
function byFunction(tool: Tool): void { kept.push(() => runs(tool.show)); tool.n += 1; } // refused
// The list that was taken out stays what it is until something is put in.
function setAnew(cfg: Config): void { const { rows } = cfg; kept.push(() => rows.length); cfg.rows = []; }
function putInto(cfg: Config): void { const { rows } = cfg; kept.push(() => rows.length); cfg.rows.push("late"); } // refused

const has = flags(process.argv);
if (has("--fail")) process.exitCode = 1;
const one = make(); keepRows(one.rows); one.n = 2;
const two = make(); keepRows(two.rows); two.rows.push("late"); // refused
const three = make(); keepRows(three.rows); three.rows = [];
const four = make(); keepOn(four); four.n = 1;
const five = make(); keepOn(five); five.name = "late"; // refused
const six = make(); keepTaken(six); six.n = 1;
const seven = make(); keepTaken(seven); seven.name = "late"; // refused
const eight = make(); keepPattern(eight); eight.n = 1;
const nine = new Shop(); keepTotal(nine); nine.n = 3; // refused
const shop = new Shop();
shop.giveLines(); shop.giveTitle(); shop.giveHead(); shop.edit();
const door = new Door();
door.giveLabel(); door.giveOpen(); door.toggle();
for (const f of [otherMember, sameMember, byAccessor, byMethod, byWhole]) f(new Shop());
for (const f of [byItem, byLoop, byEach, byNamed, byFind, byAssign, byTarget, setAnew, putInto]) f(make());
byFunction({ show: () => "s", n: 0 });
console.log(kept.map((f) => f()));
"#;

#[test]
fn a_kept_function_is_refused_only_where_the_part_it_uses_changes() {
    let (found, expected) = refused_lines(OTHER_PARTS);
    assert_eq!(expected.len(), 18);
    assert_eq!(found, expected);
}

/// Functions a method gives back: they stay, whatever the callers do with
/// them, where what they use changes.
const GIVEN_BACK: &str = r#"class Shop {
  prices = new Map<string, number>();
  names: string[] = [];
  seen = 0;
  title = "shop";
  add(name: string, price: number): void { this.prices.set(name, price); this.names.push(name); }
  byPrice(): (a: string, b: string) => number { return (a, b) => this.prices.get(a)! - this.prices.get(b)!; } // refused
  sorted(): string[] { return this.names.slice().sort(this.byPrice()); }
  columns(): Record<string, (name: string) => string> {
    return { name: (name) => name, price: (name) => String(this.prices.get(name)) }; // refused
  }
  lines(): string[] { const columns = this.columns(); return this.names.map((name) => name + columns.price(name)); }
  line(name: string): string { return Object.values(this.columns()).map((show) => show(name)).join(" "); }
  heading(): () => string { return () => this.title; }
  size(): () => number { return () => this.names.length; } // refused
  counting(): (name: string) => void { return () => { this.seen += 1; }; } // refused
  count(): number { this.names.forEach(this.counting()); return this.seen; }
  late(): (name: string) => number { return (name) => this.prices.get(name) ?? 0; } // refused
  use(): number { const late = this.late(); this.add("late", 9); return late("late"); }
  held(): () => number { return () => this.names.length; } // refused
  twice(): () => number { return () => this.names.length; } // refused
  passed(): () => number { return this.twice(); }
}
function adder(shop: Shop): (name: string) => void { return (name) => shop.add(name, 1); } // refused
const shop = new Shop();
const held = shop.held();
const passed = shop.passed();
adder(shop)("milk");
shop.add("mint", 0);
console.log(shop.sorted(), shop.lines(), shop.line("milk"), shop.size()(), shop.heading()(), shop.count(), shop.use(), held(), passed());
"#;

#[test]
fn a_function_given_back_is_kept_whatever_its_caller_does() {
    let (found, expected) = refused_lines(GIVEN_BACK);
    assert_eq!(expected.len(), 8);
    assert_eq!(found, expected);
}

/// `other.name = ".."` of an `any` says nothing about the classes that have a
/// `name`, and nothing about another member of an `any`.
const THROUGH_ANY: &str = r#"const shown: (() => string)[] = [];
interface Named { name: string }
function keep(item: Named): void { shown.push(() => item.name); }
class Row {
  raw: any = { item: { name: "a" } };
  size = 1;
  show(): void { keep(this.raw.item); }
  sized(): void { shown.push(() => String(this.size)); } // refused
}
function edit(other: any): void { other.name = "x"; }
function resize(row: Row): void { row.size = 2; }
const row = new Row();
row.show(); row.sized(); edit({ name: "b" }); resize(row);
console.log(shown.map((f) => f()));
"#;

#[test]
fn an_assignment_through_an_unknown_type_is_no_change_of_a_kept_object() {
    let (found, expected) = refused_lines(THROUGH_ANY);
    assert_eq!(expected.len(), 1);
    assert_eq!(found, expected);
}

/// Functions over what changes that are called and done with, or given to a
/// library function that says nothing about them.
const ONLY_CALLED: &str = r#"interface Todo { text: string; done: boolean }
interface Tree { value: number; children: Tree[] }
interface Cache { get(key: string): number | undefined; set(key: string, value: number): void; clear(): void }
type Visitor = (node: Tree, depth: number) => void;
type Command = () => void;

function createCache(): Cache {
  const data = new Map<string, number>();
  return { get: (key) => data.get(key), set: (key, value) => { data.set(key, value); }, clear: () => { data.clear(); } };
}
const cache = createCache();
function price(name: string): number {
  const found = cache.get(name);
  if (found !== undefined) return found;
  cache.set(name, name.length);
  return name.length;
}
function feed(sink: Cache): void { sink.set("a", 1); }

function walk(node: Tree, visit: Visitor, depth = 0): void {
  visit(node, depth);
  for (const child of node.children) walk(child, visit, depth + 1);
}
class Counter {
  count = 0;
  private readonly todos = new Map<string, Todo>();
  collect(root: Tree): void { walk(root, () => { this.count += 1; }); }
  load(raw: string): void { JSON.parse(raw).forEach((t: Todo) => { this.todos.set(t.text, t); }); }
  run(cmd: string, args: string[]): void {
    const commands: Record<string, Command> = {
      add: () => { this.todos.set(args[0], { text: args[0], done: false }); },
      list: () => { console.log([...this.todos.keys()].join(",")); },
    };
    const fn = commands[cmd];
    if (fn) fn();
    commands[cmd]?.();
    for (const [name, each] of Object.entries(commands)) if (name === cmd) each();
  }
  steps(): number {
    const steps: Command[] = [];
    steps.push(() => { this.count += 1; });
    steps.forEach((step) => step());
    const table = new Map<string, Command>([["up", () => { this.count += 2; }]]);
    table.get("up")?.();
    table.set("two", () => this.up());
    for (const step of table.values()) step();
    return this.count;
  }
  up(): void { this.count += 1; }
  later(): void { process.on("exit", () => { console.log(this.count); }); setTimeout(() => this.up(), 1); }
  names(): string[] { return [...this.todos.values()].map((t) => t.text + this.count); }
}
function pick(todos: Todo[], cmd: string): number {
  const by = { done: () => { todos.forEach((t) => { t.done = true; }); }, size: () => { todos.push({ text: "x", done: false }); } };
  if (cmd === "done") by.done(); else by.size();
  const { size } = by;
  size();
  return todos.length;
}
const counter = new Counter();
counter.collect({ value: 1, children: [{ value: 2, children: [] }] });
counter.load('[{"text":"a","done":false}]');
counter.run("add", ["b"]);
counter.run("list", []);
feed(cache);
console.log(price("milk"), price("milk"), counter.steps(), counter.names(), pick([], "done"));
counter.later();
"#;

#[test]
fn functions_that_are_only_called_stop_nothing() {
    let (found, _) = refused_lines(ONLY_CALLED);
    assert_eq!(found, Vec::<usize>::new());
}

/// `cache.set(..)` calls a function in a field, whose type cannot say that
/// it changes a variable of its own: the name does.
#[test]
fn an_object_of_functions_is_changed_by_the_names_that_change() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("main.ts"), ONLY_CALLED).unwrap();
    let program = extract_ts(dir.path()).unwrap_or_else(|e| panic!("{e:?}"));
    let Some(Item::Const(cache)) = program.item("main.ts", "cache") else {
        panic!("no cache")
    };
    assert!(cache.mutated);
    let mutated = |name: &str| function(&program, "main.ts", name).params[0].mutated;
    assert!(mutated("feed"));
    assert!(!mutated("walk"));
}

#[test]
fn the_reason_of_a_stored_callback_shows_an_argument_in_part() {
    let dir = tempfile::tempdir().unwrap();
    let source = format!(
        r#"const shown: (() => number)[] = [];
function keep(s: number[]): void {{ shown.push(() => s.length); }}
const all: Record<string, number[]> = {{}};
keep(all[/* {} */ "a"]);
all["a"].push(1);
"#,
        "long\n".repeat(20_000)
    );
    fs::write(dir.path().join("main.ts"), source).unwrap();
    let program = extract_ts(dir.path()).unwrap_or_else(|e| panic!("{e:?}"));
    let reasons: Vec<&str> = program
        .unsupported
        .iter()
        .map(|u| u.construct.as_str())
        .collect();
    let shown = format!("all[/* {}", "long ".repeat(23));
    assert_eq!(
        reasons,
        [format!(
            "{CALLBACK_OUTSIDE_V1} (a function that stays uses {}, which changes)",
            &shown[..120]
        )]
    );
}

/// Over 25 s when every function looked at every use of the variable.
#[test]
fn a_variable_of_8000_functions_reads_in_time() {
    let dir = tempfile::tempdir().unwrap();
    let source = format!(
        "export function run(): number {{\n  let n = 0;\n  let f = (): number => 0;\n{}  return n;\n}}\n",
        "  f = () => 1;\n  n += f();\n".repeat(8_000)
    );
    fs::write(dir.path().join("main.ts"), source).unwrap();
    let started = std::time::Instant::now();
    extract_ts(dir.path()).unwrap_or_else(|e| panic!("{e:?}"));
    let took = started.elapsed();
    assert!(took.as_secs() < 20, "{took:?}");
}
