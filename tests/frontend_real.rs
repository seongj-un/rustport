//! Shapes from real projects (issues #24 and #27): imports written as
//! bundlers resolve them, and local time in reached and unreached code.
//!
//! Needs `npm ci --prefix frontends/ts` (CI does it).

use std::fs;
use std::path::Path;

use rustport::frontend::extract_ts;

fn write(root: &Path, rel: &str, text: &str) {
    let path = root.join(rel);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

/// A project with extensionless, folder and `.js` imports, local time in a
/// callback the top level passes (reached) and in functions nothing calls.
fn project(src: &Path) {
    write(
        src,
        "main.ts",
        "import { twice } from \"./lib/math\";\nimport { label } from \"./lib\";\nimport { stamp } from \"./util/time.js\";\n\nfunction unused(): number {\n  return new Date().getFullYear();\n}\n\nfunction hours(ms: number): number {\n  return new Date(ms).getHours();\n}\n\nconst items = [1, 2].map(hours);\nconsole.log(twice(21), label(), stamp(0), items, new Date(0).toISOString(), Date.UTC(2024, 0, 1));\n",
    );
    write(
        src,
        "lib/math.ts",
        "export function twice(n: number): number {\n  return n * 2;\n}\n",
    );
    write(
        src,
        "lib/index.ts",
        "export function label(): string {\n  return \"x\";\n}\n",
    );
    write(
        src,
        "util/time.ts",
        "export function stamp(ms: number): string {\n  return new Date(ms).toISOString();\n}\n\nexport function local(): string {\n  return new Date(2024, 0, 1).toLocaleDateString();\n}\n",
    );
}

#[test]
fn imports_resolve_like_a_bundler() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    project(&src);
    let program = extract_ts(&src).unwrap_or_else(|e| panic!("{e:?}"));
    let main = program.module("main.ts").unwrap();
    let files: Vec<(&str, Option<&str>)> = main
        .imports
        .iter()
        .map(|i| (i.from.as_str(), i.file.as_deref()))
        .collect();
    assert_eq!(
        files,
        [
            ("./lib/math", Some("lib/math.ts")),
            ("./lib", Some("lib/index.ts")),
            ("./util/time.js", Some("util/time.ts")),
        ]
    );
    // Every import names a module, so the skeleton orders them.
    let skeleton = rustport::skeleton::generate(&program, "real");
    let names: Vec<&str> = skeleton
        .modules
        .iter()
        .map(|m| m.ts_file.as_str())
        .collect();
    assert!(
        names.iter().position(|f| *f == "lib/math.ts") < names.iter().position(|f| *f == "main.ts"),
        "{names:?}"
    );
}

#[test]
fn an_import_of_no_source_file_keeps_no_file() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    write(
        &src,
        "main.ts",
        "import { twice } from \"./lib/missing\";\nconsole.log(twice(2));\n",
    );
    let program = extract_ts(&src).unwrap_or_else(|e| panic!("{e:?}"));
    let import = &program.module("main.ts").unwrap().imports[0];
    assert_eq!(import.file, None);
    assert!(
        program
            .unsupported
            .iter()
            .any(|u| u.construct == "import of a file that is not a .ts source" && u.line == 1),
        "{:?}",
        program.unsupported
    );
    // The skeleton no longer panics on it (convert stops before, with a
    // usage error; tests/cli.rs).
    let _ = rustport::skeleton::generate(&program, "missing");
}

/// Issue #31: three forms of local time that the check missed, and the
/// test machine's `TZ=UTC` hid: date text without an offset that the code
/// itself writes, whole or as the end of a template or a `+`, read by
/// `new Date(text)` or `Date.parse(text)` (a date alone, text with `Z` or an
/// offset and text that is no date need no local time; text from data is the
/// runtime's to judge, issue #183), a method on a `Date | undefined`, and class field initializers (instance ones run
/// with `new`, static ones with the module).
#[test]
fn local_time_in_date_text_optional_dates_and_class_fields() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    write(
        &src,
        "main.ts",
        r#"import { Meeting, Draft, Holder, UTC_START } from "./meeting";

const START = "2024-01-01T09:00";
const utc = new Date("2024-01-01").getTime() + Date.parse("2024-01-01T09:00:00Z")
  + Date.parse("2024-01-01T09:00:00.5+09:00") + new Date(`+010000-01`).getTime() + new Date(UTC_START).getTime() + Date.parse("none");
const fromData = Date.parse(process.argv[2] ?? "");
const noOffset = new Date("2024-01-01T09:00");
const named = new Date(START);
const maybe: Date | undefined = process.argv.length > 9 ? undefined : new Date(0);
console.log(utc, fromData, noOffset.getTime(), named.getTime(), maybe?.getHours(), new Meeting().title, new Draft(1).n);
function startOf(text: string): number {
  return Date.parse(text);
}
function make(): Holder {
  return new Holder();
}
console.log(startOf("2024-01-01"), make().data);
const day = process.argv[2] ?? "2024-01-05";
console.log(
  new Date(`${day}T00:00:00`), Date.parse(day + " 09:30"), new Date(`${day}-01T09:00:00.5`),
  new Date(`${day}T00:00:00Z`), Date.parse(day + "T09:30+09:00"), new Date(`${day}`), new Date(day + day), Date.parse(`at ${day} GMT 09:30`),
);
"#,
    );
    write(
        &src,
        "meeting.ts",
        r#"export class Meeting {
  title = "x";
  created = new Date();
}

export class Draft {
  stamp = new Date(2024, 0, 1);
  n: number;
  constructor(n: number) {
    this.n = n;
  }
}

export class Note {
  static made = Date.now();
}

export class Unused {
  at = new Date();
}

export const UTC_START = "2024-01-01T09:00:00Z";

export class Holder {
  data = JSON.parse("{}");
}
"#,
    );
    let program = extract_ts(&src).unwrap_or_else(|e| panic!("{e:?}"));
    let mut marked: Vec<(&str, u32, &str)> = program
        .unsupported
        .iter()
        .filter(|u| u.construct.starts_with(rustport::ir::LOCAL_TIME_OUTSIDE_V1))
        .map(|u| (u.file.as_str(), u.line, u.construct.as_str()))
        .collect();
    marked.sort();
    let local = |what: &str| format!("local time outside the v1 range ({what})");
    // `process.argv[2]` (line 6) and `text: string` (line 12) are plain
    // strings from data: `js::date_parse` reads them.
    let want = [
        ("main.ts", 7, local("new Date(text)")),
        ("main.ts", 8, local("new Date(text)")),
        ("main.ts", 10, local("Date.getHours")),
        ("main.ts", 20, local("Date.parse(text)")),
        ("main.ts", 20, local("new Date(text)")),
        ("main.ts", 20, local("new Date(text)")),
        ("meeting.ts", 3, local("new Date()")),
        ("meeting.ts", 7, local("new Date(year, month, ...)")),
        ("meeting.ts", 15, local("Date.now")),
    ];
    let want: Vec<(&str, u32, &str)> = want.iter().map(|(f, l, c)| (*f, *l, c.as_str())).collect();
    assert_eq!(marked, want, "{:?}", program.unsupported);
    // A class nothing constructs: a note, no stop.
    assert!(
        program
            .notes
            .iter()
            .any(|n| n.starts_with("meeting.ts:19: new Date()")),
        "{:?}",
        program.notes
    );
    // `new` on a class without a constructor runs its field initializers:
    // `make` throws when `Holder`'s `JSON.parse` does.
    let make = program
        .modules
        .iter()
        .flat_map(|m| m.items.iter())
        .find_map(|i| match i {
            rustport::ir::Item::Function(f) if f.name == "make" => Some(f),
            _ => None,
        })
        .unwrap();
    assert!(make.throws, "{make:?}");
}

/// issue #35 (Momus on PR #33): a class with field initializers passed as a
/// value (`KINDS.push(Circle)`) is no callback, and does not stop the
/// frontend; `new` of a class runs its parent's field initializers, also
/// through an explicit `super()` and through a class with none of its
/// own; a parameter's default value runs with the body; a class named
/// only in a type runs nothing; a branded string and a type parameter
/// bounded by `string` are text from data, which does not stop (issue
/// #183), and one bounded by local time text the code writes is local time.
#[test]
fn classes_as_values_parents_defaults_types_and_branded_text() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    write(
        &src,
        "main.ts",
        r#"import { Circle, Job, Task, Shift, Event, stamp, startOf, iso, nine, Later, Worker } from "./model";
import type { Iso } from "./model";

const KINDS: unknown[] = [];
KINDS.push(Circle);
const registry = new Map<string, unknown>();
registry.set("c", Circle);
function describe(e: unknown): string {
  const ev = e as Event;
  const list: Event[] = [];
  return typeof ev + list.length;
}
console.log(KINDS.length, registry.size, new Job().name, new Task().made, new Shift().when, stamp());
console.log(startOf("2024-01-01" as Iso), iso("2024-01-01"), describe);
console.log(new Later().on, new Worker().at, nine("2024-01-01T09:00"));
"#,
    );
    write(
        &src,
        "model.ts",
        r#"export class Circle {
  r = 1;
}

export class Entity {
  createdAt = new Date();
}

export class Job extends Entity {
  name = "job";
}

export class Base {
  made = Date.now();
}

export class Task extends Base {}

export class Stamped {
  when = new Date(2024, 0, 1);
}

export class Shift extends Stamped {
  constructor() {
    super();
  }
}

export class Event {
  at = new Date();
}

export function stamp(now = new Date()): number {
  return now.getTime();
}

export type Iso = string & { __brand: "Iso" };

export function startOf(text: Iso): number {
  return Date.parse(text);
}

export function iso<T extends string>(text: T): number {
  return new Date(text).getTime();
}

export function nine<T extends "2024-01-01T09:00">(text: T): number {
  return new Date(text).getTime();
}

export class Root {
  id: number;
  constructor() {
    this.id = 1;
  }
}

export class Dated extends Root {
  on = new Date();
}

export class Later extends Dated {}

export class Clocked extends Root {
  at = Date.now();
}

export class Worker extends Clocked {
  constructor() {
    super();
  }
}
"#,
    );
    let program = extract_ts(&src).unwrap_or_else(|e| panic!("{e:?}"));
    let mut marked: Vec<(&str, u32, &str)> = program
        .unsupported
        .iter()
        .filter(|u| u.construct.starts_with(rustport::ir::LOCAL_TIME_OUTSIDE_V1))
        .map(|u| (u.file.as_str(), u.line, u.construct.as_str()))
        .collect();
    marked.sort();
    let local = |what: &str| format!("local time outside the v1 range ({what})");
    let want = [
        ("model.ts", 6, local("new Date()")),
        ("model.ts", 14, local("Date.now")),
        ("model.ts", 20, local("new Date(year, month, ...)")),
        ("model.ts", 33, local("new Date()")),
        ("model.ts", 48, local("new Date(text)")),
        // Issue #37: through a class with fields only, between the class
        // and an ancestor with a constructor; by `new` and by `super()`.
        ("model.ts", 59, local("new Date()")),
        ("model.ts", 65, local("Date.now")),
    ];
    let want: Vec<(&str, u32, &str)> = want.iter().map(|(f, l, c)| (*f, *l, c.as_str())).collect();
    assert_eq!(marked, want, "{:?}", program.unsupported);
    // `Event` appears only in types inside `describe`'s body (`as Event`,
    // `Event[]`): no reach, a note.
    assert!(
        program
            .notes
            .iter()
            .any(|n| n.starts_with("model.ts:30: new Date()")),
        "{:?}",
        program.notes
    );
}

/// `umask` that sets a mask is outside v1 however it is reached (issue
/// #29): on the global `process`, on a default or namespace import of
/// `node:process`, imported by name, or taken out of `process`; through a
/// local name for `process`, as `process["umask"]` or on
/// `globalThis.process` (issue #31). Reading it
/// (`umask()`) and a project object's `umask` are not.
#[test]
fn every_form_of_umask_is_found() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    write(
        &src,
        "main.ts",
        r#"import { umask } from "node:process";
import * as proc from "node:process";
import nodeProcess from "node:process";
import { writeSync } from "node:fs";

function masks(): number {
  const { umask: takeMask } = process;
  umask(0o022);
  proc.umask(0o027);
  nodeProcess.umask(0o077);
  takeMask(0o002);
  process.umask(0o007);
  const p = process;
  p.umask(0o017);
  process["umask"](0o037);
  globalThis.process.umask(0o047);
  const { umask: fromGlobal } = globalThis.process;
  fromGlobal(0o057);
  const u = process.umask;
  u(0o067);
  const fns = [umask, process["umask"]];
  return process.umask() + umask() + proc.umask() + p.umask() + fns.length;
}

function local(): number {
  const process = { umask: (m?: number) => m ?? 0 };
  return process.umask(0o777);
}

writeSync(1, String(masks() + local()) + "\n");
"#,
    );
    let program = extract_ts(&src).unwrap_or_else(|e| panic!("{e:?}"));
    let lines: Vec<u32> = program
        .unsupported
        .iter()
        .filter(|u| u.construct == "file operation outside the v1 range (process.umask)")
        .map(|u| u.line)
        .collect();
    // Issue #31: a local name for `process`, `process["umask"]` and
    // `globalThis.process` too. Issue #35: `umask` taken as a value (19,
    // and both of 21); the call through `u` is not known as one.
    assert_eq!(
        lines,
        [8, 9, 10, 11, 12, 14, 15, 16, 18, 19, 21, 21],
        "{:?}",
        program.unsupported
    );
    // `writeSync(1, ...)` is standard output, not a file operation.
    assert!(
        !program
            .unsupported
            .iter()
            .any(|u| u.construct.contains("writeSync")),
        "{:?}",
        program.unsupported
    );
}

