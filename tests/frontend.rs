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
        "top-level let or var",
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
#[test]
fn kept_functions_over_what_changes_are_refused() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("main.ts"), KEPT_OVER_CHANGES).unwrap();
    let program = extract_ts(dir.path()).unwrap_or_else(|e| panic!("{e:?}"));
    let found: Vec<usize> = program
        .unsupported
        .iter()
        .filter(|u| u.construct.starts_with(CALLBACK_OUTSIDE_V1))
        .map(|u| u.line as usize)
        .collect();
    let expected: Vec<usize> = (1..)
        .zip(KEPT_OVER_CHANGES.lines())
        .filter(|(_, line)| line.contains("// refused"))
        .map(|(n, _)| n)
        .collect();
    assert_eq!(expected.len(), 10);
    assert_eq!(found, expected, "{:#?}", program.unsupported);
}