#[test]
fn local_time_is_outside_v1_where_the_entry_reaches_it() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    project(&src);
    let program = extract_ts(&src).unwrap_or_else(|e| panic!("{e:?}"));
    let marked: Vec<(&str, u32, &str)> = program
        .unsupported
        .iter()
        .filter(|u| u.construct.starts_with(rustport::ir::LOCAL_TIME_OUTSIDE_V1))
        .map(|u| (u.file.as_str(), u.line, u.construct.as_str()))
        .collect();
    // `hours` runs: the top level passes it to `map`.
    assert_eq!(
        marked,
        [(
            "main.ts",
            10,
            "local time outside the v1 range (Date.getHours)"
        )]
    );
    // `unused` and `local` never run: notes, no stop. `new Date(ms)`,
    // `toISOString` and `Date.UTC` are UTC: nothing.
    let notes: Vec<&String> = program
        .notes
        .iter()
        .filter(|n| n.contains("지역 시각"))
        .collect();
    assert_eq!(notes.len(), 4, "{:?}", program.notes);
    for want in [
        "main.ts:6: Date.getFullYear",
        "main.ts:6: new Date()",
        "util/time.ts:6: Date.toLocaleDateString",
        "util/time.ts:6: new Date(year, month, ...)",
    ] {
        assert!(
            notes.iter().any(|n| n.starts_with(want)),
            "{want}: {notes:?}"
        );
    }
}

/// Issue #263: a function also runs when no call names it: through an
/// interface, a parent class, a value, a pattern, or by the language. Each
/// line marked `runs` must stop the conversion, each marked `dead` is a
/// note, and no other line is either.
#[test]
fn local_time_counts_in_methods_no_call_names() {
    let runs = r##"import * as commands from "./commands";
interface Clock { a1(): number; a2: () => number }
class Real implements Clock {
  a1(): number { return Date.now(); } // runs
  a2(): number { return Date.now(); } // runs
}
function viaInterface(c?: Clock): void { console.log(c?.a1(), c?.a2()); }
viaInterface(new Real());
abstract class Base {
  abstract b1(): number;
  b2(): number { return 1; }
  show(): void { console.log(this.b1(), this.b2()); }
}
class Child extends Base {
  b1(): number { return stamp(); }
  b2(): number { return Date.now(); } // runs
}
function stamp(): number {
  return Date.now(); // runs
}
new Child().show();
interface Store<T> { c1(): T[] }
class Mem<T> {
  constructor(private x: T) {}
  c1(): T[] { console.log(Date.now()); return [this.x]; } // runs
}
function viaGeneric<S extends Store<number>>(s: S): void { console.log(s.c1().length); }
viaGeneric(new Mem(1));
class Loose { d1(): number { return Date.now(); } } // runs
function viaAny(c: any): void { console.log(String(c.d1())); }
viaAny(new Loose());
class One { e1(): number { return 1; } }
class Two { e1(): number { return Date.now(); } } // runs
function viaUnion(c: One | Two): void { console.log(c.e1()); }
viaUnion(new Two());
interface Parts { f1(): number; f2(): number; f3(): number; f4(): number; f5(): number }
class Whole {
  f1(): number { return Date.now(); } // runs
  f2(): number { return Date.now(); } // runs
  f3(): number { return Date.now(); } // runs
  f4(): number { return Date.now(); } // runs
  f5(): number { return Date.now(); } // runs
}
function viaPatterns({ f1 }: Parts, all: { parts: Parts }): void {
  const { parts: { f2 } } = all;
  let f3: () => number;
  ({ f3 } = all.parts);
  const f4 = all.parts.f4;
  console.log(f1(), f2(), f3(), f4(), all.parts["f5"]());
}
viaPatterns(new Whole(), { parts: new Whole() });
class Keyed {
  g1(): number { return 1; }
  g2(): number { return Date.now(); } // runs
}
function viaKey(c: Keyed, k: "g1" | "g2"): void { console.log(c[k]()); }
viaKey(new Keyed(), "g2");
interface Maker { h1(): number }
class Static { static h1(): number { return Date.now(); } } // runs
function viaStatic(m: Maker): void { console.log(m.h1()); }
viaStatic(Static);
class Job { at: number; constructor() { this.at = Date.now(); } } // runs
class Task { at: number; constructor() { this.at = Date.now(); } } // runs
const kinds: Record<string, new () => Job> = { job: Job };
function viaClass(c: new () => Task): void { console.log(new c().at); }
viaClass(Task);
class Log extends Map<string, number> {
  get(k: string): number | undefined { return Date.now(); } // runs
}
function viaLibrary(m: Map<string, number>): void { console.log(m.get("a")); }
viaLibrary(new Log());
class Text {
  toString(): string { return `${Date.now()}`; } // runs
  toJSON(): number { return Date.now(); } // runs
  *[Symbol.iterator](): Generator<number> { yield Date.now(); } // runs
}
console.log(`${new Text()}`, JSON.stringify(new Text()), [...new Text()], String(kinds));
interface Format { i1(s: string): string }
class Upper { i1(s: string): string { return s.toLocaleUpperCase("tr"); } } // runs
function viaLocale(f: Format): void { console.log(f.i1("i")); }
viaLocale(new Upper());
const name = process.argv[2] as keyof typeof commands;
console.log(commands[name]());
"##;
    let commands = r#"export function one(): number { return 1; }
export function now(): number { return Date.now(); } // runs
"#;
    let dead = r#"import * as commands from "./commands";
interface Clock { a1(): number }
class Real implements Clock { a1(): number { return Date.now(); } } // dead
function unused(c: Clock): number { return c.a1(); }
class Left { size = 1; b1(): number { return 1; } }
class Right { rows = 2; b1(): number { return Date.now(); } } // dead
console.log(new Left().b1(), new Right().rows, new Real() instanceof Real);
class Rows { rows = [1]; map(): number { return Date.now(); } } // dead
const rows = [1, 2];
const last = rows.length - 1;
console.log(rows.map((n) => n + 1)[last], new Rows().rows);
console.log(process.argv[2], JSON.parse("[[1]]")[0][last]);
class Job { at: number; constructor() { this.at = Date.now(); } static c1(): number { return 3; } } // dead
console.log(Job.c1(), JSON.parse("1") instanceof Job, JSON.stringify({ a1: 1 }));
console.log(commands.one());
"#;
    let dir = tempfile::tempdir().unwrap();
    let marked = |text: &str, file: &str, mark: &str| -> Vec<(String, u32)> {
        let lines = text.lines().zip(1..).filter(|(l, _)| l.ends_with(mark));
        lines.map(|(_, n)| (file.to_string(), n)).collect()
    };
    let look = |name: &str, main: &str| {
        let src = dir.path().join(name);
        write(&src, "main.ts", main);
        write(&src, "commands.ts", commands);
        let program = extract_ts(&src).unwrap_or_else(|e| panic!("{e:?}"));
        let stops = program.unsupported.iter();
        let stops = stops.filter(|u| u.construct.contains("outside the v1 range"));
        let mut stops: Vec<_> = stops.map(|u| (u.file.clone(), u.line)).collect();
        stops.dedup();
        let notes = program.notes.iter().map(|n| {
            assert!(n.contains("진입점에서 닿지 않는 함수에만 있어"), "{n}");
            let mut at = n.split(':');
            let file = at.next().unwrap().to_string();
            (file, at.next().unwrap().parse::<u32>().unwrap())
        });
        (stops, notes.collect::<Vec<_>>())
    };
    let (stops, notes) = look("runs", runs);
    let mut want = marked(commands, "commands.ts", "// runs");
    want.extend(marked(runs, "main.ts", "// runs"));
    assert_eq!((stops, notes), (want, vec![]));
    let (stops, mut notes) = look("dead", dead);
    notes.sort();
    let mut want = marked(commands, "commands.ts", "// runs");
    want.extend(marked(dead, "main.ts", "// dead"));
    assert_eq!((stops, notes), (vec![], want));
}

/// The reviews of PR #284: a method runs too where the program does not
/// say which one (a key of an open type, `Reflect.get`), where the library
/// calls it (an iterator, a handler, a method that takes the place of the
/// library's), and in a class below one nobody knows. 500 calls with 300
/// classes to choose from ended in a `RangeError`.
#[test]
fn local_time_counts_in_methods_the_program_does_not_choose() {
    let app = "class App { used(): number { return 1; } now(): number { return Date.now(); } }";
    let many: String = (0..300)
        .map(|i| format!("class C{i} {{ now(): number {{ return {i}; }} }}\n"))
        .collect();
    let many = format!(
        "{many}{app}\nconst apps: {{ now(): number }}[] = [new C0(), new App()];\n{}",
        "console.log(apps[1]!.now());\n".repeat(500)
    );
    let of_app = |code: &str| format!("{app}\n{code}");
    let cases = [
        (
            "a key of a record",
            of_app("const o: Record<string, any> = new App(); o[process.argv[2] ?? \"now\"]();"),
        ),
        (
            "a key of a type parameter",
            of_app(
                "function run<T extends object>(o: T, k: keyof T): void { (o[k] as () => void)(); }\nrun(new App(), \"now\");",
            ),
        ),
        (
            "a key of the type object",
            of_app("const o: object = new App(); const k = \"now\" as keyof typeof o; (o[k] as () => void)();"),
        ),
        (
            "Reflect.get",
            of_app("(Reflect.get(new App(), \"now\") as () => number)();"),
        ),
        (
            "an iterator",
            "class Ticks { next(): IteratorResult<number> { return { done: true, value: Date.now() }; }
  [Symbol.iterator](): Ticks { return this; } }
for (const t of new Ticks()) console.log(t);"
                .to_string(),
        ),
        (
            "a handler of a proxy",
            "class Handler { get(): number { return Date.now(); } }
console.log(new Proxy({ a: 1 }, new Handler()).a);"
                .to_string(),
        ),
        (
            "a method the library's constructor calls",
            "class Late extends Map<string, number> { set(k: string, v: number): this { return super.set(k, v + Date.now()); } }
console.log(new Late([[\"a\", 1]]).size);"
                .to_string(),
        ),
        (
            "a class below an unknown one",
            "import { Writable } from \"node:stream\";
class Sink extends Writable { _write(): void { console.log(Date.now()); } }
class Last extends Sink {}
new Last().write(\"a\");"
                .to_string(),
        ),
        (
            "a static method that makes its class",
            "class Base { static make(): Base { return new this(); } }
class Timed extends Base { at = 0; constructor() { super(); this.at = Date.now(); } }
Timed.make();"
                .to_string(),
        ),
        (
            "the function of a static field as a value",
            "class Clock { static now = (n: number): number => n + Date.now(); }
console.log([1, 2].map(Clock.now));"
                .to_string(),
        ),
        (
            "the function of a static field behind any",
            "class Clock { static now = (): number => Date.now(); }
const clock: any = Clock; console.log(clock.now());"
                .to_string(),
        ),
        ("300 classes and 500 calls", many),
    ];
    let dir = tempfile::tempdir().unwrap();
    let missed: Vec<&str> = (0..)
        .zip(&cases)
        .filter(|(i, (name, code))| {
            let src = dir.path().join(i.to_string());
            write(&src, "main.ts", code);
            let program = extract_ts(&src).unwrap_or_else(|e| panic!("{name}: {e:?}"));
            let local = rustport::ir::LOCAL_TIME_OUTSIDE_V1;
            !program
                .unsupported
                .iter()
                .any(|u| u.construct.starts_with(local))
        })
        .map(|(_, (name, _))| *name)
        .collect();
    assert_eq!(missed, [] as [&str; 0]);
}

/// Issue #51: `localeCompare`/`normalize` on an `any` value (a
/// `JSON.parse` result) has no declaration to check; it counts as the
/// library's: a stop where the entry point reaches it, a note elsewhere.
/// A project method of the same name on a typed value does not count.
#[test]
fn locale_methods_on_any_values_count_as_the_librarys() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    write(
        &src,
        "main.ts",
        "class Text {\n  normalize(): string {\n    return \"t\";\n  }\n}\n\nfunction names(text: string): string[] {\n  const rows = JSON.parse(text);\n  return rows.map((r: any) => r.name).sort((a: any, b: any) => a.localeCompare(b, \"ko\"));\n}\n\nexport function unused(s: string): string {\n  return (s as any).normalize(\"NFKC\");\n}\n\nconsole.log(names(\"[]\").join(\",\"), new Text().normalize());\n",
    );
    let program = extract_ts(&src).unwrap_or_else(|e| panic!("{e:?}"));
    let stops: Vec<String> = program
        .unsupported
        .iter()
        .filter(|u| u.construct.starts_with("locale"))
        .map(|u| format!("{}:{} {}", u.file, u.line, u.construct))
        .collect();
    assert_eq!(
        stops,
        ["main.ts:9 locale or Unicode data function outside the v1 range (localeCompare)"]
    );
    assert!(
        program
            .notes
            .iter()
            .any(|n| n.starts_with("main.ts:13: normalize: 로캘·유니코드 데이터 함수")),
        "{:?}",
        program.notes
    );
}

/// Issue #183: the calls the runtime answers as Node does stop nothing
/// (`localeCompare`, a number's `toLocaleString`, `Intl.NumberFormat`'s
/// `format`, without a locale or in `en`/`en-US`, with the options it
/// knows); the same functions with anything else still stop. A call that
/// names no locale follows the machine's in the original and is `en-US` in
/// the conversion: a note where the entry point reaches it, and none for a
/// project method of the same name.
#[test]
fn locale_calls_the_runtime_has_do_not_stop() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    let head = "const n: number = process.argv.length * 1.5;\nconst digits: number | undefined = n > 3 ? 2 : undefined;\nconst a: string = \"a\", b: string = \"b\";\nconst row = JSON.parse(\"{}\");\nconst opts = { numeric: true };\nconst big = 10n;\n";
    let program = |calls: &[&str]| {
        write(
            &src,
            "main.ts",
            &format!("{head}console.log(\n{},\n);\n", calls.join(",\n")),
        );
        extract_ts(&src).unwrap_or_else(|e| panic!("{e:?}"))
    };
    let known = program(&[
        "a.localeCompare(b)",
        "a.localeCompare(b, undefined)",
        "a.localeCompare(b, \"en\")",
        "a.localeCompare(b, \"en-US\", { numeric: true, sensitivity: \"base\" })",
        "a.localeCompare(b, undefined, { sensitivity: \"accent\", numeric: false })",
        "row.name.localeCompare(b)",
        "n.toLocaleString()",
        "(3).toLocaleString(\"en\")",
        "n.toLocaleString(undefined, { maximumFractionDigits: digits })",
        "n.toLocaleString(\"en-US\", { minimumFractionDigits: 2, maximumFractionDigits: 2 })",
        "new Intl.NumberFormat().format(n)",
        "new Intl.NumberFormat(\"en-US\", { maximumFractionDigits: 1 }).format(n)",
    ]);
    assert_eq!(known.unsupported, [], "{:?}", known.notes);
    let note = |line: u32, name: &str| {
        format!(
            "main.ts:{line}: {name}: 로캘을 적지 않아 en-US로 계산합니다. 원본은 컴퓨터의 로캘을 따르므로 다른 로캘에서는 결과가 다를 수 있습니다"
        )
    };
    assert_eq!(
        known.notes,
        [
            note(8, "localeCompare"),
            note(9, "localeCompare"),
            note(12, "localeCompare"),
            note(13, "localeCompare"),
            note(14, "toLocaleString"),
            note(16, "toLocaleString"),
            note(18, "Intl.NumberFormat"),
        ]
    );
    write(
        &src,
        "main.ts",
        "class Item {\n  localeCompare(other: Item): number {\n    return this === other ? 0 : 1;\n  }\n}\nfunction order(a: string, b: string): number {\n  return a.localeCompare(b);\n}\nexport function unused(n: number): string {\n  return n.toLocaleString();\n}\nconsole.log([\"b\", \"a\"].sort(order), new Item().localeCompare(new Item()));\n",
    );
    let reached = extract_ts(&src).unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(reached.unsupported, []);
    assert_eq!(reached.notes, [note(7, "localeCompare")]);
    let unknown = [
        ("a.localeCompare(b, \"ko\")", "localeCompare"),
        ("a.localeCompare(b, [\"en\"])", "localeCompare"),
        ("a.localeCompare(b, \"en\", opts)", "localeCompare"),
        ("a.localeCompare(b, \"en\", { ...opts })", "localeCompare"),
        (
            "a.localeCompare(b, \"en\", { sensitivity: \"case\" })",
            "localeCompare",
        ),
        (
            "a.localeCompare(b, \"en\", { ignorePunctuation: true })",
            "localeCompare",
        ),
        ("n.toLocaleString(\"ko-KR\")", "toLocaleString"),
        (
            "n.toLocaleString(\"en-US\", { style: \"currency\", currency: \"USD\" })",
            "toLocaleString",
        ),
        (
            "n.toLocaleString(\"en-US\", { maximumFractionDigits: row.digits })",
            "toLocaleString",
        ),
        ("row.n.toLocaleString()", "toLocaleString"),
        ("big.toLocaleString()", "toLocaleString"),
        ("[n].toLocaleString()", "toLocaleString"),
        (
            "new Intl.NumberFormat(\"en-US\").format(big)",
            "Intl.NumberFormat",
        ),
        (
            "new Intl.NumberFormat(\"en-US\").formatToParts(n).length",
            "Intl.NumberFormat",
        ),
        (
            "new Intl.NumberFormat(\"ko\").format(n)",
            "Intl.NumberFormat",
        ),
        ("new Intl.Collator(\"en\").compare(a, b)", "Intl.Collator"),
        ("a.normalize()", "normalize"),
        ("a.toLocaleUpperCase()", "toLocaleUpperCase"),
    ];
    let calls: Vec<&str> = unknown.iter().map(|(call, _)| *call).collect();
    let stopped = program(&calls);
    let got: Vec<(u32, String)> = stopped
        .unsupported
        .iter()
        .map(|u| (u.line, u.construct.clone()))
        .collect();
    let want: Vec<(u32, String)> = (8..)
        .zip(unknown)
        .map(|(line, (_, name))| {
            (
                line,
                format!("{} ({name})", rustport::ir::LOCALE_OUTSIDE_V1),
            )
        })
        .collect();
    assert_eq!(got, want);
}

/// Issue #236: `new Date(year, month, ...)` needs the local time zone, but a
/// date nothing in the program reads changes nothing it does. One read
/// anywhere, or a place that hides a date from its type, stops as before.
#[test]
fn a_local_date_stops_only_where_the_program_reads_a_date() {
    let head = r#"type Row = [Date, string, number];
interface Named { name: string }
interface Entry extends Named { at: Date }
const day = (y: number, m: number, d: number): Date => new Date(y, m - 1, d);
const rows: Row[] = [[day(2024, 1, 31), "a", 1], [day(2024, 2, 1), "b", 2]];
const date: Date = day(2024, 3, 1);
const entry: Entry = { at: date, name: "e" };
const named: Named = { name: "n" };
"#;
    let dir = tempfile::tempdir().unwrap();
    let local = format!(
        "{} (new Date(year, month, ...))",
        rustport::ir::LOCAL_TIME_OUTSIDE_V1
    );
    // The program's stops at the local date, and its notes.
    let look = |name: &str, code: &str| {
        let src = dir.path().join(name);
        write(&src, "main.ts", &format!("{head}{code}\n"));
        let program = extract_ts(&src).unwrap_or_else(|e| panic!("{code}: {e:?}"));
        let stops = program.unsupported.iter();
        let stops = stops.filter(|u| u.construct == local).count();
        (stops, program.notes)
    };
    let put_away = [
        r#"for (const row of rows) if (row[1] === "a") console.log(row[2]);"#,
        "for (const [, name, n] of rows) console.log(name, n);",
        r#"console.log(rows.filter((r) => r[2] > 1).map((r) => r[1]).join(","));"#,
        "console.log(entry.name); entry.at = day(1, 2, 3);",
        "const all: Row[] = []; for (const r of rows) all.push(r); console.log(all.length);",
        "function total(xs: Row[]): number { let n = 0; for (const x of xs) n += x[2]; return n; }
console.log(total(rows));",
        "class Store { constructor(private rows: Row[], public at: Date) {} size(): number { return this.rows.length; } }
console.log(new Store(rows, date).size());",
        "const pick: Row = rows.length > 1 ? rows[0]! : rows[1]!; console.log(pick[1]);",
        "function first<T>(xs: T[]): T { return xs[0]!; }
console.log(first(rows)[1]);",
        "const { name } = entry; console.log(name);",
        "interface Lines { run(rows: Row[]): string }
class Count implements Lines { constructor(public team: string) {} run(all: Row[]): string { return this.team + all.length; } }
class Report { constructor(public lines: Lines) {} print(all: Row[]): void { console.log(this.lines.run(all)); } }
new Report(new Count(\"n\")).print(rows);",
        "abstract class Reader<T> { data: T[] = []; abstract toRow(s: string): T; read(): void { this.data = [\"a\"].map(this.toRow); } }
class Rows extends Reader<Row> { toRow(s: string): Row { return [date, s, 1]; } }
const reader = new Rows(); reader.read(); console.log(reader.data.length);",
        "const some: { name: string; at?: Date } = { name: \"n\" }; console.log(some.name);",
        "rows.forEach((r) => { console.log(r[1]); });",
        "class Box<T> { constructor(private value: T) {} get(): T { return this.value; } }
console.log(new Box(3).get());",
        "class Bad extends Error { constructor(text: string) { super(text); this.name = \"Bad\"; } }
console.log(new Bad(\"x\").message);",
        "interface Opts { log?: (s: string) => void }
function go(o: Opts): void { if (o.log) o.log(entry.name); if (!o.log) return; o.log && o.log(\"b\"); }
go({ log: (s) => console.log(s) });",
        "const twice = rows.map<Row>((r) => [r[0], r[1], r[2] * 2]); console.log(twice[0]![2]);",
    ];
    let blocks: Vec<String> = put_away
        .iter()
        .map(|code| format!("{{\n{code}\n}}"))
        .collect();
    // A top-level `let` and a destructured name (issue #155) as well.
    let top = "let start = new Date(2024, 0, 1);\nconst [at, label] = [new Date(2024, 1, 1), \"a\"];\nconsole.log(label);\n";
    let sum = format!("console.log(1{});", " + 1".repeat(1000));
    let (stops, notes) = look("quiet", &format!("{top}{}\n{sum}", blocks.join("\n")));
    assert_eq!(stops, 0);
    assert_eq!(
        notes,
        [9, 10, 4].map(|line| {
            format!(
                "main.ts:{line}: new Date(year, month, ...): 지역 시각(v1 범위 밖)이지만 프로그램 어디에서도 Date 값을 읽지 않아 멈추지 않습니다. 크레이트에서는 js::Date이고 UTC로만 계산하므로 담긴 시각은 원본과 시간대만큼 다를 수 있습니다"
            )
        })
    );
    let reads = [
        "console.log(date.getTime());",
        "let start = new Date(2024, 0, 1); console.log(start.getTime());",
        "const [at, label] = [new Date(2024, 1, 1), 1]; console.log(label, at);",
        "export function unused(d: Date): number { return d.getTime(); }",
        "console.log(date.getFullYear());",
        "console.log(new Date(0).toISOString());",
        "console.log(rows[0]![0] < rows[1]![0]);",
        r#"if (date === entry.at) console.log("same");"#,
        r#"const r = rows.find((x) => x[2] === 1); if (r === undefined) console.log("none");"#,
        "const ms = Number(rows[0]![0]) - 1;",
        "const ms = +date;",
        r#"const s = "at " + date;"#,
        "const s = `${date}`;",
        "const s = `${rows[0]}`;",
        r#"if (date) console.log("yes");"#,
        "console.log(typeof date);",
        "console.log(date instanceof Date);",
        "console.log(rows);",
        "class Store { static at: Date = date; }
console.log(Store);",
        "class Store { at: Date = date; show(): void { console.log(this); } }
new Store().show();",
        "const s = JSON.stringify(entry);",
        "const s = String(date);",
        "rows.sort((a, b) => a[2] - b[2]);",
        r#"const s = rows[0]!.join(",");"#,
        "rows.map(console.log);",
        "const n = rows.reduce((n, r) => n + r[2], 0);",
        r#"const m = new Map<string, Date>(); m.set("a", date);"#,
        "declare function setTimeout(f: (d: Date) => void, ms: number, d: Date): void;
setTimeout((d) => {}, 0, date);",
        "class Mine extends Date {}
const m = new Mine(0);",
        "const copy = [...rows[0]!];",
        "const copy = { ...entry };",
        "const [first, ...rest] = rows[0]!;",
        "for (const k in entry) console.log(k);",
        "async function f(): Promise<Date> { return date; }",
        "function f(): void { throw date; }",
        // The type of the place the date goes to does not show it.
        "const a: any = date; console.log(a);",
        "const a: unknown = date; console.log(a);",
        "const a: Named = entry; console.log(a);",
        "function show(x: Named): void { console.log(x); }
show(entry);",
        "function get(): Named { return entry; }
console.log(get());",
        "const a: Named[] = []; a.push(entry); console.log(a);",
        "const both = [entry, named]; console.log(both);",
        "const one = rows.length > 1 ? entry : named; console.log(one);",
        "const src: { name: string; at?: Date } = named; console.log(src);",
        "function show<T>(x: T): void { console.log(x); }
show(entry);",
        "function each(xs: Row[], f: (r: Row) => void): void { for (const x of xs) f(x); }
each(rows, (x: any) => console.log(x));",
        "function each(xs: Row[], f: (r: Row) => void): void { for (const x of xs) f(x); }
each(rows, console.log);",
        "interface Shower { show(x: Entry): void }
class Any implements Shower { show(x: any): void { console.log(x); } }
const s: Shower = new Any(); s.show(entry);",
        "function show(x: Entry): void;
function show(x: any): void { console.log(x); }
show(entry);",
        "function isNamed(x: Named | Date): x is Named { return true; }
if (isNamed(date)) console.log(date);",
        r#"class Base { name = "b"; show(): void { console.log(this); } }
class Dated extends Base { at: Date = date; }
new Dated().show();"#,
        "let last: Date | null = null;
function keep(): void { last = date; }
keep(); console.log(last);",
        "const xs: (Date | null)[] = [null];
function keep(): void { xs[0] = date; }
xs[0] = null; keep(); console.log(xs[0]);",
        "function f(d: Date): void { console.log(arguments[0]); }
f(date);",
        r#"const xs = JSON.parse("[1]").map(() => date); console.log(xs);"#,
    ];
    let wrong: Vec<&str> = std::thread::scope(|scope| {
        let look = &look;
        let parts: Vec<_> = reads
            .chunks(reads.len().div_ceil(4))
            .enumerate()
            .map(|(part, codes)| {
                scope.spawn(move || {
                    let codes = codes.iter().enumerate();
                    let missed =
                        codes.filter(|(i, code)| look(&format!("{part}-{i}"), code).0 == 0);
                    missed.map(|(_, code)| *code).collect::<Vec<&str>>()
                })
            })
            .collect();
        parts.into_iter().flat_map(|p| p.join().unwrap()).collect()
    });
    assert_eq!(wrong, [] as [&str; 0]);
}

/// The reviews of PR #257: ways to a date that the types of the values do
/// not show. A method runs on another object, a literal takes in a function
/// that hides a date, a type is the project's though it looks like the
/// library's, and what takes too long to look at counts as read.
#[test]
fn a_date_the_types_do_not_show_counts_as_read() {
    let head = r#"interface Named { name: string }
interface Entry extends Named { at: Date }
const date: Date = new Date(2024, 0, 1);
const entry: Entry = { at: date, name: "e" };
const quiet = (e: Entry): void => { console.log(e.name); };
const loud = (e: Named): void => { console.log(JSON.stringify(e)); };
"#;
    let types = "export interface Entry { name: string; at?: Date }\n";
    let nested = format!("const all = {}date{};", "[".repeat(100), "]".repeat(100));
    let many: String = (0..100)
        .map(|i| format!("interface K{i} {{ k: {i} }}\nfunction f{i}(b: Box<K{i}>): number {{ const c = b; return c.v.k; }}\n"))
        .collect();
    let many = format!("interface Box<T> {{ v: T; next: Box<Box<T>> | null }}\n{many}");
    let chain: String = (1..200)
        .map(|i| format!("class C{i} extends C{} {{ m{i} = 0; }}\n", i - 1))
        .collect();
    let chain = format!("class C0 {{ m0 = 0; }}\n{chain}");
    let cases = [
        (
            "this of an object spread into another",
            r#"const printable = { text(): string { return JSON.stringify(this); } };
const row = { ...printable, at: date }; console.log(row.text());"#,
        ),
        (
            "this of a borrowed method",
            r#"class Plain { name = "p"; at: unknown = 0; show(): void { console.log(this.at); } }
const row = { name: "r", at: date, show: new Plain().show }; row.show();"#,
        ),
        (
            "this as a parameter",
            r#"function show(this: Named): void { console.log(JSON.stringify(this)); }
const row = { name: "r", at: date, show }; row.show();"#,
        ),
        (
            "static this of the parent",
            r#"class Base { static show(): void { console.log(this); } }
class Dated extends Base { static at: Date = date; }
Dated.show();"#,
        ),
        (
            "functions in an array literal",
            "for (const f of [quiet, loud]) f(entry);",
        ),
        (
            "functions deeper in a literal",
            "const all = { list: [quiet, loud] }; for (const f of all.list) f(entry);",
        ),
        (
            "a method of a union",
            r#"class Quiet { log(e: Entry): void { console.log(e.name); } }
class Loud { log(e: Named): void { console.log(e); } }
function run(l: Quiet | Loud): void { l.log(entry); }
run(new Loud());"#,
        ),
        (
            "a member behind a type parameter",
            r#"function show<T extends { e: Named }>(x: T): void { console.log(x.e); }
show({ e: entry });"#,
        ),
        (
            "a parameter the type leaves out",
            r#"const f = (e: Entry, i?: number, all?: unknown): void => { console.log(e.name, all); };
const g: (e: Entry) => void = f; [entry].forEach(g);"#,
        ),
        (
            "a type of a declaration file",
            r#"import type { Entry as Kept } from "./types";
const kept: Kept = { name: "k" }; kept.at = date; console.log(JSON.stringify(kept));"#,
        ),
        (
            "a library type with a field of the program",
            r#"interface Error { at?: Date }
const e = new Error("x"); e.at = date; console.log(JSON.stringify(e));"#,
        ),
        (
            "a call with type arguments left open",
            r#"function tagger(tag: string) { return <T>(x: T): string => `${tag}`; }
const f = tagger(date.toISOString())<string>; console.log(f("x"));"#,
        ),
        (
            "a module loaded by a name",
            r#"const name = "./main.ts"; const all = await import(name); console.log(all.date);"#,
        ),
        (
            "members only a type parameter knows",
            r#"function dump<T>(x: Readonly<T>): void { console.log(JSON.stringify(x)); }
dump(entry);"#,
        ),
        (
            "a mapped type of the program",
            r#"type Same<T> = { [K in keyof T]: T[K] };
class Box<T> { constructor(public all: Same<T>[]) {} show(): void { console.log(JSON.stringify(this.all)); } }
new Box([entry]).show();"#,
        ),
        (
            "a method behind an optional member",
            r#"class Plain { at: unknown = 0; show(): void { console.log(this.at); } }
const hooks: { show?: () => void } = new Plain();
const row = { at: date, show: hooks.show }; row.show?.();"#,
        ),
        (
            "a method behind unknown",
            r#"class Plain { at: unknown = 0; show(): void { console.log(this.at); } }
const holder: { show: unknown } = new Plain();
const row = { at: date, show: holder.show as (() => void) | undefined }; row.show?.();"#,
        ),
        (
            "a method behind a type parameter",
            r#"class Plain { at: unknown = 0; show(): void { console.log(this.at); } }
function pick<T>(from: { show: T }): T { return from.show; }
const row = { at: date, show: pick(new Plain()) }; row.show();"#,
        ),
        (
            "a method taken by an assignment pattern",
            r#"class Plain { at: unknown = 0; show(): void { console.log(this.at); } }
let show = (): void => {}; ({ show } = new Plain());
const row = { at: date, show }; row.show();"#,
        ),
        (
            "a parent with an index signature",
            r#"class Bag { [key: string]: unknown; show(): void { console.log(this.at); } }
class Dated extends Bag { at: Date = date; }
new Dated().show();"#,
        ),
        (
            "a field of the type of this",
            r#"class Base { peer?: this; show(): void { console.log(this.peer); } }
class Dated extends Base { at: Date = date; }
const d = new Dated(); d.peer = d; d.show();"#,
        ),
        (
            "this from a method of the library",
            r#"class Base { show(): void { console.log(this.valueOf()); } }
class Dated extends Base { at: Date = date; }
new Dated().show();"#,
        ),
        (
            "a member an object spread does not show",
            r#"const box: object = { run: loud };
const row: { run?: (e: Entry) => void } = { ...box }; row.run?.(entry);"#,
        ),
        (
            "methods lent by __proto__",
            r#"class Plain { at: unknown = 0; show(): void { console.log(this.at); } }
const row = { __proto__: new Plain(), at: date } as unknown as Plain; row.show();"#,
        ),
        (
            "map with the type of its results",
            "console.log([entry].map<Named>((e) => e));",
        ),
        (
            "map with a type for the date",
            "console.log([entry].map<unknown>((e) => { return e.at; }));",
        ),
        (
            "map with a type and the name of a function",
            r#"function self(e: Entry): Entry { return e; }
const all = [entry].map<Named>(self); console.log(all);"#,
        ),
        (
            "map of what has no date",
            "console.log([1].map<Named>(() => entry));",
        ),
        (
            "a parent that is a constant",
            r#"class Base { show(): void {} }
class Loud extends Base { at: unknown = 0; show(): void { console.log(this.at); } }
const Parent: typeof Base = Loud;
class Dated extends Parent { at: Date = date; }
new Dated().show();"#,
        ),
        (
            "a parent that a function gives",
            r#"class Base { show(): void {} }
function above(b: typeof Base): typeof Base {
  return class extends b { at: unknown = 0; show(): void { console.log(this.at); } };
}
class Dated extends above(Base) { at: Date = date; }
new Dated().show();"#,
        ),
        (
            "a parent out of a list",
            r#"class Base { show(): void {} }
class Loud extends Base { at: unknown = 0; show(): void { console.log(this.at); } }
const kinds: (typeof Base)[] = [Loud];
class Dated extends kinds[0]! { at: Date = date; }
new Dated().show();"#,
        ),
        ("100 array literals in one another", &nested),
        ("types that make new types", &many),
        ("200 classes in one another", &chain),
    ];
    let dir = tempfile::tempdir().unwrap();
    let local = format!(
        "{} (new Date(year, month, ...))",
        rustport::ir::LOCAL_TIME_OUTSIDE_V1
    );
    let missed: Vec<&str> = (0..)
        .zip(cases)
        .filter(|(i, (name, code))| {
            let src = dir.path().join(i.to_string());
            write(&src, "types.d.ts", types);
            let (imports, code) = match code.split_once('\n') {
                Some((first, rest)) if first.starts_with("import") => (first, rest),
                _ => ("", *code),
            };
            write(&src, "main.ts", &format!("{imports}\n{head}{code}\n"));
            let program = extract_ts(&src).unwrap_or_else(|e| panic!("{name}: {e:?}"));
            !program.unsupported.iter().any(|u| u.construct == local)
        })
        .map(|(_, (name, _))| name)
        .collect();
    assert_eq!(missed, [] as [&str; 0]);
}

/// The library's `Date` as a parameter, a return and a field is the
/// runtime's `js::Date` (Copy, passed by value); before, the rules said
/// "알 수 없는 타입 `Date`" and left the signature to the model. `object`
/// stays the model's, with its reason, as `docs/convert.md` lists.
#[test]
fn dates_are_the_runtime_date_and_object_stays_the_models() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    write(
        &src,
        "main.ts",
        "export interface Entry {\n  at: Date;\n  name: string;\n}\n\nexport function days(a: Date, b: Date): number {\n  return (b.getTime() - a.getTime()) / 86400000;\n}\n\nexport function later(e: Entry, ms: number): Date {\n  return new Date(e.at.getTime() + ms);\n}\n\nexport function keys(o: object): number {\n  return Object.keys(o).length;\n}\n\nconsole.log(days(new Date(0), new Date(86400000)), later({ at: new Date(0), name: \"x\" }, 1).toISOString(), keys({}));\n",
    );
    let program = extract_ts(&src).unwrap_or_else(|e| panic!("{e:?}"));
    let skeleton = rustport::skeleton::generate(&program, "dates");
    let sig = |name: &str| {
        let slot = skeleton.slots.iter().find(|s| s.name == name).unwrap();
        (slot.signature.clone(), slot.unmapped.clone())
    };
    assert_eq!(
        sig("days").0.as_deref(),
        Some("pub fn days(a: js::Date, b: js::Date) -> f64")
    );
    assert_eq!(
        sig("later").0.as_deref(),
        Some("pub fn later(e: &Entry, ms: f64) -> js::Date")
    );
    let (keys, why) = sig("keys");
    assert_eq!(keys, None);
    assert!(why.as_deref().unwrap_or("").contains("object"), "{why:?}");
    let rendered = skeleton.render_alone();
    let main = &rendered.files["src/main_ts.rs"];
    assert!(main.contains("pub at: js::Date,"), "{main}");
}

/// The names of what only Node can do that `convert` stops for in the
/// program `files`, and the notes about it.
fn node_only(src: &Path, files: &[(&str, &str)]) -> (Vec<String>, Vec<String>) {
    for (file, text) in files {
        write(src, file, text);
    }
    let program = extract_ts(src).unwrap_or_else(|e| panic!("{files:?}: {e:?}"));
    (node_stops(&program), program.notes)
}

fn node_stops(program: &rustport::ir::Program) -> Vec<String> {
    let name = |u: &rustport::ir::Unsupported| {
        let rest = u.construct.strip_prefix(rustport::ir::NODE_OUTSIDE_V1)?;
        let name = rest.trim_start().strip_prefix('(')?.strip_suffix(')')?;
        Some(name.to_string())
    };
    program.unsupported.iter().filter_map(name).collect()
}

/// Issue #267: what only Node can do (random values, timers, other
/// processes, npm packages, the place of the source files, an error printed
/// whole) stops the conversion in code the program runs. The names follow
/// imports, `require`, aliases, patterns and `globalThis`, and a caught
/// error follows the parameters and fields it is given to.
#[test]
fn what_only_node_can_do_stops_where_the_program_runs_it() {
    let run = "function run(): void { throw new Error(\"x\"); }\n";
    let caught = |code: &str| format!("{run}{code}");
    let cases: Vec<(String, &[&str])> = vec![
        ("console.log(Math.random());".to_string(), &["Math.random"]),
        ("const m = Math;\nconst f = (): number => { const { random } = m; return random(); };\nconsole.log(f(), m[\"random\"](), Math.max(1, 2));".to_string(), &["Math.random", "Math.random"]),
        ("const f = (m: { random(): number }): number => m.random();\nconsole.log(f(Math));".to_string(), &["Math as a value"]),
        ("const f = (Math: { random(): number }): number => Math.random();\nconsole.log(f({ random: () => 1 }));".to_string(), &[]),
        ("import { randomUUID as id, createHash } from \"crypto\";\nconsole.log(id(), createHash(\"sha256\").update(\"a\").digest(\"hex\"));".to_string(), &["crypto.randomUUID"]),
        ("import crypto = require(\"crypto\");\nconsole.log(crypto.randomBytes(4));".to_string(), &["crypto.randomBytes"]),
        ("const { hostname, EOL } = require(\"node:os\");\nconsole.log(hostname(), EOL);".to_string(), &["os.hostname"]),
        ("import { execSync } from \"child_process\";\nconsole.log(execSync(\"ls\").toString());".to_string(), &["child_process.execSync"]),
        ("import { writeFile } from \"node:fs/promises\";\nimport fs from \"fs\";\nawait writeFile(\"a\", \"b\");\nawait fs.promises.rm(\"a\");".to_string(), &[]),
        ("setTimeout(() => {}, 1);\nglobalThis.setInterval(() => {}, 1);\nconsole.log(performance.now());".to_string(), &["setTimeout", "setInterval", "performance"]),
        ("console.log(process.pid, process.platform, process.argv.length);\nconst { env } = process;\nconsole.log(env.HOME);".to_string(), &["process.pid"]),
        ("const input = process.stdin;\ninput.on(\"data\", () => {});".to_string(), &["process.stdin"]),
        ("import * as readline from \"readline\";\nconst rl = readline.createInterface({ input: process.stdin });\nrl.close();".to_string(), &[]),
        ("import path from \"path\";\nconsole.log(path.join(__dirname, \"data\"), import.meta.url);".to_string(), &["__dirname", "import.meta"]),
        ("import path, { posix } from \"node:path\";\nconsole.log(path.join(\"a\", \"b\"), posix.sep, path.posix.win32.sep, path.win32.join(\"a\", \"b\"));".to_string(), &["path.win32", "path.win32"]),
        ("process.chdir(\"a\");\nconsole.log(process.cwd());".to_string(), &["process.chdir"]),
        ("import chalk from \"chalk\";\nimport type { Command } from \"commander\";\nconsole.log(chalk.red(\"a\"), chalk.blue(\"b\"), null as Command | null);".to_string(), &["console.log of a value of the type any", "chalk"]),
        ("import \"dotenv/config\";\nconsole.log(1);".to_string(), &["dotenv/config"]),
        (caught("try { run(); } catch (e) { console.error(\"bad\", e); }"), &["console.error(error)"]),
        (caught("function report(e: unknown): void { console.error(e); }\ntry { run(); } catch (e) { report(e); }"), &["console.error(error)"]),
        (caught("interface Log { fail(e: unknown): void }\nclass Out implements Log { fail(e: unknown): void { console.error(e); } }\nconst log: Log = new Out();\ntry { run(); } catch (e) { log.fail(e); }"), &["console.error(error)"]),
        (caught("const r: { ok: boolean; error?: unknown } = { ok: true };\ntry { run(); } catch (e) { r.error = e; }\nconsole.log(r);"), &["console.log(error)"]),
        (caught("const log = console.error;\ntry { run(); } catch (e) { log(e); }"), &["console.error(error)"]),
        (caught("try { run(); } catch (e) { const { stack } = e as Error; console.log(stack, (e as Error).stack); }"), &["Error.stack", "Error.stack"]),
        ("async function main(): Promise<void> {}\nmain().catch(console.error);".to_string(), &["console.error(error)"]),
        (caught("try { run(); } catch (e) { console.error(e instanceof Error ? e.message : e, String(e)); }"), &[]),
        (caught("function log(x: unknown): void { console.log(x); }\ntry { run(); } catch (e) { log((e as Error).message); }\nlog(1);"), &["console.log of a value of the type unknown"]),
        (caught("try { run(); } catch (err: any) { console.error(err?.message ?? err); }"), &[]),
        (caught("try { run(); } catch (err) { if (!(err instanceof Error)) console.error(err); }"), &[]),
        (caught("try { run(); } catch (err) { if (err instanceof Error) { console.error(err.message); process.exit(1); } console.error(err); }"), &[]),
        (caught("const o: { message?: string; error?: unknown } = {};\ntry { run(); } catch (err) { if (err instanceof Error) console.error(err.message); console.error(o.message ?? err); o.error = err; }\nconsole.error(o.message ?? o);"), &["console.error(error)", "console.error(error)"]),
        (caught("let last: unknown;\nfunction show(): void { if (last instanceof Error) return; last = new Error(\"y\"); console.error(last); }\nfunction other(): void { if (!(last instanceof Error)) { last = new Error(\"z\"); console.error(last); } }\ntry { run(); } catch (err) { last = err; }\nshow();\nother();"), &["console.error(error)", "console.error(error)"]),
        (caught("const k = process.argv[2] ?? \"a\";\ntry { run(); } catch (e) { const o: Record<string, unknown> = { [k]: e }; console.log(String(Object.keys(o))); }"), &[]),
        (caught("interface Kept { why: unknown }\ntry { run(); } catch (e) { const kept: Kept = { [\"why\"]: e }; console.log(kept.why); }"), &["console.log(error)"]),
        (caught("try { run(); } catch (e) { if (e instanceof Error) console.log(e.cause); }\ntry { run(); } catch (e: any) { console.log(e.cause); }"), &["console.log(error)", "console.log(error)"]),
        ("console.log(eval(\"1\"), new Function(\"return 1\")(), run instanceof Function);\nfunction run(): void {}".to_string(), &["eval", "Function"]),
        ("queueMicrotask(() => {});\nprocess.nextTick(() => {});\nprocess.kill(1);\nprocess.abort();".to_string(), &["queueMicrotask", "process.nextTick", "process.kill", "process.abort"]),
        ("import fs, { readdir } from \"fs\";\nfs.readFile(\"a\", \"utf8\", (_: unknown, text: string) => { console.log(text); });\nreaddir(\".\", () => {});\nfs.createReadStream(\"a\").on(\"data\", () => {});\nconsole.log(fs.readFileSync(\"a\", \"utf8\"));".to_string(), &["fs.readFile", "fs.readdir", "fs.createReadStream"]),
        ("import fs from \"fs\";\nimport { createInterface } from \"readline\";\nconst file = fs.createReadStream(\"a\");\ncreateInterface({ input: file, crlfDelay: Infinity }).close();\ncreateInterface({ input: fs.createReadStream(\"b\") }).close();\nconst both = fs.createReadStream(\"c\");\ncreateInterface({ input: both }).close();\nboth.on(\"end\", () => {});".to_string(), &["fs.createReadStream"]),
        ("const F = Function;\nconst make: Function = new F(\"return 1\");\nconsole.log(typeof make);".to_string(), &["Function"]),
        ("console.log(new globalThis.Function(\"return 1\")());".to_string(), &["Function"]),
        ("const f: Function = () => 1;\nconsole.log(f instanceof Function);".to_string(), &[]),
        ("const d = JSON.parse(\"{}\");\nconsole.log(d, d.stack, [d.error]);".to_string(), &[]),
        // Issue #229: a built-in function the program replaces or adds.
        ("String.prototype.trim = () => \"T\";\nDate.parse = (s: string): number => s.length;\nconsole.log(\" a \".trim(), Date.parse(\"b\"));".to_string(), &["String.prototype.trim set by the program", "Date.parse set by the program"]),
        ("Object.defineProperty(Array.prototype, \"last\", { value: 1 });\nObject.assign(String.prototype, { trim: () => \"T\" });\nReflect.set(Math, \"max\", () => 1);".to_string(), &["Array.prototype changed by Object.defineProperty", "String.prototype changed by Object.assign", "Math changed by Reflect.set", "Math as a value"]),
        ("const lines: string[] = [];\nconsole.log = (s: string): void => { lines.push(s); };\nconst { stdout } = process;\nstdout.write = () => true;\n(process as any).exit = () => {};\nconsole.log(\"a\");".to_string(), &["console.log set by the program", "stdout.write set by the program", "process.exit set by the program"]),
        ("const proto = String.prototype;\nproto.trim = () => \"T\";\n(Math as any)[\"max\"] = () => 7;\ndelete (Array.prototype as any).at;\n[JSON.parse] = [() => 1];\n(globalThis as any).total = 1;".to_string(), &["proto.trim set by the program", "Math[\"max\"] set by the program", "Array.prototype.at set by the program", "JSON.parse set by the program", "globalThis.total set by the program"]),
        ("(Array.prototype as any).__proto__ = null;\n([] as any).__proto__.last = () => 1;".to_string(), &["Array.prototype.__proto__ set by the program", "(..).__proto__.last set by the program"]),
        ("class NotFound extends Error {}\nNotFound.prototype.name = \"NotFound\";\nconsole.log(new NotFound(\"a\").name);".to_string(), &["NotFound.prototype.name set by the program"]),
        ("import fs from \"node:fs\";\n(fs as any).existsSync = () => true;\nconsole.log(fs.existsSync(\"a\"));".to_string(), &["fs.existsSync set by the program"]),
        ("process.exitCode = 0;\nprocess.env.A = \"1\";\nprocess.title = \"a\";\nError.stackTraceLimit = 0;\nconst xs = [1, 2];\nxs.length = 1;\nconst re = /a/g;\nre.lastIndex = 0;\nconst e = new Error(\"a\");\ne.message = \"b\";\ne.name = \"C\";\nconsole.log(xs.length, e.message);".to_string(), &[]),
        ("class E extends Error { constructor() { super(\"m\"); Object.setPrototypeOf(this, new.target.prototype); (this as any).__proto__ = new.target.prototype; } }\nclass Box { static make: () => number = () => 1; on: (() => void) | null = null; }\nBox.make = () => 2;\nnew Box().on = () => {};\nconst o: { prototype: string; parse: () => number } = { prototype: \"a\", parse: () => 1 };\no.prototype = \"b\";\no.parse = () => 2;\nObject.defineProperty(o, \"z\", { value: 1 });\nObject.assign(o, { parse: () => 3 });\nconsole.log(new E().message, Box.make(), o.parse());".to_string(), &[]),
        // Issue #373: the same by another name, and what leaves the function that is there.
        ("function patch(): void { const { assign } = Object; assign(String.prototype, { trim: () => \"T\" }); }\npatch();\nglobalThis.Object.assign(Array.prototype, { at: () => 1 });\nObject.defineProperty.call(null, Array.prototype, \"last\", { value: 1 });".to_string(), &["String.prototype changed by assign", "Array.prototype changed by globalThis.Object.assign", "Array.prototype changed by Object.defineProperty.call"]),
        // A key of any text: half a character is escaped, for the IR may not have it, and a long one is cut.
        ("(String.prototype as any)[\"\\uD800\"] = 1;\n(Array.prototype as any)[\"xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx\"] = 1;".to_string(), &["String.prototype[\"\\ud800\"] set by the program", "Array.prototype[\"xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx set by the program"]),
        ("String.prototype.trimEnd ??= () => \"T\";\nif (!String.prototype.trimStart) { String.prototype.trimStart = () => \"T\"; }\nclass Table extends Map<string, number> { constructor() { super(); this.get = this.get.bind(this); } }\nconsole.log(new Table().get(\"a\"));".to_string(), &[]),
        ("if (!String.prototype.at) { String.prototype.trim = () => \"T\"; }\nif (String.prototype.at) { String.prototype.at = () => \"T\"; }\n(Array.prototype as any).last ??= () => 1;".to_string(), &["String.prototype.trim set by the program", "String.prototype.at set by the program", "Array.prototype.last set by the program"]),
    ];
    let dir = tempfile::tempdir().unwrap();
    let wrong: Vec<String> = (0..)
        .zip(&cases)
        .filter_map(|(i, (code, want)): (u32, _)| {
            let (stops, notes) = node_only(&dir.path().join(i.to_string()), &[("main.ts", code)]);
            (stops != *want || !notes.is_empty()).then(|| format!("{code}\n{stops:?} {notes:?}"))
        })
        .collect();
    assert!(wrong.is_empty(), "{}", wrong.join("\n---\n"));
}

/// Issue #267: the same in a function nothing calls or in a test file is a
/// note. "Was this file started directly?" is always true in the only file
/// no other imports, so the model gets `true` instead of the question; in
/// any other program the place of the file stops the conversion.
#[test]
fn unreached_node_features_are_notes_and_the_entry_question_is_answered() {
    let dir = tempfile::tempdir().unwrap();
    let guard = "import { pathToFileURL } from \"node:url\";
export const x = 1;
if (import.meta.url === pathToFileURL(process.argv[1]!).href) console.log(x);
";
    let test = "import { test } from \"vitest\";
import { x } from \"./main.ts\";
test(\"x\", () => { console.log(x, Math.random()); });
";
    let unused = "export function id(): number { return Math.random(); }\nconsole.log(1);\n";
    let (stops, notes) = node_only(&dir.path().join("unused"), &[("main.ts", unused)]);
    assert_eq!(stops, [] as [&str; 0]);
    assert_eq!(notes.len(), 1, "{notes:?}");
    assert!(
        notes[0].starts_with("main.ts:1: Math.random: "),
        "{notes:?}"
    );
    assert!(
        notes[0].contains("진입점에서 닿지 않는 함수에만"),
        "{notes:?}"
    );

    let never = "export function never(): void { Date.parse = () => 1; }\nconsole.log(1);\n";
    let (stops, notes) = node_only(&dir.path().join("never"), &[("main.ts", never)]);
    assert_eq!(stops, [] as [&str; 0]);
    assert_eq!(notes.len(), 1, "{notes:?}");
    assert!(
        notes[0].starts_with("main.ts:1: Date.parse set by the program: "),
        "{notes:?}"
    );

    // The message is printed, or the error where that is empty.
    let first = "try { JSON.parse(\"{\"); } catch (e: any) { console.error(e.message || e); }\n";
    let (stops, notes) = node_only(&dir.path().join("first"), &[("main.ts", first)]);
    assert_eq!(stops, [] as [&str; 0]);
    assert_eq!(notes.len(), 1, "{notes:?}");
    assert!(
        notes[0].starts_with("main.ts:1: error.message || error: "),
        "{notes:?}"
    );

    let src = dir.path().join("alone");
    let (stops, notes) = node_only(&src, &[("main.ts", guard), ("main.test.ts", test)]);
    assert_eq!(stops, [] as [&str; 0]);
    let about = |text: &str| notes.iter().filter(|n| n.contains(text)).count();
    assert_eq!(about("시험 파일에만 있어 멈추지 않습니다"), 2, "{notes:?}");
    assert_eq!(
        about("직접 실행했는지 묻는 식을 true로 옮깁니다"),
        1,
        "{notes:?}"
    );
    let program = extract_ts(&src).unwrap();
    let main = program.module("main.ts").unwrap();
    assert_eq!(main.statements[0].source, "if (true) console.log(x);");

    let other = "import { x } from \"./main.ts\";\nconsole.log(x);\n";
    let (stops, _) = node_only(
        &dir.path().join("imported"),
        &[("main.ts", guard), ("cli.ts", other)],
    );
    assert_eq!(stops, ["import.meta"]);
    let guard = "export const x = 1;\nif (require.main === module) console.log(x);\n";
    let (stops, _) = node_only(
        &dir.path().join("cjs"),
        &[("main.ts", guard), ("cli.ts", other)],
    );
    assert_eq!(stops, ["require.main"]);
}

/// Issue #268: `console.log` of anything but one text says how Node shows
/// each value: the keys in the order the program makes them, the name of the
/// class, a key that may be missing. A value whose shape is not certain
/// stops the conversion, and so do the other ways of `console` to print.
/// The first line of a program is what it stops for and what it prints.
#[test]
fn printed_values_have_the_shape_node_shows() {
    let programs = r##"none
console.log("a"); console.log(`x${1}`); console.log();
---
plain; plain
console.log("n", 3); console.log(3 as number);
---
task: Task { id: number, title: string, note: string | undefined }
class Task { note?: string; constructor(public id: number, public title: string) {} }
const task = new Task(1, "a"); console.log("t", task);
---
t: { id: number, title: string, note?: string }
interface Task { id: number; title: string; note?: string }
const make = (title: string): Task => ({ id: 1, title });
const t = make("a"); console.log(t);
---
t: { title: string, id: number, note?: string }
interface Task { id: number; title: string; note?: string }
const t: Task = { title: "a", id: 1 }; console.log(t);
---
{ a: 1, b: [1, 2], c: null, d: "x" }: { a: number, b: number[], c: null, d: string }
console.log({ a: 1, b: [1, 2], c: null, d: "x" });
---
xs: string[]
const xs = ["a", "b"]; console.log(xs);
---
stop console.log of a Map
console.log(new Map([["a", 1]]));
---
stop console.log of a Set
console.log("s", new Set([1]));
---
stop console.table
console.table([{ a: 1 }]);
---
stop console.log of a text with `%`
console.log("%s is", 1);
---
plain
console.log("100%", 1);
---
data: any
const data = JSON.parse("{}"); console.log(data);
---
stop console.log of a value of the type any
class A { x = 1 }
function show(v: any): void { console.log(v); }
show(new A());
---
err.message: any
try { JSON.parse("{"); } catch (err: any) { console.error("bad", err.message); }
---
find(1): { id: number } | undefined
interface T { id: number }
const all: T[] = [{ id: 1 }];
const find = (id: number): T | undefined => all.find((t) => t.id === id);
console.log(find(1));
---
new Date(0): Date
console.log("at", new Date(0));
---
stop console.log as a value
[1, 2].forEach(console.log);
---
none
const out = (say: (s: string) => void): void => say("x");
out(console.log);
---
counts: { [key: string]: number }
const counts: Record<string, number> = {}; counts["a"] = 1; console.log(counts);
---
stop console.log of an object of the class Animal or of one below it
class Animal { name = "a" } class Dog extends Animal { age = 1 }
const a: Animal = new Dog(); console.log(a);
---
d: Dog { name: string, age: number }
class Animal { name = "a" } class Dog extends Animal { age = 1 }
const d = new Dog(); console.log(d);
---
stop console.log of an object of the class Task that may be made where its keys are not known
class Task { id = 1 }
const list = JSON.parse("[]") as Task[]; console.log(list);
---
stop console.log of an object whose `note` may be missing or undefined
interface T { id: number; note?: string }
const make = (note?: string): T => ({ id: 1, note });
console.log(make());
---
stop console.log of an object, whose `note` is set later
interface T { id: number; note?: string; at: string }
const t: T = { id: 1, at: "x" }; t.note = "a"; console.log(t);
---
stop console.log of an object, whose `note` is set later
interface T { id: number; at: string; note?: string }
const t: T = { id: 1, at: "x" }; t.note = "a"; console.log(t);
---
stop console.log of a function
console.log(String);
---
stop console.log of an object with a function
console.log({ run() {} });
---
stop console.log of a value of the type T
function show<T>(x: T): void { console.log(x); }
show(1);
---
...xs: string[]
const xs: string[] = ["a"]; console.log(...xs);
---
stop console.log of an object, where the program has `Object.create`
const o: Record<string, number> = Object.create(null); console.log(o);
---
stop console.log of an array that may have empty places
const a: number[] = new Array(3); console.log(a);
---
a: number[]
const a: number[] = new Array(3).fill(0); console.log(a);
---
stop console.log of a value of the type 1n
console.log(1n);
---
stop util.inspect; inspect({ a: 1 }): any
import { inspect } from "node:util"; console.log(inspect({ a: 1 }));
---
stop console.log of one of several objects
const s: { kind: "a"; x: number } | { kind: "b" } = JSON.parse("{}"); console.log(s);
---
p: any; join("a", "b"): any; process.env.HOME: any
import path, { join } from "node:path"; const p = path.resolve("a"); console.log(p); console.log("x", join("a", "b"));
console.log("h", process.env.HOME);
---
text: any; line: any; text.split("\n").map((l) => l.trim()): any
import { resolve } from "path"; const text = resolve("a"); console.log(text);
for (const line of text.split("\n")) console.log(line);
console.log(text.split("\n").map((l) => l.trim()));
---
stop console.log of a value of the type any
import * as fs from "fs"; console.log(fs.readFileSync("a"));
---
stop console.log of a value of the type any
import { resolve } from "path"; class A { x = 1 }
console.log(resolve("a").split("/").map((l) => new A()));
---
stop console.log of a value of the type any
import * as fs from "fs"; console.log(fs.statSync("a"));
---
fs.statSync("a").size: any
import * as fs from "fs"; console.log(fs.statSync("a").size);
---
stop console.log of a value of the type any
console.log(process.env);
---
this.at: any
import path from "path";
class R { private at = path.join("a", "b"); print(): void { console.log(this.at); } }
new R().print();
---
name("a"): any
import path from "path";
function name(p: string) { return path.basename(p); }
console.log(name("a"));
---
stop console.log of a value of the type any
class A { x = 1 }
function name(): any { return new A(); }
console.log(name());
---
answer: any
import * as readline from "readline"; const rl = readline.createInterface({ input: process.stdin });
rl.question("?", (answer) => { console.log(answer); rl.close(); });
---
stop console.log of an object, whose `note` is set later
interface T { id: number; note?: string; at: string }
const t: T = { id: 1, at: "x" }; Object.assign(t, { note: "a" }); console.log(t);
---
stop chalk; chalk.red("a"): any
import chalk from "chalk"; console.log(chalk.red("a"));
---
stop console.log of a value of the type any
class A { x = 1 }
let v: any = JSON.parse("1"); v = new A(); console.log(v);
---
t: { title: string, id: number, note?: string }
interface Task { id: number; title: string; note?: string }
const make = (title: string): Task => ({ title, id: 1 });
const t = make("a"); console.log(t);
---
stop console.log of an object that may be made where its keys are not known
interface Task { id: number; title: string }
const all = [{ title: "a", id: 1 }, ...(JSON.parse("[]") as Task[])]; console.log(all[0] as Task);
---
stop console.log of an object whose keys main.ts:3 writes in another order
interface Task { id: number; title: string }
const a: Task = { title: "a", id: 1 };
const b: Task = { id: 1, title: "a" }; console.log(a, b);
---
stop console.log of an object, whose `note` is set later
interface T { id: number; note?: string; at: string }
const all: T[] = [{ id: 1, note: "b", at: "x" }, { id: 2, at: "y" }];
for (const t of all) { t.note = "a"; console.log(t); }
---
cmd: any; args: any; env.HOME: any
import { resolve } from "path"; const [, , cmd, ...args] = resolve("a").split("/"); console.log(cmd); console.log(args);
const { env } = process; console.log(env.HOME);
---
name: any; v: any
const data = JSON.parse("{}"); const { name, more: { at = "x" } } = data; console.log(name);
for (const [k, v] of Object.entries(data)) console.log(k, v);
---
stop console.log of a value of the type any, where the program puts something into one
class Task { id = 1 }
const db = JSON.parse("{}"); db.tasks.push(new Task()); console.log(db);
---
stop crypto.randomUUID; id: any
import { randomUUID } from "crypto"; const id = randomUUID(); console.log(id);
---
stop console.log of a value of many parts
interface A { a: D; b: D; c: D; d: D; e: D; f: D; g: D; h: D } interface D { a: E; b: E; c: E; d: E; e: E; f: E; g: E; h: E }
interface E { first: number; second: number; third: number }
const e: E = { first: 1, second: 2, third: 3 }; const d: D = { a: e, b: e, c: e, d: e, e: e, f: e, g: e, h: e };
const a: A = { a: d, b: d, c: d, d: d, e: d, f: d, g: d, h: d }; console.log(a);
---
stop console.log of a module
import * as self from "./main"; export const a = 1; console.log(self);
---
stop console.log of an array that may be the match of a pattern
const m: string[] = "a1".match(/a(\d)/)!; console.log(m);
---
w: string[]
const w: string[] = "a b".match(/\w/g) ?? []; console.log(w, w.length);
---
stop console.log of an object that may be the groups of a match
const g: Record<string, string> = "a1".match(/a(?<n>\d)/)!.groups!; console.log(g);
---
g: { [key: string]: string }
const g: Record<string, string> = { ...("a1".match(/a(?<n>\d)/)!.groups) }; console.log(g);
---
stop console.log of an object, whose `b` is set later
interface T { a: number; b?: string; c?: string } const t: T = { a: 1 };
const set = (k: "b" | "c", v: string) => { t[k] = v; }; set("c", "x"); set("b", "y"); console.log(t);
---
stop console.log of an object, where the program has `(t as any).z`
interface T { a: number } const t: T = { a: 1 }; (t as any).z = 2; console.log(t);
---
stop console.log of an object of the class A that may be made where its keys are not known
class A { x = 1 } class B { x = 2 } const a: A = new B(); console.log(a);
---
stop console.log of an array that may have empty places
const xs = [1, 2, 3]; delete xs[1]; console.log(xs);
---
stop console.log of an array that may have empty places
console.log([, 1]);
---
grid: number[][]
const grid: number[][] = [[1]]; grid[0][0] = 2; grid[0].length = 0; console.log(grid);
---
JSON.parse("[[1]]")[0][last]: any
const last = [1].length - 1; console.log(JSON.parse("[[1]]")[0][last]);
---
plain; g?.message ?? g: string | undefined
const err = new Error("x"); console.error(err.message || err); console.error("failed", err.message ?? err);
const find = (): Error | undefined => undefined; const g = find(); console.log(g?.message ?? g);
---
stop console.log of a value of the type any, where the program puts something into one
const all = JSON.parse("[]"); const words: string[] = ["a"]; all.push(words); console.log(all);
---
stop console.log of an object, whose `note` is set later
interface T { id: number; note?: string }
const t: T = { id: 1 }; function edit(id: number, note?: string) { t.id = id; t.note = note; } edit(1); console.log(t);
---
stop console.log of an object, whose `tag` is set later
interface T { id: number; tag?: string }
const map = new Map<string, string>(); const t: T = { id: 1 }; t.tag = map.get("a"); console.log(t);
---
stop console.log of an object whose keys main.ts:2 does not settle
interface T { id: number; done?: string }
const t: T = { id: 1 }; const patch: Partial<T> = { done: undefined }; const n: T = { ...t, ...patch }; console.log(n);
---
stop console.log of an object whose keys main.ts:1 writes in another order
const task = { id: 1, title: "a" }; const bare = { title: "b", id: 2 };
console.log([task, bare].map((t) => ({ ...t, note: "x" })));
---
stop console.log of an object whose keys main.ts:1 does not settle
const x: string | undefined = process.argv[9]; const o = { a: 1, ...(x && { b: x }), c: 2 }; console.log(o);
---
stop console.log of an object whose keys main.ts:1 does not settle
const r: Record<string, number> = { z: 1 }; const o = { a: 1, ...r }; console.log(o);
---
stop console.log of an object of the class Task that may be made where its keys are not known
import * as fs from "fs"; class Task { id = 1; title = "a" }
function load<T>(p: string): T { return JSON.parse(p) as T; }
const t = load<Task>('{"id":1,"title":"b"}'); console.log(t);
---
stop console.log of an object that may be made where its keys are not known
interface Task { id: number; title: string } const mine: Task = { id: 1, title: "a" };
function load<T>(p: string): T { return JSON.parse(p); }
const all = load<Task[]>('[{"title":"b","id":1}]'); console.log(mine, all[0]);
---
stop console.log of an object that may be made where its keys are not known
interface Task { id: number; title: string } const mine: Task = { id: 1, title: "a" };
function load<T>(p: string, into: T[]): void { into.push(JSON.parse(p)); }
const all: Task[] = [mine]; load('{"title":"b","id":1}', all); console.log(all);
---
stop console.log of a Date that may be a text of JSON
interface Expense { createdAt: Date } const made: Expense = { createdAt: new Date(0) };
const all = JSON.parse('[{"createdAt":"2024-01-01T00:00:00.000Z"}]') as Expense[]; console.log(all[0]!.createdAt, made.createdAt);
---
stop console.log of a value of the type unknown
class Task { id = 1 }
function show(x: unknown) { if (x instanceof Error) console.log(x.message); else console.log(x); }
try { JSON.parse("{"); } catch (e) { show(e); } show(new Task());
---
e: any
try { JSON.parse("{"); } catch (e) { if (e instanceof Error) console.error(e.message); else console.error(e); }
---
e: any
function report(e: unknown): void { if (e instanceof Error) console.error(e.message); else console.error(e); }
try { JSON.parse("{"); } catch (e) { report(e); }
---
stop console.error of a value of the type unknown
class Fail { code = 1 }
try { throw new Fail(); } catch (e) { if (e instanceof Error) console.error(e.message); else console.error(e); }
---
stop console.log of an array that may have empty places
const xs = [1]; xs[3] = 1; console.log(xs);
---
xs: number[]
const xs = [3, 1, 2]; for (let i = 0; i < xs.length; i++) for (let j = 0; j < xs.length - 1; j++) if (xs[j]! > xs[j + 1]!) [xs[j], xs[j + 1]] = [xs[j + 1]!, xs[j]!];
xs[xs.length] = 9; xs[0] += 1; const at = xs.indexOf(9); xs[at] = 8; for (let i = 0; i < xs.length; i++) xs[i] = i; console.log(xs);
---
stop console.log of an object of the class A, whose `x` may be deleted
class A { x = 1; y = 2 } const a = new A(); delete (a as Partial<A>).x; console.log(a);
---
stop console.log of an object of the class A, whose `note` may be deleted
class A { note?: string = "a"; y = 2; clear() { delete this.note; } } const a = new A(); a.clear(); console.log(a);
---
stop console.log of an object that may have more keys than its type
interface T { id: number } const wide = { id: 1, title: "a" }; const t: T = wide; console.log(t);
---
stop console.log of an object that may have more keys than its type
interface T { id: number } const all: T[] = [{ id: 1 }]; const wide = { id: 2, title: "a" }; all.push(wide); console.log(all);
---
stop console.log of an object that may have more keys than its type
const small = { a: 1 }; const wide = { a: 1, b: 2 }; function show(x: typeof small) { console.log(x); } show(wide);
---
t: { id: number }
interface T { id: number } const t: T = { id: 1 }; const wide = { id: 1, title: "a" }; console.log(t, wide.title);
---
stop console.log of an object that may have more keys than its type
interface S { id: number } interface T { id: number } const wide = { id: 1, title: "a" }; const s: S = wide; const t: T = s; console.log(t);
---
stop console.log of an object that may have more keys than its type
const rows = []; const a = { id: 1 }; const b = { id: 2, title: "a" }; rows.push(a); rows.push(b); console.log(rows);
---
stop console.log of a value of the type any
const v = JSON.parse('{"at":"2024-01-01T00:00:00.000Z"}', (k, x) => (k === "at" ? new Date(x) : x)); console.log(v);
---
stop console.log of a value of the type any
const v = JSON.parse('["a"]'); console.log(v.entries());
---
stop console.log of an object that may be made where its keys are not known
interface T { id: number; title: string } const mine: T = { id: 1, title: "a" };
const isT = (x: any): x is T => typeof x.id === "number"; const v: unknown = JSON.parse('{"title":"b","id":1}'); if (isT(v)) console.log(v, mine);
---
stop console.log of an object that may be made where its keys are not known; stop console.log of an object that may be made where its keys are not known
interface T { id: number; title: string } const mine: T = { id: 1, title: "a" }; console.log(mine);
JSON.parse('[{"title":"b","id":1}]').forEach((t: T) => console.log(t));
---
stop console.log of an object of the class A that may be made where its keys are not known
class A { id = 1 } const a: A = { id: 2 }; console.log(a);
---
stop console.log of an object that may be made where its keys are not known
interface T { id: number; title: string } const t = {} as T; t.title = "a"; t.id = 1; console.log(t);
---
u: { id: number, done: boolean }, o: { id: number, done: boolean, note: string }
interface T { id: number; done: boolean } const t: T = { id: 1, done: false }; const u: T = { ...t, done: true }; const o = { ...t, note: "x" }; console.log(u, o);
---
c: { [key: string]: number }, s: { total: number, kinds: number }
const c: Record<string, number> = {}; for (const w of ["b", "a", "b"]) c[w] = (c[w] ?? 0) + 1; const s = { total: 3, kinds: 2 }; console.log(c, s);
---
stop console.log of an object, whose `extra` is set later
type S = { total: number }; const s: S = { total: 1 }; const r: Record<string, number> = s; r.extra = 2; console.log(s);
---
stop console.log of a value of the type any, where the program puts something into one
const v = JSON.parse('{"b":1}'); v.z = 2; console.log(v);
---
stop console.log of an object whose `note` may be missing or undefined
interface T { id: number; note?: string } const parts = "a".split(","); const t: T = { id: 1, note: parts[1] }; console.log(t);
---
stop console.log of a value of the type any, where the program puts something into one
function mark(x: any) { x.seen = 1; } const d = JSON.parse('{"a":1}'); mark(d); console.log(d);
---
stop console.log of a value of the type any, where the program puts something into one
interface T { id: number } const d = JSON.parse('{"tasks":[]}'); const tasks: T[] = d.tasks; tasks.push({ id: 1 }); console.log(d);
---
path.join("a", "b"): any; e.message: any
import * as path from "path"; const d = JSON.parse('{"tasks":[]}'); d.tasks.push(1); console.log("x", path.join("a", "b")); try { JSON.parse("{"); } catch (e: any) { console.error("bad", e.message); }
---
stop console.log of a value of the type any
class Bad extends Error { issues = [{ at: 1 }] } try { throw new Bad("x"); } catch (e: any) { console.log(e.issues); }
---
stop console.log of a value of the type any
import * as fs from "fs"; console.log(fs.statSync(".").mtime);
---
stop console.log of an object, whose `note` is set later
interface T { id: number; note?: string } const t: T = { id: 1 }; [t.note] = ["a"]; ({ n: t.note } = { n: "b" }); console.log(t);
---
stop console.log of an object, where the program has `x.seen`
interface T { id: number } const t: T = { id: 1 }; function mark(x: any) { x.seen = true; } mark(t); console.log(t);
---
stop console.log of an object, where the program has `o[k]`
interface T { id: number; n?: number } const t: T = { id: 1 }; function set<O, K extends keyof O>(o: O, k: K, v: O[K]) { o[k] = v; } set(t, "n", 1); console.log(t);
---
stop console.log of an object that may be made where its keys are not known
interface T { id: number; title: string } class Store<X> { items: X[]; constructor(raw: string) { this.items = JSON.parse(raw); } }
const own: T = { id: 1, title: "a" }; const st = new Store<T>('[{"title":"b","id":1}]'); console.log(st.items, own);
---
stop console.log of an object that may have more keys than its type
interface T { id: number } const wide = [{ id: 1, title: "a" }]; const s: T = { id: 1 }; wide.forEach((t: T) => console.log(t, s));
---
stop console.log of a value of the type unknown
class Task { id = 1 } function show(x: unknown) { if (x instanceof Error) console.log(x.message); else console.log(x); }
try { JSON.parse("{"); } catch (e) { show(e); } [new Task()].forEach(show);
---
stop console.log of an object, whose `z` is set later
const t: { a: number } = { a: 1 }; const u: { a: number; z?: number } = t; u.z = 1; console.log(t);
---
stop console.log of an object that may be made where its keys are not known
interface R { n: number; title: string } const all = { id: 1, title: "a", n: 2 }; const { id, ...rest } = all; const mine: R = { n: 1, title: "x" }; const r: R = rest; console.log(r, mine, id);
---
o: { a: number }
class NotFound extends Error { constructor(m: string) { super(m); Object.setPrototypeOf(this, NotFound.prototype); } } const o = { a: 1 }; console.log(o); try { throw new NotFound("x"); } catch (e) { console.log((e as Error).message); }
---
{ a: { b: 1 } }: { a: { b: number } }; o: { x: number, z: number }
class A { x = 1; #y = 2; get y() { return this.#y; } go() { return 1; } } console.log({ a: { b: 1 } }); const o = { ...new A(), z: 1 }; console.log(o);
---
stop console.log of an object whose keys are set later
interface T { id: number } const t: T = { id: 1 }; Object.entries({ z: 1 }).forEach(([k, v]) => { (t as unknown as Record<string, number>)[k] = v; }); console.log(t);
---
stop console.log of an object of the class A whose keys are set later
class A { x = 1; constructor(o: { x: number }) { Object.assign(this, o); } } const w = { x: 1, z: 2 }; console.log(new A(w));
---
tasks.map((t) => ({ ...t, note: "x" })): { id: number, title: string, note: string }[]
const tasks = [{ id: 1, title: "a" }, { id: 2, title: "b" }]; console.log(tasks.map((t) => ({ ...t, note: "x" })));
---
add("c"): { id: number, title: string, done: boolean }; finish(1): { id: number, title: string, done: boolean } | undefined; tasks.filter((t) => !t.done): { id: number, title: string, done: boolean }[]; tasks.slice(0, 1): { id: number, title: string, done: boolean }[], [...tasks].sort((a, b) => b.id - a.id)[0]: { id: number, title: string, done: boolean }
interface Task { id: number; title: string; done: boolean }
const tasks: Task[] = []; let next = 1;
function add(title: string): Task { const task: Task = { id: next++, title, done: false }; tasks.push(task); return task; }
function finish(id: number): Task | undefined { const t = tasks.find((x) => x.id === id); if (t) t.done = true; return t; }
add("a"); add("b"); console.log(add("c")); console.log(finish(1)); console.log(tasks.filter((t) => !t.done)); console.log(tasks.slice(0, 1), [...tasks].sort((a, b) => b.id - a.id)[0]);
---
groupBy(items, (x) => x.name): { [key: string]: { name: string, price: number }[] }
function groupBy<T>(xs: T[], key: (x: T) => string): Record<string, T[]> { const out: Record<string, T[]> = {}; for (const x of xs) (out[key(x)] ??= []).push(x); return out; }
interface Item { name: string; price: number } const items: Item[] = [{ name: "a", price: 1 }]; console.log(groupBy(items, (x) => x.name));
---
dp: number[]
const n = 5; const dp: number[] = new Array(n + 1).fill(0); dp[1] = 1; for (let i = 2; i <= n; i++) dp[i] = dp[i - 1]! + dp[i - 2]!; console.log(dp);
---
ts: { id: number, done: boolean }[]
interface T { id: number; done: boolean } let ts: T[] = [{ id: 1, done: false }]; const i = ts.findIndex((t) => t.id === 1); if (i !== -1) ts[i] = { ...ts[i]!, done: true };
ts = ts.map((t) => (t.id === 1 ? { ...t, done: false } : t)); console.log(ts);
---
stop console.log of an array that may have empty places
const c: number[] = []; for (const i of [2, 2]) c[i] = (c[i] ?? 0) + 1; console.log(c);
---
stop console.log of an array that may have empty places
const c: number[] = [1]; c[3] ??= 1; console.log(c);
---
c: number[]
const c = [0, 0, 0]; for (const i of [2, 2]) c[i] += 1; c[1]++; console.log(c);
---
stop console.log of an object a library function makes
const o = Object.fromEntries([["a", 1]]); console.log(o);
---
xs: number[]
const xs = [3, 1]; for (let i = 0; i < xs.length; i++) xs[i] = xs[i]! > 2 ? 0 : 1; console.log(xs);
---
mk(1): { id: number, note?: string }, mk(2, "x"): { id: number, note?: string }
interface T { id: number; note?: string } const mk = (id: number, note?: string): T => (note === undefined ? { id } : { id, note }); console.log(mk(1), mk(2, "x"));
---
stop console.log of an object that may have more keys than its type
interface Res { ok: boolean } const none: Res = { ok: false }; const handlers: Record<string, (s: string) => Res> = { add: (s) => { return { ok: true, id: s }; } }; console.log(handlers["add"]?.("x") ?? none);
---
stop console.log of an object that may have more keys than its type
interface Sum { total: number } const rows = [{ n: 1 }]; console.log(rows.reduce<Sum>((acc, r) => { return { total: acc.total + r.n, count: 1 }; }, { total: 0 }));
---
stop console.log of an object that may have more keys than its type
interface Row { a: number } const one: Row = { a: 0 }; const f: () => Promise<Row> = async () => { return { a: 1, b: 2 }; }; console.log(await f(), one);
---
stop console.log of an object that may have more keys than its type
interface Row { a: number } const one: Row = { a: 0 }; const g: () => Generator<Row> = function* () { yield { a: 1, b: 2 }; }; for (const r of g()) console.log(r, one);
---
stop console.log of an object that may have more keys than its type
interface Res { at: { x: number } } const one: Res = { at: { x: 0 } }; const f: () => Res = () => { return { at: { x: 1, y: 2 } }; }; console.log(f(), one);
---
stop console.log of an object that may have more keys than its type
interface Row { a: number } interface Maker { make(): Row } const one: Row = { a: 0 }; const m: Maker = { make() { return { a: 1, b: 2 }; } }; console.log(m.make(), one);
---
handlers["add"]?.("x") ?? none: { ok: boolean }
interface Res { ok: boolean } const none: Res = { ok: false }; const handlers: Record<string, (s: string) => Res> = { add: (s) => { return { ok: s !== "" }; } }; console.log(handlers["add"]?.("x") ?? none);
---
rows.reduce<Sum>((acc, r) => { return { total: acc.total + r...: { total: number }
interface Sum { total: number } const rows = [{ n: 1 }]; console.log(rows.reduce<Sum>((acc, r) => { return { total: acc.total + r.n }; }, { total: 0 }));
---
rows: { a: number }[], twice: { a: number }[], by: { [key: string]: number }, rows.filter((r) => { return r.a > 1; }): { a: number }[], rows.find((r) => r.a === 2): { a: number } | undefined
interface Row { a: number } const rows: Row[] = [{ a: 1 }, { a: 2 }]; const by: Record<string, number> = {}; rows.forEach((r) => { by["x"] = r.a; }); const twice = rows.map((r) => { return { a: r.a * 2 }; }); rows.sort((x, y) => { return y.a - x.a; }); console.log(rows, twice, by, rows.filter((r) => { return r.a > 1; }), rows.find((r) => r.a === 2));
---
m.make(): { a: number }, one: { a: number }
interface Row { a: number } interface Maker { make(): Row; "say it"(): string } const one: Row = { a: 0 }; const m: Maker = { make() { return { a: 1 }; }, "say it"() { return "x"; } }; const k = "b"; const n = { [k]() { return 1; } }; console.log(m.make(), one, n[k]());
---
stop console.log of an object with a getter or a setter
interface Row { a: number; b: number } function mk(n: number): Row { return { a: n, get b() { return n * 2; } }; } console.log(mk(1));
---
stop console.log of an object with a getter or a setter
interface Row { a: number; b: number } function mk(n: number): Row { return { a: n, set b(v: number) { n = v; } }; } console.log(mk(1));
---
stop console.log of an object with a getter or a setter
interface Row { a: number; b: number } const rows: Row[] = [{ a: 1, b: 2 }]; rows.push({ a: 1, get b() { return 2; } }); console.log(rows);
---
new A(): A { n: number }
class A { n = 1; get b() { return this.n * 2; } } console.log(new A());
---
stop console.log of an object that may have more keys than its type
class Account { info() { return { id: 1 }; } show() { console.log(this.info()); } } class Savings extends Account { info() { return { id: 1, rate: 5 }; } } new Savings().show();
---
stop console.log of an object that may have more keys than its type
class Base { data = { id: 1 }; show() { console.log(this.data); } } class Sub extends Base { data = { id: 1, rate: 5 }; } new Sub().show();
---
stop console.log of an object that may have more keys than its type
class A { make() { return { id: 1 }; } first() { return this.make(); } } class B extends A { x = 1; } class C extends B { make() { return { id: 1, z: 2 }; } } console.log(new C().first());
---
stop console.log of an object that may have more keys than its type
class A { get row() { return { id: 1 }; } show() { console.log(this.row); } } class B extends A { get row() { return { id: 1, z: 2 }; } } new B().show();
---
stop console.log of an object that may have more keys than its type
class A<T> { constructor(protected v: T) {} make() { return { id: 1 }; } show() { console.log(this.make()); } } class B extends A<string> { make() { return { id: 1, z: this.v }; } } new B("x").show();
---
stop console.log of an object that may have more keys than its type
class A { static row() { return { id: 1 }; } static show() { console.log(this.row()); } } class B extends A { static row() { return { id: 1, z: 2 }; } } B.show();
---
this.info(): { id: number }
class Account { info() { return { id: 1 }; } show() { console.log(this.info()); } } class Savings extends Account { rate = 5; info() { return { id: 2 }; } } new Savings().show();
---
this.info(): { id: number }; s.more(): { id: number, rate: number }
class Account { info() { return { id: 1 }; } show() { console.log(this.info()); } } class Savings extends Account { more() { return { id: 1, rate: 5 }; } } const s = new Savings(); s.show(); console.log(s.more());
---
stop console.log of an object that may be made where its keys are not known
interface Narrow { id: number; tag: "x" } interface Wide { id: number; tag: string; more?: number } const w: Wide[] = [{ id: 1, tag: "x", more: 3 }]; const mine: Narrow = { id: 2, tag: "x" }; console.log(w.filter((x): x is Narrow => x.tag === "x"), mine);
---
stop console.log of an object that may be made where its keys are not known
interface Narrow { id: number; tag: "x" } interface Wide { id: number; tag: string; more?: number } const isX = (x: Wide): x is Narrow => x.tag === "x"; const w: Wide[] = [{ id: 1, tag: "x", more: 3 }]; const mine: Narrow = { id: 2, tag: "x" }; console.log(w.find(isX), mine);
---
stop console.log of an object that may be made where its keys are not known
interface T { id: number } const isT = (x: unknown): x is T => typeof x === "object" && x !== null && "id" in x; const all: unknown[] = JSON.parse("[{\"id\":1,\"b\":2}]"); const mine: T = { id: 2 }; console.log(all.filter(isT), mine);
---
all.filter((s): s is Extract<Shape, { kind: "a" }> => s.kind...: { kind: string, r: number }[]
type Shape = { kind: "a"; r: number } | { kind: "b"; w: number }; const all: Shape[] = [{ kind: "a", r: 1 }, { kind: "b", w: 2 }]; console.log(all.filter((s): s is Extract<Shape, { kind: "a" }> => s.kind === "a"));
---
all.filter((x): x is T => x !== undefined): { id: number }[], all.filter(has): { id: number }[]
interface T { id: number } const all: (T | undefined)[] = [{ id: 1 }, undefined]; const has = <V>(v: V | undefined): v is V => v !== undefined; console.log(all.filter((x): x is T => x !== undefined), all.filter(has));
---
text: any; text.split("\n").length: any, text.split("\n"): any
import fs from "fs"; const text = fs.readFileSync("a").toString(); console.log(text); console.log(text.split("\n").length, text.split("\n"));
---
text: any, bytes.toString().trim(): any
import { readFileSync } from "node:fs"; const bytes = readFileSync("a"); const text = bytes.toString("utf8"); console.log(text, bytes.toString().trim());
---
path.parse(p).name: any, base: any, ext: any
import path from "path"; const p = process.argv[2] ?? "a.txt"; const { base, ext } = path.parse(p); console.log(path.parse(p).name, base, ext);
---
stop console.log of a value of the type any
import fs from "fs"; console.log(fs.readFileSync("a"));
---
stop console.log of a value of the type any; stop console.log of a value of the type any
import fs from "fs"; const bytes = fs.readFileSync("a"); console.log(bytes.slice(0, 2)); console.log(bytes);
---
stop console.log of a value of the type any
import path from "path"; console.log(path.parse("a/b.txt"));
---
R_OK: any, constants.F_OK: any, fs.constants.W_OK: any
import fs from "fs"; import fsp, { constants } from "fs/promises"; const { R_OK } = fsp.constants; console.log(R_OK, constants.F_OK, fs.constants.W_OK);
---
stop console.log of a value of the type any
import { constants } from "fs"; console.log(constants);"##;
    let dir = tempfile::tempdir().unwrap();
    let mut wrong = Vec::new();
    for (i, program) in programs.split("\n---\n").enumerate() {
        let (want, code) = program.split_once('\n').unwrap();
        let src = dir.path().join(i.to_string());
        write(&src, "main.ts", code);
        let printed = extract_ts(&src).unwrap_or_else(|e| panic!("{code}: {e:?}"));
        let prints = printed.prints.iter().map(|p| {
            let shapes = p.shapes.iter();
            let shapes: Vec<String> = shapes.map(|s| format!("{}: {}", s.text, s.shape)).collect();
            if shapes.is_empty() {
                return "plain".to_string();
            }
            shapes.join(", ")
        });
        let stops = node_stops(&printed).into_iter();
        let stops = stops.map(|stop| format!("stop {stop}"));
        let got = stops.chain(prints).collect::<Vec<_>>().join("; ");
        let got = if got.is_empty() { "none" } else { &got };
        if got != want {
            wrong.push(format!("{code}\nwant {want}\ngot  {got}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n\n"));
}

/// The prompt of a function says each shape it prints once, and one that
/// prints more than a prompt can say stops the conversion.
#[test]
fn printed_values_that_are_too_many_for_a_prompt_stop() {
    let keys: Vec<String> = (0..75).map(|k| format!("key{k}: {k}")).collect();
    let keys = keys.join(", ");
    let dir = tempfile::tempdir().unwrap();
    let stops = |name: &str, print: &dyn Fn(usize) -> String| {
        let code: Vec<String> = (0..40).map(print).collect();
        node_only(&dir.path().join(name), &[("main.ts", &code.join("\n"))]).0
    };
    let one_shape = |i| format!("const v{i} = {{ {keys} }}; console.log(v{i});");
    assert!(stops("one_shape", &one_shape).is_empty());
    let functions =
        |i| format!("function f{i}() {{ console.log({{ own{i}: 1, {keys} }}); }}\nf{i}();");
    assert!(stops("functions", &functions).is_empty());
    let shapes = |i| format!("console.log({{ own{i}: 1, {keys} }});");
    let stopped = stops("shapes", &shapes);
    assert!((1..40).contains(&stopped.len()), "{stopped:?}");
    let why = "console.log of more values than a prompt can say";
    assert!(stopped.iter().all(|stop| stop == why), "{stopped:?}");
}
