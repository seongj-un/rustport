//! The TypeScript frontend on small fixtures (`tests/fixtures/ts/<name>/src`):
//! the intermediate representation must equal the stored snapshot
//! (`ir.json` next to `src/`). `RUSTPORT_UPDATE_SNAPSHOTS=1` rewrites the
//! snapshots instead; review the diff before committing it.
//!
//! Needs `npm ci --prefix frontends/ts` (CI does it).

mod common;

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use rustport::frontend::{extract_ts, ts_frontend_dir};
use rustport::ir::{Accessor, Item, NODE_OUTSIDE_V1, Program, Type};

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

/// The names of the fields of an interface or an object type, in order.
fn fields_of<'a>(module: &'a rustport::ir::Module, name: &str) -> Vec<&'a str> {
    let fields = (module.items.iter()).find_map(|item| match item {
        Item::Interface(i) if i.name == name => Some(&i.fields),
        Item::TypeAlias(t) if t.name == name => match &t.ty {
            Type::Object { fields } => Some(fields),
            _ => None,
        },
        _ => None,
    });
    let fields = fields.unwrap_or_else(|| panic!("{}: no type {name}", module.file));
    fields.iter().map(|f| f.name.as_str()).collect()
}

/// Issue #189 (`tests/fixtures/ts/jsonreads`): the lines where a value of
/// unknown type gets a declared one, in a program that uses `JSON.parse`,
/// each with the type; the comment at the end of a line says so, and where
/// a key the type does not declare could be seen.
#[test]
fn json_reads_match_their_snapshot() {
    let program = check_snapshot("jsonreads");
    assert!(program.unsupported.is_empty(), "{:?}", program.unsupported);
    let source = fs::read_to_string(fixture("jsonreads").join("src/main.ts")).unwrap();
    let want: Vec<(u32, bool)> = (1..)
        .zip(source.lines())
        .filter(|(_, l)| l.contains(" // read"))
        .map(|(n, l)| (n, !l.contains(" // read, whole")))
        .collect();
    assert_eq!(want.len(), 15, "{want:?}");
    assert_eq!(want.iter().filter(|(_, unseen)| !unseen).count(), 3);
    let mut got: Vec<(u32, bool)> = program
        .json_reads
        .iter()
        .map(|r| (r.line, r.keys_unseen))
        .collect();
    got.dedup();
    assert_eq!(got, want);
    let ty = |line: &str| {
        let at = source.lines().position(|l| l.contains(line)).unwrap() as u32 + 1;
        let read = program.json_reads.iter().find(|r| r.line == at).unwrap();
        serde_json::to_value(&read.ty).unwrap()
    };
    let todo = serde_json::json!({"kind": "named", "name": "Todo", "file": "main.ts", "args": []});
    assert_eq!(
        ty("as Todo[]"),
        serde_json::json!({"kind": "array", "element": todo})
    );
    assert_eq!(ty("x is Todo"), todo);
    assert_eq!(
        ty("as T;"),
        serde_json::json!({"kind": "type_param", "name": "T"})
    );

    // The same casts without `JSON.parse` are not reads of JSON.
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    fs::create_dir(&src).unwrap();
    fs::write(
        src.join("main.ts"),
        "interface Todo { id: number }\nconst raw: unknown = { id: 1 };\nconsole.log(JSON.stringify(raw as Todo));\n",
    )
    .unwrap();
    assert!(extract_ts(&src).unwrap().json_reads.is_empty());
}

/// Issue #189: which reads count as `keys_unseen`. One module per rule, each
/// with types of its own; `true`: the module only reads declared fields.
#[test]
fn json_keys_count_as_seen_where_the_object_is_written_or_listed() {
    const TYPES: &str = "
interface Server { host: string; port: number }
interface Task { cmd: string }
interface Config { name: string; server: Server; tasks: Record<string, Task>; note?: string }
interface Named { name: string }
declare const text: string;
declare const key: string;
const cfg = JSON.parse(text) as Config;
";
    let cases: &[(&str, bool, &str)] = &[
        (
            "fields",
            true,
            "console.log(cfg.name, cfg.server.port, cfg['note']);",
        ),
        (
            "destructured",
            true,
            "const { name, server: { port } } = cfg; console.log(name, port);",
        ),
        (
            "passed",
            true,
            "function f(c: Config) { return c.name; } console.log([cfg].map(f).join());",
        ),
        (
            "sorted",
            true,
            "const all = [cfg]; all.sort((a, b) => a.server.port - b.server.port); console.log(all[0].name);",
        ),
        (
            "record",
            true,
            "for (const [n, t] of Object.entries(cfg.tasks)) console.log(n, t.cmd, cfg.tasks[key].cmd);",
        ),
        (
            "new_object",
            true,
            "console.log(JSON.stringify({ name: cfg.name, port: cfg.server.port }));",
        ),
        (
            "quiet_calls",
            true,
            "console.log(Array.isArray(cfg), Object.freeze(cfg).name);",
        ),
        (
            "spread_unseen",
            true,
            "const c = { ...cfg, name: 'x' }; console.log(c.name);",
        ),
        (
            "mapped",
            true,
            "console.log(new Map(Object.entries(cfg.tasks)).get(key)?.cmd);",
        ),
        (
            "fewer_fields",
            true,
            "const n: Named = cfg; const c: Config | null = cfg; console.log(n.name, c?.note);",
        ),
        (
            "rest_unseen",
            true,
            "const { name, ...rest } = cfg; console.log(name, rest.server.port);",
        ),
        (
            "assigned_to_new",
            true,
            "const c = Object.assign({}, { note: '' }, cfg); console.log(c.name, c.note);",
        ),
        (
            "spread_and_more",
            true,
            "const c = { ...cfg, at: 1, server: { ...cfg.server, up: true } }; console.log(c.name, c.at, c.server.up);",
        ),
        ("stringify", false, "console.log(JSON.stringify(cfg));"),
        (
            "stringify_part",
            false,
            "console.log(JSON.stringify(cfg.server));",
        ),
        (
            "stringify_holder",
            false,
            "console.log(JSON.stringify({ at: 1, items: [cfg] }));",
        ),
        ("printed", false, "console.log(cfg);"),
        ("keys", false, "console.log(Object.keys(cfg).length);"),
        (
            "entries",
            false,
            "for (const [k, v] of Object.entries(cfg)) console.log(k, v);",
        ),
        ("for_in", false, "for (const k in cfg) console.log(k);"),
        ("in_operator", false, "console.log('extra' in cfg);"),
        (
            "own_key_call",
            false,
            "console.log(Object.prototype.hasOwnProperty.call(cfg, key));",
        ),
        (
            "own_key_call_of_another",
            true,
            "console.log(Object.prototype.hasOwnProperty.call({ a: 1 }, key), cfg.name);",
        ),
        // What `Object.fromEntries` gives has a type without a name, declared
        // in the library.
        (
            "from_entries",
            false,
            "const g = Object.fromEntries([cfg].map((c) => [c.name, c])); console.log(JSON.stringify(g));",
        ),
        (
            "from_entries_printed",
            false,
            "const g = Object.fromEntries([cfg].map((c) => [c.name, c])); console.log(g);",
        ),
        (
            "from_entries_returned",
            false,
            "function f() { return Object.fromEntries([cfg].map((c) => [c.name, c])); } console.log(JSON.stringify(f()));",
        ),
        (
            "from_entries_filtered",
            false,
            "const g = Object.fromEntries(Object.entries({ a: cfg }).filter(([k]) => k !== key)); console.log(JSON.stringify(g));",
        ),
        (
            "from_entries_fields",
            true,
            "const g = Object.fromEntries([cfg].map((c) => [c.name, c])); console.log(g[key].name);",
        ),
        (
            "has_own",
            false,
            "console.log(cfg.hasOwnProperty('extra'), Object.hasOwn(cfg, key));",
        ),
        (
            "computed_key",
            false,
            "console.log(cfg[key as keyof Config]);",
        ),
        ("undeclared_key", false, "console.log(cfg.extra);"),
        (
            "as_unknown",
            false,
            "function f(x: unknown) { console.log(JSON.stringify(x)); } f(cfg);",
        ),
        ("as_any", false, "console.log((cfg as any).extra);"),
        // A type with more fields: `extra` is a key the read type does not
        // declare.
        (
            "as_wider",
            false,
            "console.log((cfg as Config & { extra?: string }).extra);",
        ),
        (
            "wider_type",
            false,
            "interface Nick { name: string; nick?: string } const n: Nick = cfg; console.log(n.nick);",
        ),
        (
            "wider_part",
            false,
            "const s: { host: string; path?: string } = cfg.server; console.log(s.path);",
        ),
        (
            "spread_wider",
            false,
            "const n: { name: string; nick?: string } = { ...cfg }; console.log(n.nick);",
        ),
        // The other way round `at` in the file would win.
        (
            "spread_over",
            false,
            "const c = { at: 1, ...cfg }; console.log(c.name, c.at);",
        ),
        (
            "assigned_over",
            false,
            "const c = Object.assign({}, { at: 1 }, cfg); console.log(c.name, c.at);",
        ),
        // Two reads of one line with types that look the same.
        (
            "same_line",
            false,
            "const a = JSON.parse(text) as { q: 1 }, b = JSON.stringify(a), c = (JSON.parse(text) as { q: 1 }).q; console.log(b, c);",
        ),
        ("callback", false, "[cfg].forEach(console.log);"),
        (
            "callback_type",
            false,
            "function f(x: Named) { console.log(JSON.stringify(x)); } [cfg].forEach(f);",
        ),
        (
            "spread",
            false,
            "const a = { ...cfg, at: 1 }; const b = { ...a, by: 2 }; console.log(JSON.stringify(b));",
        ),
        (
            "rest",
            false,
            "const { name, ...rest } = cfg; console.log(name, JSON.stringify(rest));",
        ),
        (
            "assigned",
            false,
            "const c: Named = { name: '' }; Object.assign(c, cfg); console.log(JSON.stringify(c));",
        ),
        (
            "other_type",
            false,
            "const all: Named[] = [cfg]; console.log(JSON.stringify(all));",
        ),
        (
            "frozen",
            false,
            "console.log(JSON.stringify(Object.freeze(cfg)));",
        ),
        (
            "conditional",
            false,
            "const n: Named = { name: 'x' }; console.log(JSON.stringify(key ? cfg : n));",
        ),
        (
            "of_this",
            false,
            "class S { c = cfg; dump() { return JSON.stringify(this); } } console.log(new S().dump());",
        ),
        ("thrown", false, "throw cfg;"),
    ];
    let dir = tempfile::tempdir().unwrap();
    let reads = |name: &str, modules: &[(&str, bool, &str)]| {
        let src = dir.path().join(name);
        fs::create_dir(&src).unwrap();
        for (file, _, body) in modules {
            let text = format!("{TYPES}{body}\nexport {{}};\n");
            fs::write(src.join(format!("{file}.ts")), text).unwrap();
        }
        let program = extract_ts(&src).unwrap();
        let reads = program.json_reads.into_iter();
        reads
            .map(|r| (r.file.trim_end_matches(".ts").to_string(), r.keys_unseen))
            .collect::<std::collections::BTreeMap<String, bool>>()
    };
    let want = |modules: &[(&str, bool, &str)]| {
        let kinds = modules
            .iter()
            .map(|(n, unseen, _)| (n.to_string(), *unseen));
        kinds.collect::<std::collections::BTreeMap<String, bool>>()
    };
    assert_eq!(reads("rules", cases), want(cases));

    // What a type parameter stands for is not followed: every type of the
    // program counts as seen.
    let generic = [
        ("fields", false, "console.log(cfg.name);"),
        (
            "save",
            false,
            "function save<T>(x: T) { console.log(JSON.stringify(x)); } save(1);",
        ),
    ];
    assert_eq!(reads("generic", &generic), want(&generic));

    // The walk over the types is bounded (review of PR #217): 2,000 object
    // types in one value, and 100 of them inside each other where a value is
    // used as another type. Past either every key counts as seen.
    let chain = |name: &str, n: usize| -> String {
        let field = |i: usize| match i + 1 < n {
            true => format!("next?: {name}{}", i + 1),
            false => "last: number".to_string(),
        };
        (0..n)
            .map(|i| format!("interface {name}{i} {{ {} }}\n", field(i)))
            .collect()
    };
    let held = |n: usize| {
        let types = chain("A", n);
        format!("{types}const a = JSON.parse(text) as A0; console.log(a.next === undefined);")
    };
    let used_as = |n: usize| {
        let types = chain("A", n) + &chain("B", n);
        format!(
            "{types}const a = JSON.parse(text) as A0; const b: B0 = a; console.log(b.next === undefined);"
        )
    };
    // A new type at every depth, without end.
    let grows = "interface G<T> { v: T; a?: G<T[]>; b?: G<{ of: T }> } interface H<T> { v: T; a?: H<T[]>; b?: H<{ of: T }> }
const g = JSON.parse(text) as G<number>; const h: H<number> = g; console.log(h.v);";
    for (name, unseen, body) in [
        ("held_2000", true, held(2000)),
        ("held_2001", false, held(2001)),
        ("deep_100", true, used_as(100)),
        ("deep_101", false, used_as(101)),
        ("grows", false, grows.to_string()),
    ] {
        let module = [(name, unseen, body.as_str())];
        assert_eq!(reads(name, &module), want(&module));
    }
}

/// Review of PR #217: a check leaves a type that says a little more than
/// `unknown` (`any[]` after `Array.isArray`, `object` after `typeof`). Such
/// a value is a read when it comes from `JSON.parse`, not when the program
/// made it. Each program with the names of the types it reads.
#[test]
fn a_checked_json_value_is_still_a_read() {
    const HEAD: &str = "
interface Todo { id: number; title: string }
interface Config { todos: Todo[]; name: string }
declare const text: string;
declare const lines: string[];
";
    let array =
        "const p: unknown = JSON.parse(text); if (!Array.isArray(p)) throw new Error('no array');";
    let object = "const p: unknown = JSON.parse(text); if (typeof p !== 'object' || p === null) throw new Error('no object');";
    // More items than a JavaScript call takes arguments.
    let items = "1,".repeat(150_000);
    let cases: &[(&str, &str, String)] = &[
        ("array_cast", "Todo[]", format!("function f(): Todo[] {{ {array} return p as Todo[]; }}")),
        ("array_returned", "Todo[]", format!("function f(): Todo[] {{ {array} return p; }}")),
        ("object_part", "Config", format!("function f(): Todo[] {{ {object} return (p as Config).todos; }}")),
        ("object_or_null", "Config", "const p: unknown = JSON.parse(text); if (typeof p === 'object') console.log((p as Config).name);".into()),
        ("key_checked", "Config", format!("{object} if ('todos' in p) console.log((p as Config).name);")),
        ("or_empty", "Todo[]", "const p: unknown = JSON.parse(text); const all = Array.isArray(p) ? p : []; console.log((all as Todo[]).length);".into()),
        ("declared", "Config", "const p: object = JSON.parse(text); console.log((p as Config).name);".into()),
        ("filtered", "Todo[]", format!("{array} console.log((p.filter((x) => x) as Todo[]).length);")),
        ("callback", "Todo", format!("{array} console.log(p.map((t: Todo) => t.title).join());")),
        ("callback_by_name", "Todo", "function title(t: Todo): string { return t.title; } const p = JSON.parse(text); console.log(p.map(title).join());".into()),
        ("lines", "Todo[]", "console.log((lines.map((l) => JSON.parse(l)) as Todo[]).length);".into()),
        ("pushed", "Todo[]", "const all: unknown[] = []; for (const l of lines) all.push(JSON.parse(l)); console.log((all as Todo[]).length);".into()),
        ("parameter", "Todo[]", "function f(p: unknown[]): number { return (p as Todo[]).length; } console.log(f(JSON.parse(text)));".into()),
        ("result", "Todo[]", "function f(): unknown[] { return JSON.parse(text); } console.log((f() as Todo[]).length);".into()),
        ("field", "Todo[]", "class S { rows: unknown[] = []; load() { this.rows = JSON.parse(text); } get() { return this.rows as Todo[]; } } console.log(new S().get().length);".into()),
        ("long_array", "Todo[]", format!("const all: unknown[] = [{items} JSON.parse(text)]; console.log((all as Todo[]).length);")),
        // The program made these values.
        ("own_array", "", "const all: any[] = [{ id: 1, title: text }]; console.log((all as Todo[]).length, JSON.parse(text));".into()),
        ("own_pushed", "", "const all: unknown[] = []; all.push({ id: 1, title: text }); console.log((all as Todo[]).length, JSON.parse(text));".into()),
        ("own_object", "", "const o: unknown = { todos: [], name: text }; if (typeof o === 'object' && o !== null) console.log((o as Config).name, JSON.parse(text));".into()),
        ("own_parameter", "", "function f(p: object): string { return (p as Config).name; } console.log(f({ todos: [], name: text }), JSON.parse(text));".into()),
        ("caught", "", "try { console.log(JSON.parse(text)); } catch (e) { if (typeof e === 'object' && e !== null) console.log((e as { code: string }).code); }".into()),
        // A module as a value (`zod` does so): the frontend ended here.
        (
            "module",
            "",
            "import * as own from './main.ts'; console.log(own as object === null, JSON.parse(text));".into(),
        ),
        // No type of the program is asked for.
        ("still_loose", "", format!("{array} console.log(Object.keys(p as object).length, (p as string[]).length, Array.from(p).length, p.concat([1]).length);")),
    ];
    let dir = tempfile::tempdir().unwrap();
    for (name, want, body) in cases {
        let src = dir.path().join(name);
        fs::create_dir(&src).unwrap();
        fs::write(src.join("main.ts"), format!("{HEAD}{body}\nexport {{}};\n")).unwrap();
        let program = extract_ts(&src).unwrap();
        let got: std::collections::BTreeSet<String> = (program.json_reads.iter())
            .map(|r| match &r.ty {
                Type::Array { element } => match &**element {
                    Type::Named { name, .. } => format!("{name}[]"),
                    other => format!("{other:?}[]"),
                },
                Type::Named { name, .. } => name.clone(),
                other => format!("{other:?}"),
            })
            .collect();
        let got: Vec<String> = got.into_iter().collect();
        assert_eq!(got.join(" "), *want, "{name}");
    }
}

/// Issue #224: a struct shows its fields in the order they are written in it,
/// a JavaScript object its keys in the order they were put in. The fields of
/// `Todo` in one module per rule, and the note: `3 4` are the lines of two
/// places that do not agree or of a literal and a value whose keys nothing
/// shows (`2`: both in one, or no literal), `k 2` a key that tells the members
/// of a union apart and the line that puts it in later.
#[test]
fn fields_stand_in_the_order_the_program_makes_the_object() {
    const HEAD: &str = "
interface Todo { id: number; title: string; done: boolean; due?: string; tags?: string[] }
declare const title: string; declare const next: number;
";
    const DECLARED: &str = "id title done due tags";
    const MADE: &str = "title id done due tags";
    let cases: &[(&str, &str, &str, &str)] = &[
        (
            "annotated",
            MADE,
            "",
            "const t: Todo = { title, id: next, done: false }; console.log(JSON.stringify(t));",
        ),
        (
            "declared_order",
            DECLARED,
            "",
            "const t: Todo = { id: next, title, done: false }; console.log(JSON.stringify(t));",
        ),
        (
            "no_literal",
            DECLARED,
            "",
            "const t = JSON.parse(title) as Todo; console.log(JSON.stringify(t));",
        ),
        (
            "returned",
            MADE,
            "",
            "function make(): Todo { return { title, id: next, done: false }; } console.log(make());",
        ),
        (
            "pushed",
            MADE,
            "",
            "const all: Todo[] = []; all.push({ title, id: next, done: false }); console.log(all);",
        ),
        (
            "mapped",
            MADE,
            "",
            "const all: Todo[] = [title].map((t) => ({ title: t, id: next, done: false })); console.log(all);",
        ),
        (
            "awaited",
            MADE,
            "",
            "async function make() { return { title, id: next, done: false }; } async function f(): Promise<Todo> { return make(); } f().then(console.log);",
        ),
        (
            "in_a_map",
            MADE,
            "",
            "const m = new Map<string, Todo>(); m.set(title, { title, id: next, done: false }); console.log(m);",
        ),
        // Made without the name of the type.
        (
            "variable_first",
            MADE,
            "",
            "const t = { title, id: next, done: false }; const all: Todo[] = []; all.push(t); console.log(all);",
        ),
        (
            "function_first",
            MADE,
            "",
            "function make() { return { title, id: next, done: false }; } const all: Todo[] = [make()]; console.log(all);",
        ),
        // The checker keeps the type of the first of two literals with the same
        // keys: the other one counts too.
        (
            "returned_two",
            DECLARED,
            "4 5",
            "function make(n: number) {\nif (n > 1) return { title, id: next, done: false };\nreturn { id: next, title, done: false }; }\nconst all: Todo[] = [make(next)]; console.log(all);",
        ),
        (
            "listed_two",
            DECLARED,
            "4 5",
            "const rows = [\n{ title, id: next, done: false },\n{ id: next, title, done: false }]; const all: Todo[] = rows; console.log(all);",
        ),
        (
            "pushed_two",
            DECLARED,
            "3 4",
            "const rows = [{ title, id: next, done: false }];\nrows.push({ id: next, title, done: false }); const all: Todo[] = rows; console.log(all);",
        ),
        (
            "set_again",
            DECLARED,
            "3 4",
            "let t = { title, id: next, done: false };\nif (next > 1) t = { id: next, title, done: false }; const all: Todo[] = [t]; console.log(all);",
        ),
        (
            "map_of_two",
            DECLARED,
            "3 4",
            "const m = new Map([['a', { title, id: next, done: false }],\n['b', { id: next, title, done: false }]]); const all: Todo[] = [...m.values()]; console.log(all);",
        ),
        (
            "two_functions",
            DECLARED,
            "3 5",
            "function one() { return { title, id: next, done: false }; }\nfunction two(n: number) { if (n > 1) return one();\nreturn { id: next, title, done: false }; } const all: Todo[] = [two(next)]; console.log(all);",
        ),
        (
            "returned_same",
            MADE,
            "",
            "function make(n: number) { if (n > 1) return { title, id: next, done: false }; return { title, id: next, done: false }; } const all: Todo[] = [make(next)]; console.log(all);",
        ),
        (
            "set_to_any",
            DECLARED,
            "3 4",
            "let t = { title, id: next, done: false }; declare const o: any;\nt = o; const all: Todo[] = [t]; console.log(all);",
        ),
        (
            "set_to_itself",
            MADE,
            "",
            "let t = { title, id: next, done: false }; const all: Todo[] = [t]; t = all[0]; console.log(all);",
        ),
        // No type is written for these variables, and what is put in stands
        // where the checker sees `any`.
        (
            "empty_pushed",
            DECLARED,
            "3 4",
            "const rows = []; rows.push({ title, id: next, done: false });\nrows.push({ id: next, title, done: false }); const all: Todo[] = rows; console.log(all);",
        ),
        (
            "empty_unshifted",
            DECLARED,
            "3 4",
            "const rows = []; rows.push({ title, id: next, done: false });\nrows.unshift({ id: next, title, done: false }); const all: Todo[] = rows; console.log(all);",
        ),
        (
            "empty_set",
            DECLARED,
            "3 4",
            "const rows = []; rows[0] = { title, id: next, done: false };\nrows[1] = { id: next, title, done: false }; const all: Todo[] = rows; console.log(all);",
        ),
        (
            "empty_same",
            MADE,
            "",
            "const rows = []; rows.push({ title, id: next, done: false }); rows.push({ title, id: next, done: false }); const all: Todo[] = rows; console.log(all);",
        ),
        (
            "let_without_type",
            DECLARED,
            "3 4",
            "let t; if (next > 1) t = { title, id: next, done: false };\nelse t = { id: next, title, done: false }; const all: Todo[] = [t]; console.log(all);",
        ),
        // A value gets in as the result of a function, from an object of a
        // class or out of a generic type, and has another type before.
        (
            "function_of_another",
            DECLARED,
            "3 5",
            "interface Same { id: number; title: string; done: boolean } const make = (): Same => ({ id: next, title, done: false });\nconst show = (f: () => Todo) => console.log(f()); show(make);\nconst t: Todo = { title, id: next, done: false }; console.log(t);",
        ),
        (
            "function_of_any",
            DECLARED,
            "4 5",
            "const make = (): any => ({ id: next, title, done: false });\nconst show = (f: () => Todo) => console.log(f()); show(make);\nconst t: Todo = { title, id: next, done: false }; console.log(t);",
        ),
        (
            "function_of_readonly",
            DECLARED,
            "3 5",
            "const make = (): Readonly<Todo> => ({ id: next, title, done: false });\nconst show = (f: () => Todo) => console.log(f()); show(make);\nconst t: Todo = { title, id: next, done: false }; console.log(t);",
        ),
        (
            "generic_function",
            DECLARED,
            "3 5",
            "function make<A, B>(id: A, title: B) { return { id, title, done: false }; }\nconst show = (f: (id: number, title: string) => Todo) => console.log(f(next, title)); show(make);\nconst t: Todo = { title, id: next, done: false }; console.log(t);",
        ),
        (
            "callback_parameter",
            DECLARED,
            "3 5",
            "interface Same { id: number; title: string; done: boolean } const all: Same[] = [{ id: next, title, done: false }]; const show = (t: Todo) => console.log(t);\nall.forEach(show);\nconst t: Todo = { title, id: next, done: false }; console.log(t);",
        ),
        (
            "class_of_another",
            DECLARED,
            "3 5",
            "interface Same { id: number; title: string; done: boolean } interface Has { get(): Todo } const show = (h: Has) => console.log(h.get()); class Made { get(): Same { return { id: next, title, done: false }; } }\nshow(new Made());\nconst t: Todo = { title, id: next, done: false }; console.log(t);",
        ),
        (
            "class_instance",
            DECLARED,
            "4 5",
            "interface Has { get(): Todo } const show = (h: Has) => console.log(h.get()); class One { done = false; constructor(public id: number, public title: string) {} } class Made { get() { return new One(next, title); } }\nshow(new Made());\nconst t: Todo = { title, id: next, done: false }; console.log(t);",
        ),
        (
            "class_passed",
            DECLARED,
            "4 5",
            "class One { done = false; constructor(public id: number, public title: string) {} } const show = (C: new (id: number, title: string) => Todo) => console.log(new C(next, title));\nshow(One);\nconst t: Todo = { title, id: next, done: false }; console.log(t);",
        ),
        (
            "set_of_another",
            DECLARED,
            "3 5",
            "interface Same { id: number; title: string; done: boolean } const show = (s: ReadonlySet<Todo>) => console.log([...s]); const all = new Set<Same>([{ id: next, title, done: false }]);\nshow(all);\nconst t: Todo = { title, id: next, done: false }; console.log(t);",
        ),
        (
            "set_of_any",
            DECLARED,
            "4 5",
            "const show = (s: ReadonlySet<Todo>) => console.log([...s]); const all = new Set<any>(); all.add({ id: next, title, done: false });\nshow(all);\nconst t: Todo = { title, id: next, done: false }; console.log(t);",
        ),
        (
            "set_of_literals",
            DECLARED,
            "3 5",
            "const show = (s: ReadonlySet<Todo>) => console.log([...s]); const all = new Set([{ id: next, title, done: false }]);\nshow(all);\nconst t: Todo = { title, id: next, done: false }; console.log(t);",
        ),
        (
            "record_of_another",
            DECLARED,
            "3 5",
            "interface Same { id: number; title: string; done: boolean } const show = (r: Record<string, Todo>) => console.log(Object.values(r)); const all: { [k: string]: Same } = { a: { id: next, title, done: false } };\nshow(all);\nconst t: Todo = { title, id: next, done: false }; console.log(t);",
        ),
        (
            "only_another",
            MADE,
            "",
            "interface Same { id: number; title: string; done: boolean } const one: Same = { title, id: next, done: false };\nconst t: Todo = one; console.log(t);",
        ),
        (
            "function_made",
            MADE,
            "",
            "const make = () => ({ title, id: next, done: false }); const f = (g: () => Todo) => console.log(g()); f(make); const t: Todo = { title, id: next, done: false }; console.log(t);",
        ),
        (
            "class_made",
            MADE,
            "",
            "interface Has { get(): Todo } const show = (h: Has) => console.log(h.get()); class Made { get() { return { title, id: next, done: false }; } } show(new Made()); const t: Todo = { title, id: next, done: false }; console.log(t);",
        ),
        (
            "set_made",
            MADE,
            "",
            "const show = (s: ReadonlySet<Todo>) => console.log([...s]); show(new Set([{ title, id: next, done: false }])); const t: Todo = { title, id: next, done: false }; console.log(t);",
        ),
        (
            "map_as_pairs",
            MADE,
            "",
            "const show = (m: Iterable<[string, Todo]>) => { for (const [, t] of m) console.log(t); }; show(new Map([[title, { title, id: next, done: false }]])); const t: Todo = { title, id: next, done: false }; console.log(t);",
        ),
        (
            "generic_class",
            MADE,
            "",
            "class Store<V> { items: V[] = []; add(v: V): this { this.items.push(v); return this; } } console.log(new Store<Todo>().add({ title, id: next, done: false }).items); const t: Todo = { title, id: next, done: false }; console.log(t);",
        ),
        // Where these literals go is not followed: one in another order that
        // could be a Todo is enough to leave the declared one.
        (
            "yielded",
            DECLARED,
            "3 5",
            "function* one() { yield { id: next, title, done: false }; }\nfunction* each() {\nyield { title, id: next, done: false }; yield* one(); } const all: Todo[] = [...each()]; console.log(all);",
        ),
        (
            "function_passed",
            DECLARED,
            "3 5",
            "const make = () => ({ id: next, title, done: false });\nconst show = (f: () => Todo) => console.log(f()); show(make);\nconst t: Todo = { title, id: next, done: false }; console.log(t);",
        ),
        (
            "method_passed",
            DECLARED,
            "3 5",
            "class Made { get() { return { id: next, title, done: false }; } }\nconst show = (f: { get(): Todo }) => console.log(f.get()); show(new Made());\nconst t: Todo = { title, id: next, done: false }; console.log(t);",
        ),
        (
            "function_same",
            MADE,
            "",
            "const make = () => ({ title, id: next, done: false }); const show = (f: () => Todo) => console.log(f()); show(make); const t: Todo = { title, id: next, done: false }; console.log(t);",
        ),
        (
            "could_not_be_one",
            MADE,
            "",
            "const less = { id: next, title }; const other = { id: title, title, done: false }; const t: Todo = { title, id: next, done: false }; console.log(t, less, other);",
        ),
        (
            "only_shown",
            MADE,
            "",
            "const t: Todo = { title, id: next, done: false }; console.log(t, JSON.stringify([{ id: t.id, title: t.title, done: t.done }]));",
        ),
        (
            "of_another_type",
            MADE,
            "",
            "interface Other { id: number; title: string; done: boolean } const o: Other = { id: next, title, done: false }; const t: Todo = { title: o.title, id: o.id, done: o.done }; console.log(t);",
        ),
        // No key of these objects is seen.
        (
            "not_shown",
            DECLARED,
            "",
            "const t: Todo = { title, id: next, done: false }; console.log(t.title, t.id);",
        ),
        (
            "mixed_not_shown",
            DECLARED,
            "",
            "const t: Todo = { title, id: next, done: false }; const u: Todo = { id: next, title, done: false }; console.log(t.id + u.id);",
        ),
        // Two orders.
        (
            "mixed",
            DECLARED,
            "3 4",
            "const t: Todo = { title, id: next, done: false };\nconst u: Todo = { id: next, title, done: false }; console.log(t, u);",
        ),
        (
            "against_two",
            DECLARED,
            "3 5",
            "const t: Todo = { title, id: next, done: false };\nconst u: Todo = { title, id: next, done: false, tags: [] };\nconst v: Todo = { id: next, done: false, title }; console.log(t, u, v);",
        ),
        (
            "agree_together",
            "title id done tags due",
            "",
            "const t: Todo = { title, id: next, done: false }; const u: Todo = { title, id: next, done: false, tags: [], due: title }; console.log(t, u);",
        ),
        // A key put in later stands at the end.
        (
            "added_later",
            DECLARED,
            "3 4",
            "const t: Todo = { title, id: next, done: false };\nt.due = title; console.log(t);",
        ),
        (
            "added_in_place",
            DECLARED,
            "",
            "const t: Todo = { id: next, title, done: false }; t.due = title; console.log(t);",
        ),
        (
            "two_added",
            DECLARED,
            "3 5",
            "const t: Todo = { id: next, title, done: false };\nt.tags = [];\nt.due = title; console.log(t);",
        ),
        (
            "added_before_last",
            DECLARED,
            "4 5",
            "const t: Todo = { id: next, title, done: false };\nconst u: Todo = { id: next, title, done: false, tags: [] };\nu.due = title; console.log(t, u);",
        ),
        (
            "changed_later",
            MADE,
            "",
            "const t: Todo = { title, id: next, done: false }; t.id = 3; console.log(t);",
        ),
        // What is spread in brings the order in which it was made.
        (
            "spread_same",
            MADE,
            "",
            "const t: Todo = { title, id: next, done: false }; const u: Todo = { ...t, done: true }; console.log(u);",
        ),
        (
            "spread_after",
            "done id title due tags",
            "",
            "const t = JSON.parse(title) as Todo; const u: Todo = { done: true, ...t }; console.log(u);",
        ),
        (
            "spread_other",
            "title done id due tags",
            "",
            "interface Draft { done: boolean; title: string } const d: Draft = { title, done: false }; const t: Todo = { ...d, id: next }; console.log(t);",
        ),
        (
            "spread_literal",
            "done title id due tags",
            "",
            "const inner = { done: false }; const base = { ...inner, title }; const t: Todo = { ...base, id: next }; console.log(t);",
        ),
        (
            "spread_added",
            "id title done tags due",
            "",
            "const t: Todo = { id: next, title, done: false, tags: [] };\nconst u: Todo = { ...t, due: title }; console.log(u);",
        ),
        (
            "spread_added_last",
            MADE,
            "",
            "const t: Todo = { title, id: next, done: false, due: title }; const u: Todo = { ...t, tags: [] }; console.log(u);",
        ),
        (
            "spread_maybe",
            MADE,
            "",
            "declare const due: string | undefined; const t: Todo = { title, id: next, done: false, ...(due ? { due } : {}) }; console.log(t);",
        ),
    ];
    // What is spread in may have been made in any order: the rest of a value,
    // an `Omit`, a `Pick`.
    const LETTERS: &str =
        "type Key = 'c' | 'b'; interface Todo { a: number; b: number; c: number; d: number } ";
    let letters: &[(&str, &str, &str, &str)] = &[
        (
            "omit",
            "a b c d",
            "",
            "const add = (o: Omit<Todo, 'a' | 'd'>): Todo => ({ a: 1, ...o, d: 4 }); console.log(add({ b: 2, c: 3 }));",
        ),
        (
            "omit_made",
            "a c b d",
            "",
            "const add = (o: Omit<Todo, 'a' | 'd'>): Todo => ({ a: 1, ...o, d: 4 }); console.log(add({ c: 3, b: 2 }));",
        ),
        (
            "omit_of_json",
            "a b c d",
            "1",
            "declare const s: string; const add = (o: Omit<Todo, 'a' | 'd'>): Todo => ({ a: 1, ...o, d: 4 }); console.log(add(JSON.parse(s)));",
        ),
        (
            "omit_unknown",
            "a b c d",
            "1",
            "const add = (o: Omit<Todo, 'a' | 'd'>): Todo => ({ a: 1, ...o, d: 4 }); declare const some: Omit<Todo, 'a' | 'd'>; console.log(add(some));",
        ),
        (
            "omit_two_orders",
            "a b c d",
            "2 3",
            "const add = (o: Omit<Todo, 'a' | 'd'>): Todo => ({ a: 1, ...o, d: 4 });\nconsole.log(add({ b: 2, c: 3 }));\nconsole.log(add({ c: 3, b: 2 }));",
        ),
        (
            "omit_other_way",
            "a b c d",
            "2",
            "\nconst add = (o: Omit<Todo, 'a' | 'd'>): Todo => ({ d: 4, ...o, a: 1 }); declare const some: Omit<Todo, 'a' | 'd'>; console.log(add(some));",
        ),
        (
            "pick",
            "a b c d",
            "1",
            "const add = (o: Pick<Todo, Key>): Todo => ({ a: 1, ...o, d: 4 }); declare const some: Pick<Todo, Key>; console.log(add(some));",
        ),
        (
            "record",
            "a b c d",
            "1",
            "const add = (o: Record<'b' | 'c', number>): Todo => ({ a: 1, ...o, d: 4 }); declare const some: Record<'b' | 'c', number>; console.log(add(some));",
        ),
        (
            "required",
            "a b c d",
            "1",
            "interface Part { c?: number; b?: number } const add = (o: Required<Part>): Todo => ({ a: 1, ...o, d: 4 }); declare const some: Required<Part>; console.log(add(some));",
        ),
        (
            "intersection",
            "a b c d",
            "1",
            "const add = (o: { c: number } & { b: number }): Todo => ({ a: 1, ...o, d: 4 }); declare const some: { c: number } & { b: number }; console.log(add(some));",
        ),
        (
            "intersection_made",
            "a c b d",
            "",
            "const add = (o: { b: number } & { c: number }): Todo => ({ a: 1, ...o, d: 4 }); console.log(add({ c: 3, b: 2 }));",
        ),
        (
            "partial",
            "d a c b",
            "",
            "const make = (o: Partial<Todo>): Todo => ({ d: 4, a: 1, c: 3, b: 2, ...o }); console.log(make({ b: 5, c: 6 }));",
        ),
        (
            "partial_of_itself",
            "d a c b",
            "",
            "const t: Todo = { d: 4, a: 1, c: 3, b: 2 }; const change = (o: Partial<Todo>): Todo => ({ ...t, ...o }); console.log(change({ b: 5, a: 6 }));",
        ),
        (
            "partial_filled",
            "a b c d",
            "1 2",
            "const p: Partial<Todo> = {};\np.c = 3; p.b = 2; const q = p as Required<Todo>; const t: Todo = { a: 1, d: 4, ...p, b: 0, c: 0 };\nconsole.log(t, q);",
        ),
        (
            "readonly_of_itself",
            "d a c b",
            "",
            "const t: Todo = { d: 4, a: 1, c: 3, b: 2 }; const copy = (o: Readonly<Todo>): Todo => ({ ...o, a: 9 }); console.log(copy(t));",
        ),
        (
            "no_literal_of_it",
            "a b c d",
            "1",
            "interface Draft { c: number; b: number } const add = (o: Draft): Todo => ({ a: 1, ...o, d: 4 }); declare const some: Draft; console.log(add(some));",
        ),
        (
            "rest_of_a_value",
            "a b c d",
            "1",
            "const again = (t: Todo): Todo => { const { a, d, ...o } = t; return { a, ...o, d }; }; declare const some: Todo; console.log(again(some));",
        ),
        (
            "one_key_left",
            "a b d c",
            "",
            "const add = (o: Omit<Todo, 'a' | 'b' | 'd'>): Todo => ({ a: 1, b: 2, d: 4, ...o }); declare const some: Omit<Todo, 'a' | 'b' | 'd'>; console.log(add(some));",
        ),
        (
            "either_of_two",
            "a b c d",
            "1",
            "const add = (x: boolean): Todo => ({ a: 1, ...(x ? { b: 2, c: 3 } : { c: 3, b: 2 }), d: 4 }); console.log(add(true));",
        ),
        (
            "computed_key",
            "a b c d",
            "1",
            "const add = (k: Key): Todo => ({ a: 1, b: 2, c: 3, [k]: 4, d: 4 }); console.log(add('b'));",
        ),
        (
            "spread_unknown",
            "a b c d",
            "1",
            "declare const o: object; const t = { c: 1, ...o, a: 1, b: 2, d: 3 } as Todo; console.log(t);",
        ),
        (
            "spread_unknown_last",
            "d c b a",
            "",
            "declare const o: object; const t: Todo = { d: 1, c: 1, b: 2, a: 3, ...o }; console.log(t);",
        ),
        (
            "spread_index",
            "a b c d",
            "1",
            "declare const o: Record<string, number>; const t: Todo = { ...o, b: 1, a: 1, c: 2, d: 3 }; console.log(t);",
        ),
        (
            "from_a_class",
            "a b c d",
            "1 2",
            "class Made implements Todo { a = 1; b = 2; c = 3; d = 4; } const t: Todo = { d: 1, c: 1, b: 2, a: 3 };\nconst u: Todo = new Made(); console.log(t, u);",
        ),
        (
            "from_json",
            "d c b a",
            "",
            "const t: Todo = { d: 1, c: 1, b: 2, a: 3 }; const u: Todo = JSON.parse('{}'); console.log(t, u);",
        ),
        (
            "assign_function",
            "a b c d",
            "1 2",
            "const t: Todo = { d: 1, c: 1, b: 2, a: 3 };\nconsole.log(Object.assign(t, { a: 1 }));",
        ),
    ];
    let own: &[(&str, &str, &str, &str)] = &[
        (
            "alias",
            "b a",
            "",
            "type Todo = { a: number; b: number }; const t: Todo = { b: 1, a: 2 }; console.log(t);",
        ),
        (
            "generic",
            "b a",
            "",
            "interface Todo<T> { a: T; b: T } const t: Todo<number> = { b: 1, a: 2 }; console.log(t);",
        ),
        (
            "inherited",
            "b a",
            "",
            "interface Base { a: number } interface Todo extends Base { b: number } const t: Todo = { b: 1, a: 2 }; console.log(t);",
        ),
        (
            "const_of_its_name",
            "b a",
            "",
            "const Todo = (a: number): Todo => ({ b: 1, a }); interface Todo { a: number; b: number } console.log(Todo(2));",
        ),
        (
            "inside_itself",
            "b a",
            "",
            "interface Todo { a?: Todo; b: number } const t: Todo = { b: 1, a: { b: 2 } }; console.log(t);",
        ),
        // The Rust enum of a union writes that key first.
        (
            "tag_later",
            "x k w",
            "k 2",
            "interface Todo { k: 'a'; x: number; w: number } interface Other { k: 'b'; y: number }\nconst t: Todo | Other = { x: 1, k: 'a', w: 2 }; console.log(t);",
        ),
        (
            "tag_first",
            "k w x",
            "",
            "interface Todo { k: 'a'; x: number; w: number } interface Other { k: 'b'; y: number } const t: Todo | Other = { k: 'a', w: 2, x: 1 }; console.log(t);",
        ),
        (
            "tag_is_second_text",
            "v x k",
            "k 2",
            "interface Todo { v: '1'; k: 'a'; x: number } interface Other { v: '1'; k: 'b'; y: number }\nconst t: Todo | Other = { v: '1', x: 1, k: 'a' }; console.log(t);",
        ),
        (
            "no_union",
            "x k",
            "",
            "interface Todo { k: 'a'; x: number } const t: Todo = { x: 1, k: 'a' }; console.log(t);",
        ),
        // Issue #224: values that get in through another type, and spreads of the
        // type itself.
        (
            "spread_of_itself",
            "note name id tag",
            "",
            "interface Todo { id: number; name: string; tag?: string; note?: string } interface Same { id: number; name: string; tag?: string; note?: string }\nconst s: Same = { name: 'a', id: 1 };\nconst more: Same = { note: 'n', ...s };\nconst t: Todo = { ...more, tag: 't' }; console.log(t);",
        ),
        (
            "spread_added_two",
            "id name tag note",
            "3 4",
            "interface Todo { id: number; name: string; tag?: string; note?: string }\nlet t: Todo = { name: 'a', id: 1 };\nt = { ...t, note: 'n' };\nt = { ...t, tag: 't' }; console.log(t);",
        ),
        (
            "spread_added_both",
            "name id note tag",
            "",
            "interface Todo { id: number; name: string; tag?: string; note?: string } let t: Todo = { name: 'a', id: 1 }; t = { ...t, note: 'n' }; t = { ...t, note: 'm', tag: 't' }; console.log(t);",
        ),
        (
            "spread_before_two",
            "id name tag note",
            "2 4",
            "interface Todo { id: number; name: string; tag?: string; note?: string }\nlet t: Todo = { name: 'a', id: 1 };\nt = { note: 'n', ...t };\nt = { tag: 't', ...t }; console.log(t);",
        ),
        (
            "pick_of_another",
            "name id tag note",
            "",
            "interface Todo { id: number; name: string; tag?: string; note?: string } interface Same { id: number; name: string; tag?: string; note?: string }\nconst s: Pick<Same, 'id' | 'name'> = { name: 'a', id: 1 }; const t: Todo = s; console.log(t);",
        ),
        (
            "rest_of_another",
            "id name tag note",
            "3",
            "interface Todo { id: number; name: string; tag?: string; note?: string } interface Same { id: number; name: string; tag?: string; note?: string }\nconst s: Same = { tag: 't', name: 'a', id: 1 }; const { tag, ...rest } = s;\nconst t: Todo = rest; console.log(t);",
        ),
        (
            "class_is_unknown",
            "id name tag note",
            "2",
            "interface Todo { id: number; name: string; tag?: string; note?: string } class Item { name = 'a'; id = 1; }\nconst t: Todo = new Item(); console.log(t);",
        ),
        (
            "class_beside_a_literal",
            "id name tag note",
            "2 3",
            "interface Todo { id: number; name: string; tag?: string; note?: string } class Item { name = 'a'; id = 1; }\nconst u: Todo = { id: 1, name: 'b' };\nconst t: Todo = new Item(); console.log(t, u);",
        ),
        (
            "class_with_methods",
            "run stop id",
            "",
            "interface Todo { run(): number; stop(): void; id: number } class Item implements Todo { id = 1; run() { return 1; } stop() {} } const t: Todo = new Item(); console.log(t);",
        ),
        (
            "assign_to_another",
            "id name tag note",
            "2 3",
            "interface Todo { id: number; name: string; tag?: string; note?: string } interface Same { id: number; name: string; tag?: string; note?: string }\nconst s: Todo = { id: 1, name: 'b' };\nconst t: Todo = Object.assign({ note: 'n' }, s); console.log(t);",
        ),
        (
            "assign_to_new",
            "name id tag note",
            "",
            "interface Todo { id: number; name: string; tag?: string; note?: string } const s: Todo = { name: 'a', id: 1 }; const t: Todo = Object.assign({}, s, { id: 2 }); console.log(t);",
        ),
        (
            "assign_adds",
            "id name tag note",
            "1 2",
            "interface Todo { id: number; name: string; tag?: string; note?: string } const s: Todo = { name: 'a', id: 1 };\nconst t: Todo = Object.assign({}, s, { note: 'n' }, { tag: 't' }); console.log(t);",
        ),
        (
            "later_one_of_two",
            "id name tag note",
            "2 3",
            "interface Todo { id: number; name: string; tag?: string; note?: string }\nconst t: Todo = { name: 'a', id: 1 };\nfor (const k of ['name', 'note'] as const) t[k] = 'x'; console.log(t);",
        ),
        (
            "later_one_that_is_there",
            "name id tag note",
            "",
            "interface Todo { id: number; name: string; tag?: string; note?: string } const t: Todo = { name: 'a', id: 1 }; for (const k of ['id'] as const) t[k] += 1; console.log(t);",
        ),
        (
            "literal_as_any",
            "name id tag note",
            "",
            "interface Todo { id: number; name: string; tag?: string; note?: string } const t: Todo = { name: 'a', id: 1 } as any; console.log(t);",
        ),
        // What an index signature holds.
        (
            "any_into_a_record",
            "id name",
            "1 2",
            "interface Todo { id: number; name: string } const empty: Todo = { name: '', id: 0 }; const NAMES = ['a', 'b'];\nconst all: Record<string, Todo> = NAMES.reduce((acc: any, s) => { const old = acc[s] ?? empty; acc[s] = { id: old.id + 1, name: s }; return acc; }, {});\nconsole.log(all);",
        ),
        (
            "any_into_a_field",
            "id name",
            "1 2",
            "interface Todo { id: number; name: string } interface Book { rows: { [key: string]: Todo } } const u: Todo = { name: 'a', id: 1 };\nconst raw: any = { rows: {} }; const book: Book = raw; console.log(book, u);",
        ),
        (
            "record_of_literals",
            "name id",
            "",
            "interface Todo { id: number; name: string } const all: Record<string, Todo> = {}; all.a = { name: 'a', id: 1 }; console.log(all);",
        ),
        // A literal written as `any` or `unknown`.
        (
            "any_with_a_type_again",
            "id name",
            "1 3",
            "interface Todo { id: number; name: string } const u: Todo = { name: 'a', id: 1 }; console.log(u);\nfunction each(data: any): void { data.forEach((t: Todo) => console.log(t)); }\neach([{ id: 1, name: 'x' }]);",
        ),
        (
            "unknown_that_is_checked",
            "id name",
            "1 3",
            "interface Todo { id: number; name: string } const u: Todo = { name: 'a', id: 1 }; console.log(u);\nfunction isTodo(v: unknown): v is Todo { return typeof v === 'object'; }\nconst v: unknown = { id: 1, name: 'x' }; if (isTodo(v)) console.log(v);",
        ),
        (
            "any_only_shown",
            "name id",
            "",
            "interface Todo { id: number; name: string } const u: Todo = { name: 'a', id: 1 }; console.log(u); console.log({ id: 1, name: 'x' }, JSON.stringify([{ id: 2, name: 'y' }]));",
        ),
    ];
    let dir = tempfile::tempdir().unwrap();
    let all = || {
        let cases = cases.iter().map(|case| (HEAD.trim_start(), case));
        let letters = letters.iter().map(|case| (LETTERS, case));
        cases
            .chain(letters)
            .chain(own.iter().map(|case| ("", case)))
    };
    for (head, (name, _, _, body)) in all() {
        let text = format!("{head}{body}\nexport {{}};\n");
        fs::write(dir.path().join(format!("{name}.ts")), text).unwrap();
    }
    let program = extract_ts(dir.path()).unwrap();
    let mut notes = Vec::new();
    for (_, (name, order, note, _)) in all() {
        let file = format!("{name}.ts");
        let module = program.modules.iter().find(|m| m.file == file).unwrap();
        assert_eq!(fields_of(module, "Todo").join(" "), *order, "{name}");
        let words: Vec<&str> = note.split_whitespace().collect();
        let why = match words[..] {
            [] => continue,
            [key, line] if key.parse::<u32>().is_err() => format!(
                "유니언을 가르는 필드를 맨 앞에 쓰지만 원본은 다른 자리에 넣습니다({key}, {file}:{line})"
            ),
            _ => {
                let places: Vec<String> = words.iter().map(|n| format!("{file}:{n}")).collect();
                let places = places.join(", ");
                format!("객체의 키 순서가 하나로 정해지지 않아({places}) 선언 순서로 둡니다")
            }
        };
        notes.push(format!(
            "{file}:1: Todo: {why}. JSON과 console.log에 나오는 키 순서가 원본과 다를 수 있습니다"
        ));
    }
    notes.sort();
    let mut got: Vec<String> = order_notes(&program).cloned().collect();
    got.sort();
    assert_eq!(got, notes);
}

/// The notes on the order of keys: other rules note what these programs
/// declare and never make.
/// Issue #267: following the errors of a program asks the checker for the type
/// of every call. Done before the modules are read, it made `"info"` first, and
/// the fields of a mapped type follow the order in which the literals are made.
/// A struct with these fields writes other JSON than the original.
#[test]
fn following_the_errors_keeps_the_order_of_mapped_fields() {
    const HEAD: &str = r#"
type Level = "warn" | "error" | "info";
function worst(n: number) { return n > 1 ? "info" : "warn"; }
"#;
    const MADE: &str = "{ warn: 1, error: 2, info: 3 }";
    let cases = [
        ("alias", "type Totals = { [P in Level]: number };", ""),
        ("optional", "type Totals = { [P in Level]?: number };", ""),
        (
            "caught",
            "type Totals = { [P in Level]: number };",
            "try { worst(3); } catch (e) { console.error(String(e)); }",
        ),
    ];
    for (name, totals, more) in cases {
        let dir = tempfile::tempdir().unwrap();
        let text = format!(
            "{HEAD}{totals}\nconst t: Totals = {MADE};\nconsole.log(worst(2), JSON.stringify(t));\n{more}\n"
        );
        fs::write(dir.path().join("main.ts"), text).unwrap();
        let program = extract_ts(dir.path()).unwrap();
        assert!(
            program.unsupported.is_empty(),
            "{name}: {:?}",
            program.unsupported
        );
        let fields = fields_of(&program.modules[0], "Totals");
        assert_eq!(fields, ["warn", "error", "info"], "{name}");
    }
}

fn order_notes(program: &Program) -> impl Iterator<Item = &String> {
    (program.notes.iter()).filter(|n| n.contains("나오는 키 순서가 원본과"))
}

/// Issue #224, one program each: a value nobody knows the literals of leaves
/// the declared order with a note, and so does a chain of spreads that is too
/// long to follow. A value that is spread in twice is looked at once.
#[test]
fn an_order_that_no_literal_shows_is_left_as_declared() {
    let order = |body: &str| {
        let dir = tempfile::tempdir().unwrap();
        let text = format!(
            "interface Todo {{ a: number; b: number; c?: number }}
{body}
"
        );
        fs::write(dir.path().join("main.ts"), text).unwrap();
        let program = extract_ts(dir.path()).unwrap();
        let fields = fields_of(&program.modules[0], "Todo").join(" ");
        (fields, order_notes(&program).count())
    };
    let is = |fields: &str, notes: usize| (fields.to_string(), notes);
    let made = "const t: Todo = { b: 1, a: 2 }; console.log(t);";
    assert_eq!(order(made), is("b a c", 0));
    let from_any = format!("{made} declare const o: any; const u: Todo = o; console.log(u);");
    assert_eq!(order(&from_any), is("a b c", 1));
    let from_json = format!("{made} const u: Todo = JSON.parse('{{}}'); console.log(u);");
    assert_eq!(order(&from_json), is("b a c", 0));
    let parameter = "const make = <T extends object>(o: T): Todo => ({ ...o, b: 1, a: 1 });
console.log(make({ a: 1 }));";
    assert_eq!(order(parameter), is("a b c", 1));
    // Two types spread into each other, which shows `c b a`: a note for each.
    let each_other = "interface Same { a: number; b: number; c?: number }
let s: Same = { b: 1, a: 1 }; let t: Todo = { ...s };
s = { c: 1, ...t }; t = s; console.log(t);";
    assert_eq!(order(each_other), is("a b c", 2));
    // The checker finds no property by the name of such a key.
    let symbol = "interface Rows extends Todo { [Symbol.iterator](): Iterator<number> }
const rows: Rows = { b: 1, a: 2, *[Symbol.iterator]() { yield 1; } }; console.log(rows);";
    assert_eq!(order(symbol), is("a b c", 1));

    let chain = |values: usize, spread: &dyn Fn(usize) -> String| {
        let next = |i: usize| {
            format!(
                "const v{i} = {{ {} }};
",
                spread(i - 1)
            )
        };
        let rest: String = (1..values).map(next).collect();
        let last = values - 1;
        format!(
            "const v0 = {{ b: 1, a: 2 }};
{rest}const t: Todo = {{ ...v{last}, c: 1 }}; console.log(t);"
        )
    };
    let once = |i: usize| format!("...v{i}");
    assert_eq!(order(&chain(100, &once)), is("b a c", 0));
    assert_eq!(order(&chain(101, &once)), is("a b c", 1));
    let twice = |i: usize| format!("...v{i}, ...v{i}");
    assert_eq!(order(&chain(60, &twice)), is("b a c", 0));
}

/// Issue #224: a value gets in under a key that its own type does not name:
/// by an index signature, by `[Symbol.iterator]`, by a cast to a type with
/// more keys, and by `for (out of rows)` with an `out` that is there already.
/// Nothing was noted for these, and the fields were moved. `Q` is made as
/// `a b` and `R` as `b a`: where a `Q` gets into `R` the order is not certain.
/// In the others (`false`) none does, and `R` has the order it is made in.
#[test]
fn values_under_keys_their_type_does_not_name_are_followed() {
    let shapes = [
        (
            "json_cast",
            true,
            "type Json = string | number | boolean | null | Json[] | { [k: string]: Json };
const data: Json = JSON.parse('{\"rows\":[{\"a\":1,\"b\":2}]}');
const out = (data as { rows: R[] }).rows[0];",
        ),
        (
            "record_optional",
            true,
            "const rec: Record<string, Q> = { first: q };
const h: { first?: R } = rec;
const out = h.first!;",
        ),
        (
            "record_cast",
            true,
            "const rec: Record<string, Q> = { first: q };
const h = rec as { first: R };
const out = h.first;",
        ),
        (
            "number_index",
            true,
            "const rec: { [n: number]: Q } = { 7: q };
const h: { 7?: R } = rec;
const out = h[7]!;",
        ),
        (
            "template_index",
            true,
            "const rec: { [k: `on${string}`]: Q } = { onA: q };
const h: { onA?: R } = rec;
const out = h.onA!;",
        ),
        (
            "iterator_class",
            true,
            "class C { *[Symbol.iterator]() { yield q; } }
const rows: Iterable<R> = new C();
const [out] = rows;",
        ),
        (
            "iterator_next",
            true,
            "class It { n = 0; next(): { done: boolean; value: Q } { this.n += 1; return { done: this.n > 1, value: q }; } }
class C { [Symbol.iterator]() { return new It(); } }
const rows: Iterable<R> = new C();
const [out] = rows;",
        ),
        (
            "iterator_async",
            true,
            "class C { async *[Symbol.asyncIterator]() { yield q; } }
const rows: AsyncIterable<R> = new C();
let out: R = none;
for await (const x of rows) out = x;",
        ),
        (
            "symbol_data",
            true,
            "const tag: unique symbol = Symbol('t');
interface A { n: number; [tag]: Q }
interface B { n: number; [tag]: R }
const x: A = { n: 1, [tag]: q };
const y: B = x;
const out = y[tag];",
        ),
        (
            "for_of",
            true,
            "const qs: Q[] = [q];
let out: R = none;
for (out of qs) { }",
        ),
        (
            "for_of_set",
            true,
            "const qs = new Set([q]);
let out: R = none;
for (out of qs) { }",
        ),
        (
            "for_of_member",
            true,
            "const qs: Q[] = [q];
const box: { r: R } = { r: none };
for (box.r of qs) { }
const out = box.r;",
        ),
        (
            "for_of_pattern",
            true,
            "const hs: { r: Q }[] = [{ r: q }];
let out: R = none;
for ({ r: out } of hs) { }",
        ),
        (
            "down_base",
            true,
            "interface Base { k: number }
interface A1 extends Base { r: Q }
interface A2 extends Base { r: R }
const one: A1 = { k: 1, r: q };
const base: Base = one;
const out = (base as A2).r;",
        ),
        (
            "down_empty",
            true,
            "const held: {} = { r: q };
const out = (held as { r: R }).r;",
        ),
        (
            "record_same",
            false,
            "const rec: Record<string, R> = { first: r };
const h = rec as { first: R };
const out = h.first;",
        ),
        (
            "number_index_other",
            false,
            "const rec: { [n: number]: Q } = { 7: q };
const h: { size?: R; 7?: Q } = rec;
const out = h.size ?? r; if (h[7] === undefined) console.log(h);",
        ),
        (
            "array_optional",
            false,
            "interface L { length: number; r?: R }
const h: L = [q];
const out = h.r ?? r; if (h.length > 9) console.log(h);",
        ),
        (
            "iterator_same",
            false,
            "class C { *[Symbol.iterator]() { yield r; } }
const rows: Iterable<R> = new C();
const [out] = rows;",
        ),
        (
            "to_primitive",
            false,
            "class D { [Symbol.toPrimitive]() { return 1; } get() { return r; } }
const d: { get(): R } = new D();
const out = d.get();",
        ),
        (
            "for_of_same",
            false,
            "const rs: R[] = [r];
let out: R = none;
for (out of rs) { }",
        ),
        (
            "for_of_later",
            false,
            "interface T { a: number; b: number; c?: number }
const t: T = { b: 1, a: 2 };
for (t.c of [1]) { }
const out = r; console.log(JSON.stringify([t]).length);",
        ),
        (
            "down_literal",
            false,
            "const h = {} as { r: R };
h.r = r;
const out = h.r;",
        ),
        (
            "union_member",
            false,
            "interface Add { kind: 'add'; r: R }
interface Drop { kind: 'drop'; id: number }
const act = (x: Add | Drop): R => (x as Add).r;
if (process.argv.length > 9) act({ kind: 'drop', id: 1 });
const out = act({ kind: 'add', r });",
        ),
    ];
    let dir = tempfile::tempdir().unwrap();
    for (name, _, body) in shapes {
        let text = format!(
            "interface Q {{ a: number; b: number }}\n\
             interface R {{ a: number; b: number }}\n\
             const none: R = {{ b: 0, a: 0 }};\n\
             const q: Q = {{ a: 1, b: 2 }};\n\
             const r: R = {{ b: 1, a: 2 }};\n\
             {body}\nconsole.log(JSON.stringify(out));\nexport {{}};\n"
        );
        fs::write(dir.path().join(format!("{name}.ts")), text).unwrap();
    }
    let program = extract_ts(dir.path()).unwrap();
    for (name, gets_in, _) in shapes {
        let file = format!("{name}.ts");
        let module = program.modules.iter().find(|m| m.file == file).unwrap();
        let noted = order_notes(&program)
            .filter(|n| n.starts_with(&format!("{file}:")) && n.contains(": R:"))
            .count();
        let fields = fields_of(module, "R").join(" ");
        let wanted = if gets_in { ("a b", 1) } else { ("b a", 0) };
        assert_eq!((fields.as_str(), noted), wanted, "{name}");
    }
}

/// How often the frontend puts something into a set, which does not depend
/// on how busy the machine is: twice as many literals of one type took four
/// times as many, and the time grew with them.
#[test]
fn the_literals_of_a_type_are_gone_through_once() {
    let dir = tempfile::tempdir().unwrap();
    let counter = dir.path().join("count.mjs");
    let count = "const { add } = Set.prototype;
let times = 0;
Set.prototype.add = function (value) {
  times += 1;
  return add.call(this, value);
};
process.on(\"exit\", () => process.stderr.write(String(times)));
";
    fs::write(&counter, count).unwrap();
    let times = |literals: usize| -> usize {
        let src = dir.path().join(literals.to_string());
        fs::create_dir(&src).unwrap();
        let rows: String = (0..literals)
            .map(|i| format!("list.push({{ b: {i}, a: {i} }});\n"))
            .collect();
        let text = format!(
            "interface Todo {{ a: number; b: number }}\nconst list: Todo[] = [];\n{rows}console.log(list);\nexport {{}};\n"
        );
        fs::write(src.join("main.ts"), text).unwrap();
        let out = common::Run::new("node")
            .arg("--import")
            .arg(&counter)
            .arg(ts_frontend_dir().join("extract.mjs"))
            .arg(&src)
            .output()
            .unwrap();
        let said = String::from_utf8(out.stderr).unwrap();
        assert!(out.status.success(), "{said}");
        said.parse().unwrap()
    };
    let (some, twice) = (times(400), times(800));
    assert!(twice < 3 * some, "{some} for 400 literals, {twice} for 800");
}

/// A table of literals: the checker reads all of it each time it is asked
/// for the type, so it is asked once and not once for each row. Asked for
/// each row, these tables take longer than the limit here.
#[test]
fn the_order_of_a_large_table_is_found_in_time() {
    let rows = |start: &str, row: &dyn Fn(usize) -> String, count: usize, end: &str| {
        let rows: Vec<String> = (0..count).map(row).collect();
        format!("{start}{}{end}", rows.join(",\n"))
    };
    let literal = |i: usize| format!("{{ b: {i}, a: {i} }}");
    let text = [
        "interface Todo { a: number; b: number }\n".to_string(),
        rows("const list: Todo[] = [", &literal, 1500, "];\n"),
        rows(
            "const map = new Map<string, Todo>([",
            &|i| format!("['k{i}', {}]", literal(i)),
            300,
            "]);\n",
        ),
        "console.log(list, map);\nexport {};\n".to_string(),
    ];
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("main.ts"), text.concat()).unwrap();
    let start = Instant::now();
    let program = extract_ts(dir.path()).unwrap();
    let took = start.elapsed();
    assert_eq!(fields_of(&program.modules[0], "Todo").join(" "), "b a");
    assert!(took < Duration::from_secs(10), "{took:?}");
}

/// The recorded `ledger` sample makes a `Posting` in another order than
/// it declares, and no key of one is ever seen: its skeleton, which the
/// recordings hang on, stays as it was.
#[test]
fn the_recorded_ledger_keeps_its_declared_order() {
    let program =
        extract_ts(&Path::new(env!("CARGO_MANIFEST_DIR")).join("samples/ts/ledger/src")).unwrap();
    let ledger = (program.modules.iter()).find(|m| m.file == "ledger.ts");
    assert_eq!(
        fields_of(ledger.unwrap(), "Posting").join(" "),
        "date line seq account kind delta counterparty memo"
    );
    assert_eq!(program.notes, Vec::<String>::new());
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
    // `discount` changes the `Item` that `get` gives (PR #249).
    assert_eq!(
        listed(&program),
        [(
            35,
            "returned top-level value or field that the caller changes"
        )]
    );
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

/// A project function passed by name throws where it is passed, as an arrow
/// function written there does (issue #288). Not inside a `try` with a
/// `catch`, where it is only compared, or where another name is meant.
#[test]
fn a_function_passed_by_name_throws_where_it_is_passed() {
    let cases = [
        ("arrow", true, "return xs.map((x) => pick(x));"),
        ("by_name", true, "return xs.map(pick);"),
        ("for_each", true, "xs.forEach(pick); return [];"),
        ("array_from", true, "return Array.from(xs, pick);"),
        ("to_own", true, "return each(xs, pick);"),
        ("through_another", true, "return passes(xs);"),
        ("imported", true, "return xs.map(util.parse);"),
        ("of_a_const", true, "return xs.map(arrow);"),
        (
            "method",
            true,
            "const b = new Box(); return xs.map(b.read);",
        ),
        ("static_method", true, "return xs.map(Box.parse);"),
        (
            "bound",
            true,
            "const b = new Box(); return xs.map(b.read.bind(b));",
        ),
        ("called", true, "return [pick.call(null, xs[0])];"),
        (
            "conditional",
            true,
            "return xs.map(xs.length > 1 ? pick : fine);",
        ),
        ("as_a_type", true, "return xs.map(pick as Read);"),
        ("other_name", true, "const g = pick; return xs.map(g);"),
        (
            "table",
            true,
            "const t: Record<string, Read> = { pick, fine }; return [t[xs[0]](xs[1])];",
        ),
        (
            "nested",
            true,
            "return xs.flatMap((x) => x.split(\",\").map(pick));",
        ),
        (
            "finally",
            true,
            "try { return xs.map(pick); } finally { console.log(1); }",
        ),
        (
            "in_the_catch",
            true,
            "try { return []; } catch { return xs.map(pick); }",
        ),
        (
            "caught",
            false,
            "try { return xs.map(pick); } catch { return []; }",
        ),
        ("fine_by_name", false, "return xs.map(fine);"),
        ("fine_to_own", false, "return each(xs, fine);"),
        (
            "compared",
            false,
            "const g: Read = fine; return g === pick ? [] : [1];",
        ),
        ("its_name", false, "return [pick.name.length];"),
        (
            "in_a_type",
            false,
            "const g: typeof pick = fine; return xs.map(g);",
        ),
        (
            "local_name",
            false,
            "const pick = (x: string) => x.length; return xs.map(pick);",
        ),
        ("class", false, "const made = [Box]; return [made.length];"),
        ("bound_to_its_name", false, "return [new Bound().n];"),
        ("bound_to_another", true, "return [new Other().n];"),
        (
            "bound_and_called",
            true,
            "const b = new Bound(); return [b.read(xs[0])];",
        ),
    ];
    let head = r#"import * as util from "./util.ts";
type Read = (x: string) => number;
function pick(x: string): number {
  if (!x) throw new Error("empty");
  return 1;
}
const arrow = (x: string): number => pick(x);
function fine(x: string): number { return x.length; }
function each(xs: string[], f: Read): number[] { return xs.map(f); }
function passes(xs: string[]): number[] { return xs.map(pick); }
class Box {
  static parse(x: string): number { return pick(x); }
  read(x: string): number { return pick(x); }
}
class Bound {
  n = 1;
  constructor() { this.read = this.read.bind(this); }
  read(x: string): number { return pick(x); }
}
class Other {
  n = 1;
  run: Read;
  constructor() { this.run = this.read.bind(this); }
  read(x: string): number { return pick(x); }
}
"#;
    let dir = tempfile::tempdir().unwrap();
    let util = "export function parse(x: string): number { return JSON.parse(x) as number; }\n";
    fs::write(dir.path().join("util.ts"), util).unwrap();
    for (name, _, body) in &cases {
        let text = format!("{head}export function f(xs: string[]): number[] {{ {body} }}\n");
        fs::write(dir.path().join(format!("{name}.ts")), text).unwrap();
    }
    let program = extract_ts(dir.path()).unwrap();
    for (name, throws, _) in &cases {
        let file = format!("{name}.ts");
        assert_eq!(function(&program, &file, "f").throws, *throws, "{name}");
        // The function that only runs what it is given says nothing of it.
        assert!(!function(&program, &file, "each").throws, "{name}");
    }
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
        "export list",
    ] {
        assert!(found.contains(&construct), "{construct}: {found:?}");
    }
    // An `async` function is a plain one (issue #269).
    assert_eq!((program.waits.len(), program.waits[0].line), (1, 16));
}

/// Issue #269: code that may go on after what follows it is listed where the
/// entry point reaches it, by its form, and is a note elsewhere. A promise
/// that is waited for where it is made is not: that code runs in order.
#[test]
fn asynchronous_code_is_listed_by_its_form() {
    let base = "async function f(n: number): Promise<number> { if (n < 0) throw new Error(\"below\"); return n; }
function hands(n: number): Promise<number> { return f(n); }
";
    for (text, want) in [
        // Awaited, handed on, or the last thing the program does.
        (
            "async function main() { console.log(await f(1), await (f(2)), await hands(3)); }\nmain();\n",
            vec![],
        ),
        (
            "async function main() { console.log(await f(1).catch(() => 0)); }\nif (process.argv.length > 2) main();\nelse { void main(); }\n",
            vec![],
        ),
        (
            "f(1).catch((e: Error) => { console.error(e.message); process.exitCode = 1; });\nfunction below() {}\n",
            vec![],
        ),
        (
            "(async () => { await f(1); })().catch(console.error);\n",
            vec![],
        ),
        (
            "export {};\nconsole.log(await f(1));\nconsole.log(await hands(2));\n",
            vec![],
        ),
        (
            "async function twice<T>(work: () => Promise<T>) { await work(); return await work(); }\ntwice(async () => { await f(1); });\n",
            vec![],
        ),
        (
            "const run: Record<string, () => void | Promise<void>> = { a: async () => { await f(1); }, b() {} };\nawait run.a!();\nexport {};\n",
            vec![],
        ),
        // A `try` does not catch what is returned out of it.
        (
            "async function g() { try { return f(-1); } catch { return 0; } }\ng();\n",
            vec![(3, "a promise returned out of a try")],
        ),
        (
            "async function g() { try { return f(-1); } finally { console.log(1); } }\ng();\n",
            vec![(3, "a promise returned out of a try")],
        ),
        (
            "async function g() { try { return await f(-1); } catch { return f(1); } }\ng();\n",
            vec![],
        ),
        (
            "hands(1).catch(() => 0);\n",
            vec![(3, "Promise.prototype.catch of a function that is not async")],
        ),
        // Something runs before it is over.
        (
            "f(1);\nconsole.log(2);\n",
            vec![(3, "a call that nothing waits for")],
        ),
        (
            "function g() { void f(1); }\ng();\n",
            vec![(3, "a call that nothing waits for")],
        ),
        (
            "try { f(-1); } catch { console.log(1); }\n",
            vec![(3, "a call that nothing waits for")],
        ),
        (
            "for (const n of [1, 2]) f(n);\n",
            vec![(3, "a call that nothing waits for")],
        ),
        (
            "async function g() { const p = f(1); console.log(2); return await p; }\ng();\n",
            vec![(3, "a promise kept for later")],
        ),
        (
            "f(1).catch(() => 0);\nconsole.log(2);\n",
            vec![(3, "Promise.prototype.catch")],
        ),
        (
            "f(1).then((n) => console.log(n));\n",
            vec![(3, "Promise.prototype.then")],
        ),
        (
            "async function g() { await Promise.all([f(1), f(2)]); }\ng();\n",
            vec![(3, "Promise.all")],
        ),
        (
            "async function g() { await new Promise<void>((done) => done()); }\ng();\n",
            vec![(3, "new Promise")],
        ),
        (
            "[1, 2].forEach(async (n) => { await f(n); });\n",
            vec![(3, "a callback that gives a promise")],
        ),
        (
            "console.log([1, 2].map(f).length);\n",
            vec![(3, "a callback that gives a promise")],
        ),
        (
            "async function* g() { yield 1; }\nasync function h() { for await (const n of g()) console.log(n); }\nh();\n",
            vec![(3, "async generator"), (4, "for await")],
        ),
        (
            "import { createInterface } from \"node:readline\";\nasync function g() {\n  const lines = createInterface({ input: process.stdin });\n  for await (const line of lines) console.log(line);\n}\ng();\n",
            vec![(6, "for await over the lines of readline")],
        ),
        // What calls it does not know that it gives a promise.
        (
            "function now(work: () => void) { work(); }\nnow(async () => { await f(1); });\n",
            vec![(4, "a callback that gives a promise")],
        ),
        (
            "const run: Record<string, () => void> = { a: async () => { await f(1); } };\nrun.a!();\n",
            vec![(3, "an async function where a plain one is expected")],
        ),
        (
            "class Shape { draw(): void {} }\nclass Dot extends Shape { async draw(): Promise<void> { await f(1); } }\nconst s: Shape = new Dot();\ns.draw();\nnew Dot().draw();\n",
            vec![
                (4, "an async function where a plain one is expected"),
                (5, "an async function where a plain one is expected"),
            ],
        ),
        (
            "async function g(x: any) { await x; }\ng(1);\n",
            vec![(3, "await of a value whose type is not known")],
        ),
        // Node tells of `\"text\"` in other words than of a thrown one, but
        // not where it is caught or thrown by an `await` at the top level.
        (
            "async function g() { throw \"text\"; }\ng();\n",
            vec![(3, "a rejection that is not an Error")],
        ),
        (
            "async function g() { throw \"text\"; }\ng().catch(console.error);\n",
            vec![],
        ),
        (
            "async function g() { throw \"text\"; }\nawait g();\nexport {};\n",
            vec![],
        ),
        (
            "async function g() { try { await f(1); } catch (e) { throw e; } }\ng();\n",
            vec![],
        ),
        // Without `@types/node` nothing tells that these give a promise.
        (
            "import { promises as fs } from \"node:fs\";\nimport { writeFile } from \"node:fs/promises\";\nwriteFile(\"a.txt\", \"x\");\nfs.mkdir(\"d\");\nhands(1);\nf(1);\n",
            vec![
                (5, "a call that nothing waits for"),
                (6, "a call that nothing waits for"),
                (7, "a call that nothing waits for"),
            ],
        ),
    ] {
        let program = read_main(&format!("{base}{text}"));
        let found: Vec<(u32, &str)> = program
            .unsupported
            .iter()
            .filter_map(|u| {
                let form = u.construct.strip_prefix(rustport::ir::ASYNC_OUTSIDE_V1)?;
                Some((u.line, form.strip_prefix(" (")?.strip_suffix(')')?))
            })
            .collect();
        assert_eq!(found, want, "{text}");
    }
    // Nothing calls it.
    let program = read_main(&format!(
        "{base}export function g() {{ f(1); }}\nconsole.log(1);\n"
    ));
    assert_eq!(program.unsupported.len(), 0, "{:?}", program.unsupported);
    assert_eq!(program.notes.len(), 1, "{:?}", program.notes);
    assert!(
        program.notes[0]
            .starts_with("main.ts:3: a call that nothing waits for: 비동기 코드(v1 범위 밖)"),
        "{:?}",
        program.notes
    );
    // A program without any.
    let program = read_main("const then = [1].map((n) => n + 1);\nconsole.log(then);\n");
    assert_eq!((program.unsupported.len(), program.notes.len()), (0, 0));
    assert!(program.waits.is_empty());
}

/// Issue #269: what waits for a promise has its value, so a function that
/// gives one returns the value, and throws where it rejects. The functions of
/// `fs/promises` that the runtime has are those of their `Sync` forms.
#[test]
fn a_function_that_gives_a_promise_returns_its_value() {
    let program = read_main(
        "import { readFile, writeFile as save } from \"node:fs/promises\";
import { promises as fs } from \"node:fs\";
type Row = { n: number };
async function load(path: string): Promise<Row[]> {
  return JSON.parse(await readFile(path, \"utf8\")) as Row[];
}
async function quiet(path: string) {
  try { await load(path); return true; } catch { return false; }
}
function hands(path: string): Promise<Row[]> { return load(path); }
class Log {
  rows: Row[] = [];
  async add(row: Row): Promise<void> { this.rows.push(row); }
  write(path: string) { return save(path, String(this.rows.length), { mode: 0o600 }); }
}
async function main(run: () => void | Promise<void>): Promise<void> {
  const log = new Log();
  await log.add({ n: 1 });
  await log.write(\"n.txt\");
  await fs.mkdir(\"d\");
  await run();
}
main(() => {});
function plain(n: number): number { return n + 1; }
",
    );
    assert_eq!(program.unsupported.len(), 0, "{:?}", program.unsupported);
    let facts = |f: &rustport::ir::Function| (shown(&f.returns), f.throws, f.is_async);
    let of = |name: &str| facts(function_of(&program, name));
    assert_eq!(of("load"), ("@Row[]".to_string(), true, true));
    assert_eq!(of("quiet"), ("boolean".to_string(), false, true));
    assert_eq!(of("hands"), ("@Row[]".to_string(), true, false));
    assert_eq!(of("main"), ("void".to_string(), true, true));
    let main = function_of(&program, "main");
    assert_eq!(shown(&main.params[0].ty), "() => void");
    let modes = |f: &rustport::ir::Function| {
        let calls = f.file_modes.iter();
        calls.map(|m| m.call.clone()).collect::<Vec<_>>()
    };
    assert_eq!(modes(main), ["mkdirSync"]);
    let log = class_of(&program, "Log");
    let method = |name: &str| {
        log.methods
            .iter()
            .find(|m| m.function.name == name)
            .unwrap()
    };
    assert!(method("add").mutates_this && !method("add").function.throws);
    assert!(!method("write").mutates_this && method("write").function.throws);
    assert_eq!(modes(&method("write").function), ["writeFileSync"]);
    let lines: Vec<u32> = program.waits.iter().map(|at| at.line).collect();
    assert_eq!(lines, [4, 5, 7, 8, 13, 16, 18, 19, 20, 21, 23]);

    // The skeleton has plain functions, and the prompts say so.
    let skeleton = rustport::skeleton::generate(&program, "app");
    let slot = |id: &str| skeleton.slots.iter().find(|s| s.id == id).unwrap();
    assert_eq!(
        slot("main_ts::load").signature.as_deref(),
        Some("pub fn load(path: &str) -> Result<Vec<Row>, Exception>")
    );
    assert_eq!(
        slot("main_ts::quiet").signature.as_deref(),
        Some("pub fn quiet(path: &str) -> bool")
    );
    for (id, waits) in [
        ("main_ts::load", true),
        ("main_ts::main", true),
        ("main_ts::module_init", true),
        ("main_ts::hands", false),
        ("main_ts::plain", false),
    ] {
        let hints = &slot(id).hints;
        let told = hints
            .iter()
            .any(|h| h.starts_with("Everything here runs in order"));
        assert_eq!(told, waits, "{id}: {hints:?}");
    }
    // The module as a value may be called under any name.
    let text = "import * as fs from \"node:fs\";\nconst later = fs.promises;\nconsole.log(typeof later);\n";
    assert_eq!(
        listed(&read_main(text)),
        [(
            2,
            "file operation outside the v1 range (fs.promises as a value)"
        )]
    );
    // Once, however many statements wait.
    let text = "export {};\nasync function f() {}\nawait f();\nawait f();\nawait f();\n";
    let skeleton = rustport::skeleton::generate(&read_main(text), "app");
    let mut slots = skeleton.slots.iter();
    let init = slots.find(|s| s.id == "main_ts::module_init").unwrap();
    assert_eq!(init.hints.len(), 1, "{:?}", init.hints);
}

/// PR #307 and #311: a call of `fs/promises` is known as one where the module
/// is imported, is `fs.promises`, or is a `const` set to `require(..)`, and
/// where the type of a function tells of the promise. Where a program takes it
/// anywhere else it stops, once for each place: nothing else would tell of
/// `promises.rm(path)`, or of permissions that no record has.
#[test]
fn fs_promises_taken_to_where_its_calls_are_not_known_stops() {
    let read = |main: &str, io: &str| {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("main.ts"), main).unwrap();
        if !io.is_empty() {
            fs::write(dir.path().join("io.ts"), io).unwrap();
        }
        extract_ts(dir.path()).unwrap_or_else(|e| panic!("{main}: {e:?}"))
    };
    for (main, io, want) in [
        // Out of `fs`.
        (
            "import fs from \"fs\";\nconst { promises } = fs;\nasync function gone(p: string) { return promises.rm(p); }\nawait gone(\"a\");\n",
            "",
            vec![("main.ts", 2)],
        ),
        (
            "const { promises: fsp } = require(\"fs\");\nfsp.rm(\"a\");\nconsole.log(1);\n",
            "",
            vec![("main.ts", 1)],
        ),
        (
            "import fs from \"fs\";\nawait fs[\"promises\"].writeFile(\"a\", \"k\", { mode: 0o600 });\n",
            "",
            vec![("main.ts", 2)],
        ),
        // A `require` that is not set to a `const` of this file.
        (
            "let fsp = require(\"fs/promises\");\nfsp.rm(\"a\");\nconsole.log(1);\n",
            "",
            vec![("main.ts", 1)],
        ),
        (
            "var fsp = require(\"node:fs/promises\");\nfsp.rm(\"a\");\nconsole.log(1);\n",
            "",
            vec![("main.ts", 1)],
        ),
        (
            "import { fsp } from \"./io.ts\";\nfsp.rm(\"a\");\nconsole.log(1);\n",
            "export const fsp = require(\"fs/promises\");\n",
            vec![("io.ts", 1)],
        ),
        // An import that goes on.
        (
            "import { promises } from \"fs\";\nconst io = { promises };\nio.promises.rm(\"a\");\nconsole.log(1);\n",
            "",
            vec![("main.ts", 2), ("main.ts", 3)],
        ),
        (
            "import fsp from \"fs/promises\";\nconst of = (io: any) => io.rm(\"a\");\nof(fsp);\nconsole.log(1);\n",
            "",
            vec![("main.ts", 3)],
        ),
        (
            "const fsp = require(\"fs/promises\");\nconst io = fsp;\nio.rm(\"a\");\nconsole.log(1);\n",
            "",
            vec![("main.ts", 2)],
        ),
        // Through another file.
        (
            "import { promises } from \"./io.ts\";\nawait promises.writeFile(\"a\", \"k\", { mode: 0o600 });\n",
            "export { promises } from \"fs\";\n",
            vec![("io.ts", 1)],
        ),
        (
            "import { promises } from \"./io.ts\";\npromises.rm(\"a\");\nconsole.log(1);\n",
            "import { promises } from \"node:fs\";\nexport { promises };\n",
            vec![("io.ts", 2)],
        ),
        (
            "import { promises } from \"./io.ts\";\npromises.rm(\"a\");\nconsole.log(1);\n",
            "export * from \"fs\";\n",
            vec![("io.ts", 1)],
        ),
        (
            "import { fsp } from \"./io.ts\";\nfsp.rm(\"a\");\nconsole.log(1);\n",
            "export * as fsp from \"fs/promises\";\n",
            vec![("io.ts", 1)],
        ),
        (
            "import { fs } from \"./io.ts\";\nfs.promises.rm(\"a\");\nconsole.log(1);\n",
            "import * as fs from \"fs\";\nexport { fs };\n",
            vec![("main.ts", 2)],
        ),
        // A function whose type does not tell of the promise.
        (
            "const { writeFile } = require(\"fs/promises\");\nwriteFile(\"a\", \"k\").then(() => console.log(2));\nconsole.log(1);\n",
            "",
            vec![("main.ts", 1)],
        ),
        (
            "import fs from \"fs\";\nconst { readFile, ...rest } = fs.promises;\nrest.rm(\"a\");\nconsole.log(await readFile(\"b\", \"utf8\"));\n",
            "",
            vec![("main.ts", 2)],
        ),
        (
            "import { stat } from \"fs/promises\";\nconst look = stat;\nlook(\"a\").then(() => console.log(2));\nconsole.log(1);\n",
            "",
            vec![("main.ts", 2)],
        ),
    ] {
        let program = read(main, io);
        let found: Vec<(&str, u32)> = (program.unsupported.iter())
            .filter(|u| {
                u.construct == "file operation outside the v1 range (fs.promises as a value)"
            })
            .map(|u| (u.file.as_str(), u.line))
            .collect();
        assert_eq!(found, want, "{main}{io}");
    }
    let modes = |program: &Program| {
        let calls = program.module("main.ts").unwrap().file_modes.iter();
        calls
            .map(|m| (m.call.clone(), m.mode.as_ref().map(|m| m.literals.clone())))
            .collect::<Vec<_>>()
    };
    // What stays as it was.
    for main in [
        "import fsp from \"node:fs/promises\";\nawait fsp.writeFile(\"a\", \"k\", { mode: 0o600 });\n",
        "import { promises as fsp } from \"fs\";\nawait fsp.writeFile(\"a\", \"k\", { mode: 0o600 });\n",
        "import fs from \"fs\";\nawait fs.promises.writeFile(\"a\", \"k\", { mode: 0o600 });\n",
        "const fsp = require(\"fs/promises\");\nawait fsp.writeFile(\"a\", \"k\", { mode: 0o600 });\n",
        "import fs from \"fs\";\nconst { writeFile: save } = fs.promises;\nawait save(\"a\", \"k\", { mode: 0o600 });\n",
    ] {
        let program = read(main, "");
        assert_eq!(listed(&program), [], "{main}");
        let want = [("writeFileSync".to_string(), Some(vec![0o600]))];
        assert_eq!(modes(&program), want, "{main}");
    }
    for main in [
        "const jobs = { promises: [1] };\nconst { promises } = jobs;\nconsole.log({ promises }, jobs[\"promises\"]);\n",
        "import fsp, { constants } from \"fs/promises\";\nconst { R_OK } = fsp.constants;\nconsole.log(R_OK, constants.F_OK);\n",
    ] {
        assert_eq!(listed(&read(main, "")), [], "{main}");
    }
    // A function that has its type, under a name that is not followed.
    let io = "import fs from \"fs\";\nexport const { writeFile: save } = fs.promises;\n";
    let import = "import { save } from \"./io.ts\";\n";
    let program = read(
        &format!("{import}await save(\"a\", \"k\", {{ mode: 0o600 }});\n"),
        io,
    );
    assert_eq!(
        listed(&program),
        [(2, "file mode source unknown (writeFileSync)")]
    );
    let program = read(&format!("{import}await save(\"a\", \"k\");\n"), io);
    assert_eq!(listed(&program), []);
    assert_eq!(modes(&program), [("writeFileSync".to_string(), None)]);
}

/// Issue #269: a promise, or what gives one, goes only where the type of the
/// place tells of it. Elsewhere nothing says at the call that Node goes on
/// before it is over. Each program is a file of its own.
#[test]
fn a_promise_goes_only_where_the_type_tells_of_it() {
    let base = "async function f(): Promise<number> { await null; return 1; }
const add = async () => { await null; };
";
    let cases: &[(&str, &[u32])] = &[
        (
            "const commands: Record<string, () => void> = { add };\ncommands.add!();\n",
            &[3],
        ),
        (
            "const commands: Record<string, () => void> = { add: () => add() };\ncommands.add!();\n",
            &[3],
        ),
        ("const h: () => void = f;\nh();\n", &[3]),
        ("let h: () => void = () => {};\nh = f;\nh();\n", &[4]),
        (
            "const a: { cb: () => void } = { cb() {} };\na.cb = f;\na.cb();\n",
            &[4],
        ),
        (
            "const hs = [f, () => {}];\nfor (const h of hs) h();\nconsole.log(0);\n",
            &[3],
        ),
        (
            "function each(o: { onDone: () => void }) { o.onDone(); }\neach({ onDone: f });\n",
            &[4],
        ),
        (
            "function pick(): () => void { return f; }\npick()();\n",
            &[3],
        ),
        (
            "const r: { run(): void } = { async run() { await null; console.log(\"r\"); } };\nr.run();\n",
            &[3],
        ),
        (
            "interface Runner { run(): void }\nclass A { async run() { await null; console.log(\"a\"); } }\nfunction go(r: Runner) { r.run(); }\ngo(new A());\n",
            &[6],
        ),
        ("const h: () => unknown = f;\nh();\n", &[3]),
        ("const h: Function = f;\nh();\n", &[3]),
        ("function g(): unknown { return f(); }\ng();\n", &[3]),
        ("const g = () => void f();\ng();\n", &[3]),
        ("[1, 2].forEach((n) => void f(n));\n", &[3]),
        (
            "function timed<T>(label: string, work: () => T): T { const r = work(); console.log(label); return r; }\nasync function main() { await timed(\"x\", f); }\nmain();\n",
            &[4],
        ),
        (
            "const h = process.argv.length > 5 ? () => {} : f;\nh();\n",
            &[3],
        ),
        (
            "function pick(b: boolean) { if (b) return f; return () => {}; }\npick(true)();\n",
            &[3],
        ),
        (
            "function g({ cb = f }: { cb?: () => void }) { cb(); }\ng({});\n",
            &[3],
        ),
        (
            "class Store { async save() { await null; console.log(\"s\"); } }\nfunction g(s: any) { s.save(); }\ng(new Store());\n",
            &[5],
        ),
        ("const h = f as unknown as () => void;\nh();\n", &[3]),
        (
            "const m = new Map<string, () => void>([[\"a\", f]]);\nm.get(\"a\")!();\n",
            &[3],
        ),
        (
            "const hs: { run: () => void }[] = [];\nhs.push({ run: f });\nhs[0]!.run();\n",
            &[4],
        ),
        (
            "function all(...hs: (() => void)[]) { for (const h of hs) h(); }\nconst fs = [f];\nall(...fs);\n",
            &[5],
        ),
        (
            "const table = { add };\nconst commands: Record<string, () => void> = table;\ncommands.add!();\n",
            &[4],
        ),
        (
            "const o = { cb: () => {} };\nObject.assign(o, { cb: f });\no.cb();\n",
            &[4],
        ),
        (
            "function twice(cb: () => void) { cb(); }\nconst t: (cb: () => Promise<number>) => void = twice;\nt(f);\n",
            &[4, 5],
        ),
        (
            "function g(): void;\nfunction g(): Promise<void>;\nfunction g(): Promise<void> { return add(); }\ng();\n",
            &[5],
        ),
        (
            "class Shape { draw(): void {} paint() { this.draw(); } }\nclass Dot extends Shape { async draw() { await null; console.log(\"d\"); } }\nnew Dot().paint();\n",
            &[4],
        ),
        (
            "abstract class Base<T> { abstract run(): T; go() { this.run(); } }\nclass D extends Base<Promise<void>> { async run() { await null; console.log(\"d\"); } }\nnew D().go();\n",
            &[4, 5],
        ),
        (
            "class Q<T> { work: (() => T) | undefined; go() { this.work?.(); } }\nconst q = new Q<Promise<number>>();\nq.work = f;\nq.go();\n",
            &[4],
        ),
        (
            "interface Cmd<T> { run(): T }\nclass C implements Cmd<Promise<void>> { async run() { await null; console.log(\"c\"); } }\nfunction exec<T>(c: Cmd<T>) { c.run(); }\nexec(new C());\n",
            &[4, 6],
        ),
        (
            "function wrap<F extends (...a: any[]) => any>(fn: F) { fn(); }\nwrap(f);\n",
            &[4],
        ),
        (
            "function id<T>(x: T): T { return x; }\nconst h: () => void = id(f);\nh();\n",
            &[4],
        ),
        ("let h: () => void = () => {};\n[h] = [f];\nh();\n", &[4]),
        (
            "let h: () => void = () => {};\nfor (h of [f]) h();\nconsole.log(0);\n",
            &[4],
        ),
        (
            "class S { get data(): Promise<number> { return f(); } }\nconst s = new S();\ns.data; console.log(\"after\");\n",
            &[5],
        ),
        (
            "class S { get data(): Promise<number> { return f(); } }\nconst { data } = new S();\nconsole.log(0);\n",
            &[4],
        ),
        (
            "function* g(): Generator<() => void> { yield f; }\nfor (const h of g()) h();\nconsole.log(0);\n",
            &[3],
        ),
        (
            "class Job { async run() { await null; console.log(\"j\"); } }\nfunction go(C: new () => { run(): void }) { new C().run(); }\ngo(Job);\n",
            &[5],
        ),
        (
            "import { writeFile } from \"node:fs/promises\";\nwriteFile(\"a.txt\", \"x\"); console.log(\"after\");\n",
            &[4],
        ),
        (
            "async function g() { try { throw new Error(\"x\"); } catch { return f(); } finally { console.log(\"fin\"); } }\ng();\n",
            &[3],
        ),
        ("async function g() { await (f() && f(2)); }\ng();\n", &[3]),
        (
            "class T { then(done: (n: number) => void) { console.log(\"then\"); done(1); } }\nasync function g() { console.log(await new T()); }\ng();\n",
            &[4],
        ),
        (
            "async function t(s: TemplateStringsArray) { await null; console.log(\"t\"); }\nt`x`;\n",
            &[4],
        ),
        (
            "process.on(\"unhandledRejection\", () => { process.exit(4); });\nasync function main() { await f(); throw new Error(\"x\"); }\nmain();\n",
            &[3],
        ),
        (
            "async function g(): Promise<any> { return f; }\nasync function main() { (await g())(); }\nmain();\n",
            &[3],
        ),
        (
            "class A { cb: () => void = () => {}; constructor() { this.cb = f; } go() { this.cb(); } }\nnew A().go();\n",
            &[3],
        ),
        (
            "interface Hooks { done?(): void }\nfunction go(h: Hooks = {}) { h.done?.(); }\ngo({ async done() { await null; console.log(\"d\"); } });\n",
            &[5],
        ),
        ("import(\"./main.ts\");\n", &[3]),
        (
            "async function g() { console.log(await (f(0) || f(2))); }\ng();\n",
            &[3],
        ),
        (
            "async function g() { console.log(await (f(0) ?? f(2))); }\ng();\n",
            &[3],
        ),
        ("f(0) || f(2);\nconsole.log(0);\n", &[3]),
        (
            "let p: Promise<number> | undefined;\nasync function g() { return await (p ??= f()); }\ng();\n",
            &[4],
        ),
        (
            "async function g() { await using h = { async [Symbol.asyncDispose]() { console.log(\"d\"); } }; console.log(\"b\"); }\ng();\n",
            &[3],
        ),
        (
            "type R<T> = T extends string ? void : Promise<void>;\nfunction run<T>(x: T): R<T> { return add() as R<T>; }\nrun(\"a\");\nconsole.log(1);\n",
            &[4],
        ),
        (
            "class It { *[Symbol.iterator](): Generator<() => void> { yield add; } }\nfor (const h of new It()) h();\nconsole.log(1);\n",
            &[3],
        ),
        ("async function g() { await (f(), f(2)); }\ng();\n", &[3]),
        ("try { f(9); } catch { console.log(\"c\"); }\n", &[3]),
        (
            "abstract class S { abstract go(): void; run() { this.go(); console.log(\"after\"); } }\nclass T extends S { async go() { await null; console.log(\"go\"); } }\nnew T().run();\n",
            &[4],
        ),
        (
            "type H = { a: () => Promise<void> };\ntype V = { [K in keyof H]: () => void };\nconst h: H = { a: add };\nconst v: V = h;\nv.a();\nconsole.log(1);\n",
            &[6],
        ),
        (
            "import { setTimeout as sleep } from \"node:timers/promises\";\nsleep(10);\nconsole.log(0);\n",
            &[3],
        ),
        (
            "const commands: Record<string, (a: string[]) => Promise<void> | void> = { add, list() { console.log(\"l\"); } };\nasync function main() { const c = commands[process.argv[2] ?? \"add\"]; if (!c) { console.log(Object.keys(commands).join()); return; } await c([]); }\nmain();\n",
            &[],
        ),
        (
            "interface Repo { all(): Promise<number[]>; name: string }\nclass Mem implements Repo { name = \"m\"; async all() { return [1]; } }\nasync function show(r: Repo) { console.log(r.name, await r.all()); }\nshow(new Mem());\n",
            &[],
        ),
        (
            "async function retry<T>(n: number, work: () => Promise<T>): Promise<T> { try { return await work(); } catch (e) { if (n < 1) throw e; return retry(n - 1, work); } }\nasync function main() { console.log(await retry(2, () => f(1))); }\nmain();\n",
            &[],
        ),
        (
            "class Store { async load() { return 1; } }\nconst stores = [new Store(), new Store()];\nconst byName = new Map([[\"a\", new Store()]]);\nasync function main() { for (const s of stores) await s.load(); await byName.get(\"a\")?.load(); }\nmain();\n",
            &[],
        ),
        (
            "function pick(name: string): (() => Promise<unknown>) | undefined { return name === \"a\" ? f : undefined; }\nasync function main() { await pick(\"a\")?.(); }\nmain();\n",
            &[],
        ),
        (
            "async function main() { const o: any = JSON.parse(\"{}\"); console.log(JSON.stringify(o), String(await f())); }\nmain();\n",
            &[],
        ),
        (
            "function group<T>(xs: T[], key: (x: T) => string): Record<string, T[]> { const out: Record<string, T[]> = {}; for (const x of xs) (out[key(x)] ??= []).push(x); return out; }\nasync function main() { console.log(group([1, 2], (n) => String(n % 2)), await f()); }\nmain();\n",
            &[],
        ),
        (
            "class S { get data(): Promise<number> { return f(); } }\nasync function main() { console.log(await new S().data); }\nmain();\n",
            &[],
        ),
        (
            "async function main(done?: () => void | Promise<void>) { await done?.(); console.log(\"m\"); }\nmain(add);\n",
            &[],
        ),
        (
            "class A { async run(): Promise<void> { console.log(\"a\"); } }\nclass B extends A { override async run(): Promise<void> { await super.run(); console.log(\"b\"); } }\nasync function main() { const a: A = new B(); await a.run(); }\nmain();\n",
            &[],
        ),
        (
            "class Store { n = 1; async load() {} }\nconst s = new Store();\nconsole.log(s, JSON.stringify(s));\n",
            &[],
        ),
        (
            "class Bad extends Error { constructor(m: string) { super(m); this.name = \"Bad\"; } }\nasync function main() { try { throw new Bad(\"x\"); } catch (e) { if (e instanceof Bad) console.log(e.message); } await f(); }\nmain().catch((e: unknown) => { console.error(e); process.exit(1); });\n",
            &[],
        ),
        (
            "interface Repo { all(): Promise<string[]>; add(s: string): Promise<void> }\nclass Mem implements Repo { private xs: string[] = []; async all() { return this.xs; } async add(s: string) { this.xs.push(s); } }\nclass Service { constructor(private readonly repo: Repo) {} async run(s: string) { await this.repo.add(s); return (await this.repo.all()).length; } }\nasync function main(): Promise<void> { const s = new Service(new Mem()); console.log(await s.run(\"a\")); }\nmain().catch((err) => { console.error(err); process.exitCode = 1; });\n",
            &[],
        ),
        (
            "interface Command { name: string; help?: string; run(args: string[]): Promise<void> }\nconst commands: Command[] = [{ name: \"add\", run: async (a) => { console.log(a.length); } }, { name: \"ls\", async run() { await f(); } }];\nasync function main(argv: string[]) { const c = commands.find((c) => c.name === argv[0]) ?? commands[0]!; await c.run(argv.slice(1)); }\nawait main(process.argv.slice(2));\nexport {};\n",
            &[],
        ),
        (
            "const handlers = new Map<string, (a: string[]) => Promise<void>>([[\"add\", async (a) => { console.log(a); }]]);\nasync function main() { const h = handlers.get(\"add\"); if (h) await h([]); console.log([...handlers.keys()]); }\nmain();\n",
            &[],
        ),
        (
            "class Store { async load() { return [1]; } }\ntype Ctx = { store: Store; log: (s: string) => void };\nasync function show(ctx: Ctx) { ctx.log(String((await ctx.store.load()).length)); }\nasync function main() { const ctx: Ctx = { store: new Store(), log: (s) => console.log(s) }; await show(ctx); }\nmain();\n",
            &[],
        ),
        (
            "type Result<T> = { ok: true; value: T } | { ok: false; error: string };\nasync function attempt<T>(work: () => Promise<T>): Promise<Result<T>> { try { return { ok: true, value: await work() }; } catch (e) { return { ok: false, error: String(e) }; } }\nasync function main() { const r = await attempt(() => f(2)); if (r.ok) console.log(r.value); }\nmain();\n",
            &[],
        ),
        (
            "async function main() { const out: number[] = []; for (const n of [1, 2]) out.push(await f(n)); console.log(out.map((n) => n * 2).filter((n) => n > 1)); }\nmain();\n",
            &[],
        ),
        (
            "import process from \"node:process\";\nprocess.on(\"unhandledRejection\", () => { process.exit(4); });\nasync function main() { await f(); throw new Error(\"x\"); }\nmain();\n",
            &[4],
        ),
        (
            "class Bus { on(name: string, h: () => void): void { if (name !== \"\") h(); } }\nnew Bus().on(\"uncaughtException\", () => console.log(1));\n",
            &[],
        ),
        (
            "interface Tag { names: string[] }\ninterface Opt { tags: Tag[] }\ninterface Q { opts: Opt[] }\ninterface Sec { qs: Q[] }\ninterface Quiz { secs: Sec[] }\ninterface School { quizzes: Quiz[] }\nfunction clone<T>(x: T): T { return JSON.parse(JSON.stringify(x)) as T; }\nfunction show(x: unknown): void { console.log(x); }\nasync function main() { const all: School = { quizzes: [] }; show(clone(all)); }\nmain();\n",
            &[],
        ),
        (
            "interface Tag { run: () => Promise<void> }\ninterface Opt { tags: Tag[] }\ninterface Q { opts: Opt[] }\ninterface Sec { qs: Q[] }\ninterface Quiz { secs: Sec[] }\ninterface School { quizzes: Quiz[] }\nfunction clone<T>(x: T): T { return JSON.parse(JSON.stringify(x)) as T; }\nfunction show(x: unknown): void { console.log(x); }\nasync function main() { const all: School = { quizzes: [] }; show(clone(all)); }\nmain();\n",
            &[11],
        ),
        (
            "function show(x: unknown): void { console.log(x); }\nconst all: Map<string, Map<string, Map<string, Map<string, Map<string, number>>>>> = new Map();\nshow(all);\n",
            &[],
        ),
        (
            "interface Box<T> { v: T; pair: Box<[T, T]> | null }\nfunction show(x: unknown): void { console.log(x); }\nconst boxes: Box<number>[] = [];\nshow(boxes);\n",
            &[6],
        ),
        (
            "function go(n: number) { const h = n > 3 ? f : (n > 2 ? add : () => {}); h(); }\ngo(1);\n",
            &[3],
        ),
        (
            "function go(g?: () => void) { const h = g ?? (g || f); h(); }\ngo();\n",
            &[3],
        ),
        (
            "function go(g?: () => void) { if ((g || f) && 1 > 0) console.log(1); }\ngo();\n",
            &[],
        ),
        (
            "function go(n: number) { const no = (): void => {}; const h = n > 9 ? no : (n > 1 ? f : undefined)!; h(); }\ngo(5);\n",
            &[3],
        ),
        (
            "function go(n: number) { const no = (): void => {}; const h = n > 9 ? no : ((n > 1 ? f : undefined) as typeof f); h(); }\ngo(5);\n",
            &[3],
        ),
        (
            "function go(n: number) { const no = (): void => {}; const h = n > 9 ? no : ((n > 1 ? f : f) satisfies () => Promise<number>); h(); }\ngo(5);\n",
            &[3],
        ),
        (
            "function go(g?: () => void, k?: typeof f) { const h = g ?? (k ?? f)!; h(); }\ngo();\n",
            &[3],
        ),
    ];
    let dir = tempfile::tempdir().unwrap();
    for (i, (text, _)) in cases.iter().enumerate() {
        let text = format!("{base}{text}export {{}};\n");
        fs::write(dir.path().join(format!("case{i}.ts")), text).unwrap();
    }
    let program = extract_ts(dir.path()).unwrap_or_else(|e| panic!("{e:?}"));
    for (i, (text, want)) in cases.iter().enumerate() {
        let file = format!("case{i}.ts");
        let mut lines: Vec<u32> = program
            .unsupported
            .iter()
            .filter(|u| u.file == file && u.construct.starts_with(rustport::ir::ASYNC_OUTSIDE_V1))
            .map(|u| u.line)
            .collect();
        lines.dedup();
        assert_eq!(lines, *want, "{text}");
    }
}

/// Review of PR #311: a list of any length is read. The checker works out the
/// type of a literal anew each time it is asked, so it is asked once and not
/// for each element: that takes longer than a frontend may.
#[test]
fn a_long_list_beside_asynchronous_code_is_read() {
    let words: Vec<String> = (0..20_000).map(|n| format!("\"w{n}\"")).collect();
    let program = read_main(&format!(
        "const words = new Set([{}]);\nasync function main() {{ console.log(words.size); }}\nmain();\n",
        words.join(", ")
    ));
    assert_eq!(listed(&program), []);
}

/// Issue #269: an object that is waited for where an interface is expected is
/// one of that interface's, as it is without `await` (issue #157).
#[test]
fn an_object_that_is_waited_for_is_one_of_its_interface() {
    let base = "interface Shape { area(): number }
class Square implements Shape {
  side = 2;
  static async open(): Promise<Square> { return new Square(); }
  area(): number { return this.side * this.side; }
}
async function make(): Promise<Shape> { return new Square(); }
function show(shape: Shape): void { console.log(shape.area()); }
";
    for text in [
        "async function main() { const shape: Shape = await Square.open(); show(shape); }\nawait main();\n",
        "async function main() { const shape: Shape = await make(); show(shape); }\nawait main();\n",
        "async function main() { show(await Square.open()); }\nawait main();\n",
        "async function main() { const all: Shape[] = []; all.push(await Square.open()); show(all[0]!); }\nawait main();\n",
        "class Kept { shape: Shape | null = null; async load() { this.shape = await Square.open(); } }\nasync function main() { const kept = new Kept(); await kept.load(); if (kept.shape) show(kept.shape); }\nawait main();\n",
        "async function pass(): Promise<Shape> { return Square.open(); }\nasync function main() { show(await pass()); }\nawait main();\n",
        "async function pass(): Promise<Shape> { return await Square.open(); }\nasync function main() { show(await pass()); }\nawait main();\n",
    ] {
        let text = format!("{base}{text}");
        let plain = text.replace("async ", "").replace("await ", "");
        let plain = plain
            .replace("Promise<Square>", "Square")
            .replace("Promise<Shape>", "Shape");
        for text in [&text, &plain] {
            let program = read_main(text);
            assert_eq!(listed(&program), [], "{text}");
            let shapes = interface(&program, "Shape").objects.as_ref().expect(text);
            assert_eq!(shapes.refused, None, "{text}");
            let classes: Vec<&str> = shapes.classes.iter().map(|c| c.name.as_str()).collect();
            assert_eq!(classes, ["Square"], "{text}");
        }
    }
}

/// Issue #269: a method may run where the code does not name it, so its
/// asynchronous code is a stop and no note.
#[test]
fn asynchronous_code_in_a_method_is_listed_whoever_calls_it() {
    let base = "async function f(): Promise<void> { await null; }\n";
    for (text, want) in [
        (
            "class Jobs { *[Symbol.iterator]() { f(); yield 1; } }\nfor (const n of new Jobs()) console.log(n);\n",
            2,
        ),
        (
            "class Job { run() { f(); console.log(1); } }\nfunction go(job: any) { job.run(); }\ngo(new Job());\n",
            2,
        ),
        (
            "class Job { run() { later(); } }\nfunction later() { f(); console.log(1); }\nfunction go(job: { run(): void }) { job.run(); }\ngo(new Job());\n",
            3,
        ),
        // Not a method: the walk of issue #263 finds it.
        (
            "class Jobs { static run = () => { f(); }; }\nfunction go(jobs: any) { jobs.run(); }\ngo(Jobs);\n",
            2,
        ),
    ] {
        let program = read_main(&format!("{base}{text}"));
        let form = "asynchronous code outside the v1 range (a call that nothing waits for)";
        assert_eq!(listed(&program), [(want, form)], "{text}");
    }
}

/// Issue #269: what waits for a value has that value, so everything known of
/// the program without its `async` and `await` is known of it too: what
/// throws, what changes, and what a function gives as a copy (issue #156).
#[test]
fn waiting_for_a_value_keeps_what_is_known_of_it() {
    fn facts(program: &rustport::ir::Program) -> serde_json::Value {
        fn strip(value: &mut serde_json::Value) {
            match value {
                serde_json::Value::Object(map) => {
                    for text in ["is_async", "waits", "span", "source", "excerpt", "column"] {
                        map.remove(text);
                    }
                    map.values_mut().for_each(strip);
                }
                serde_json::Value::Array(items) => items.iter_mut().for_each(strip),
                _ => {}
            }
        }
        let mut value = serde_json::to_value(program).unwrap();
        strip(&mut value);
        value
    }
    let mut copies = Vec::new();
    for text in [
        "type Task = { id: number; done: boolean };\nconst tasks: Task[] = [{ id: 1, done: false }];\nasync function find(id: number) { return tasks.find((t) => t.id === id)!; }\nasync function hands(id: number) { return find(id); }\nasync function main() {\n  const task = await find(1);\n  task.done = true;\n  (await hands(1)).done = true;\n  for (const t of await open()) t.done = true;\n  const other = (await find(2)) ?? tasks[0]!;\n  other.done = true;\n}\nasync function open() { return tasks.filter((t) => !t.done); }\nawait main();\n",
        "type Task = { id: number; done: boolean };\nconst tasks: Task[] = [{ id: 1, done: false }];\nasync function mark(all: Task[]) { for (const t of all) t.done = true; }\nasync function all() { return tasks; }\nasync function main() {\n  await mark(tasks);\n  (await all()).push({ id: 2, done: true });\n  mark2(await all());\n}\nfunction mark2(all: Task[]) { all.pop(); }\nawait main();\n",
        "class Sum {\n  n = 0;\n  async add(x: number) { this.n += x; return this; }\n}\nconst sum = new Sum();\nasync function main() {\n  await (await sum.add(1)).add(2);\n  const same = await sum.add(3);\n  console.log(same.n);\n}\nawait main();\n",
        "const rows = [{ n: 1 }];\nasync function pick() { return rows[0]!; }\nconst best = await pick();\nrows[0]!.n = 2;\nconsole.log(best.n, rows);\n",
        "class Config {\n  static one: Config | null = null;\n  mode = \"a\";\n  static async get() { if (Config.one === null) Config.one = new Config(); return Config.one; }\n  set(mode: string) { this.mode = mode; }\n}\nasync function main() { (await Config.get()).set(\"b\"); }\nawait main();\n",
        "async function check(n: number) { if (n < 0) throw new Error(\"below\"); return n; }\nasync function hands(n: number) { return await check(n); }\nasync function quiet() { try { return await check(-1); } catch { return 0; } }\nasync function main() { console.log(await hands(1), await quiet()); }\nawait main();\n",
        "let n = 0;\nasync function next() { n += 1; return n; }\nconst first = await next();\nconst last = await next();\nconsole.log(first, last);\n",
    ] {
        let waiting = read_main(text);
        let plain = read_main(&text.replace("async ", "").replace("await ", ""));
        assert!(!waiting.waits.is_empty() && plain.waits.is_empty());
        assert_eq!(facts(&waiting), facts(&plain), "{text}");
        copies.push(waiting.copy_changes.len());
    }
    assert_eq!(copies, [4, 2, 0, 0, 1, 0, 0]);
    // `catch` gives what the call gives.
    let text = "const rows = [{ n: 1 }];
async function pick() { return rows[0]!; }
async function main() {
  const row = await pick().catch(() => ({ n: 0 }));
  row.n = 2;
}
await main();
export {};
";
    let program = read_main(text);
    let lines: Vec<u32> = program.copy_changes.iter().map(|c| c.line).collect();
    assert_eq!(lines, [5], "{:?}", program.copy_changes);
}

/// Issue #269: only the entry file does its last call last. What another
/// file waits for at its top level may go on while a third one runs.
#[test]
fn only_the_entry_file_may_end_with_an_unawaited_call() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("lib.ts"),
        "export type Row = { n: number };\nexport async function load(): Promise<number> { return 1; }\nload();\n",
    )
    .unwrap();
    for (import, lines) in [
        ("import { load } from \"./lib.ts\";", vec![("lib.ts", 3)]),
        (
            "import { type Row } from \"./lib.ts\";",
            vec![("lib.ts", 3)],
        ),
        ("export * from \"./lib.ts\";", vec![("lib.ts", 3)]),
        ("import type { Row } from \"./lib.ts\";", vec![]),
    ] {
        let main = format!("{import}\nconsole.log(1);\n");
        fs::write(dir.path().join("main.ts"), main).unwrap();
        let program = extract_ts(dir.path()).unwrap_or_else(|e| panic!("{e:?}"));
        let listed: Vec<(&str, u32)> = program
            .unsupported
            .iter()
            .filter(|u| u.construct.ends_with("(a call that nothing waits for)"))
            .map(|u| (u.file.as_str(), u.line))
            .collect();
        assert_eq!(listed, lines, "{import}");
    }
    fs::write(
        dir.path().join("lib.ts"),
        "async function load(): Promise<number> { return 1; }\nexport const n = await load();\n",
    )
    .unwrap();
    let main = "import { n } from \"./lib.ts\";\nconsole.log(n);\n";
    fs::write(dir.path().join("main.ts"), main).unwrap();
    let program = extract_ts(dir.path()).unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(
        listed(&program),
        [(
            2,
            "asynchronous code outside the v1 range (await at the top level of an imported file)"
        )]
    );
}

/// Issue #156: a getter and a setter are methods, reading or assigning the
/// property runs them, and a static field is a constant of the module.
#[test]
fn accessors_and_static_fields_are_methods_and_constants() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("box.ts"),
        r#"export class Box {
  static next = 1;
  static readonly LIMIT = 10;
  static readonly names = new Map<string, number>();
  static start = Box.next + 1;
  static label = (n: number): string => `#${n}`;
  static swapped = (n: number): number => n;
  static last?: string;
  private static own = 0;
  #reads = 0;
  items: number[] = [];

  get size(): number { return this.items.length; }
  get first(): number {
    if (this.items.length === 0) throw new Error("empty");
    return this.items[0];
  }
  set first(v: number) { this.items[0] = v; }
  get reads(): number { this.#reads += 1; return this.#reads; }
  static get count(): number { return Box.own; }
  add(v: number): this { this.items.push(v); return this; }
  say(): this { console.log(this.size); return this; }
  either(other: Box): Box { return this.size > 0 ? this : other; }
  chosen(n: number): Box | undefined { return n > 0 ? this : undefined; }
  twice(): number { return [1].map(() => { return this.size; })[0] * 2; }
}
"#,
    )
    .unwrap();
    fs::write(
        dir.path().join("use.ts"),
        r#"import { Box } from "./box.ts";
export function size(b: Box): number { return b.size; }
export function first(b: Box): number { return b.first; }
export function reads(b: Box): number { return b["reads"]; }
export function taken(b: Box): number { const { reads } = b; return reads; }
export function named(b: Box): number { const { first: f } = b; return f; }
export function write(b: Box): void { b.first = 1; }
export function grow(b: Box): void { b.first += 1; }
export function swap(b: Box, c: number[]): void { [b.first, c[0]] = [c[0], 2]; }
export function safe(b: Box): number { try { return b.first; } catch { return 0; } }
export function next(): number { return Box.next++; }
export function name(n: string): void { Box.names.set(n, 1); }
export function replace(): void { Box.swapped = (n) => n + 1; }
"#,
    )
    .unwrap();
    let program = extract_ts(dir.path()).unwrap_or_else(|e| panic!("{e:?}"));
    assert!(program.unsupported.is_empty(), "{:?}", program.unsupported);
    let Some(Item::Class(class)) = program.item("box.ts", "Box") else {
        panic!("no Box")
    };
    let fields: Vec<&str> = class.fields.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(fields, ["reads", "items"]);
    let methods: Vec<(&str, Option<Accessor>, bool, bool)> = class
        .methods
        .iter()
        .map(|m| {
            let f = &m.function;
            (f.name.as_str(), m.accessor, m.mutates_this, f.throws)
        })
        .collect();
    let (get, set) = (Some(Accessor::Get), Some(Accessor::Set));
    assert_eq!(
        methods,
        [
            ("size", get, false, false),
            ("first", get, false, true),
            ("first", set, true, false),
            ("reads", get, true, false),
            ("count", get, false, false),
            ("add", None, true, false),
            // It hands out the object itself.
            ("say", None, true, false),
            ("either", None, false, false),
            ("chosen", None, true, false),
            ("twice", None, false, false),
        ]
    );
    let handed: Vec<&str> = class
        .methods
        .iter()
        .filter(|m| m.returns_this)
        .map(|m| m.function.name.as_str())
        .collect();
    assert_eq!(handed, ["add", "say", "chosen"]);
    // `this` as a type is the class.
    assert_eq!(
        class.methods[5].function.returns,
        class.methods[7].function.returns
    );
    let items = &program.module("box.ts").unwrap().items;
    let consts: Vec<(&str, bool, bool, bool)> = items
        .iter()
        .filter_map(|i| match i {
            Item::Const(c) => Some((c.name.as_str(), c.mutated, c.in_order, c.exported)),
            _ => None,
        })
        .collect();
    assert_eq!(
        consts,
        [
            ("Box.next", true, false, true),
            ("Box.LIMIT", false, false, true),
            ("Box.names", true, false, true),
            // Reads what the program changes: once, at its place.
            ("Box.start", false, true, true),
            ("Box.swapped", true, false, true),
            ("Box.last", false, false, true),
            ("Box.own", false, false, false),
        ]
    );
    let Some(Item::Const(last)) = program.item("box.ts", "Box.last") else {
        panic!("no Box.last")
    };
    assert!(
        matches!(&last.ty, Type::Union { types } if types.contains(&Type::Undefined)),
        "{:?}",
        last.ty
    );
    assert!(function(&program, "box.ts", "Box.label").arrow);
    let uses: Vec<(&str, bool, bool)> = program
        .module("use.ts")
        .unwrap()
        .items
        .iter()
        .filter_map(|i| match i {
            Item::Function(f) => Some((
                f.name.as_str(),
                f.params.first().is_some_and(|p| p.mutated),
                f.throws,
            )),
            _ => None,
        })
        .collect();
    assert_eq!(
        uses,
        [
            ("size", false, false),
            ("first", false, true),
            ("reads", true, false),
            ("taken", true, false),
            ("named", false, true),
            ("write", true, false),
            ("grow", true, true),
            ("swap", true, false),
            ("safe", false, false),
            ("next", false, false),
            ("name", false, false),
            ("replace", false, false),
        ]
    );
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
        Type::Function { params, returns } => {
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

/// What the frontend lists of `main.ts`: each line and why.
fn listed(program: &rustport::ir::Program) -> Vec<(u32, &str)> {
    let all = program.unsupported.iter();
    all.map(|u| (u.line, u.construct.as_str())).collect()
}

/// The class `name` of `main.ts`.
fn class_of<'a>(program: &'a rustport::ir::Program, name: &str) -> &'a rustport::ir::Class {
    let Some(Item::Class(class)) = program.item("main.ts", name) else {
        panic!("{:?}", program.modules[0].items);
    };
    class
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
    assert_eq!(
        program.unsupported[0].construct,
        "name declared without a value (box)"
    );
}

/// Declarations the rules have no place for are listed with their reason.
#[test]
fn top_level_variables_without_a_place_are_listed() {
    let program =
        read_main("var twice = 1;\nvar twice = 2;\n\nconst {} = { a: 1 };\nexport const ok = 1;\n");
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
            (4, "top-level destructuring that binds no name"),
        ]
    );
    assert_eq!(constants(&program).len(), 1);
}

/// Issue #265: what a program only declares has its value from whatever
/// runs it. It is no item, and where the program reads it is listed, but
/// for the names the runtime has.
#[test]
fn names_declared_without_a_value_are_listed_where_they_are_read() {
    let program = read_main(
        "declare const process: { argv: string[] };
declare const console: { log(...xs: unknown[]): void };
declare const VERSION: string;
declare let counter: number;
declare var unread: number;
declare function now(): number;
declare class Buf { size: number; static of(n: number): Buf }
declare namespace Host { const name: string }
declare type Row = { n: number };
declare interface Col { n: number }
const args = process.argv.slice(2);
function banner(): string { return `v${VERSION}`; }
function unused(row: Row, col: Col): number { return now() + row.n + col.n; }
const made = new Buf().size + counter;
class Big extends Buf { more = { VERSION, unread: 1 }; }
function own(VERSION: string): string { return VERSION; }
console.log(banner(), args.length, made, Host.name, new Big().size, own(\"a\"));
",
    );
    let names: Vec<&str> = program.modules[0].items.iter().map(Item::name).collect();
    assert_eq!(
        names,
        [
            "Row", "Col", "args", "banner", "unused", "made", "Big", "own"
        ]
    );
    let reads = |name: &str| format!("name declared without a value ({name})");
    let found: Vec<(u32, String)> = listed(&program)
        .into_iter()
        .map(|(line, construct)| (line, construct.to_string()))
        .collect();
    assert_eq!(
        found,
        [
            (8, "namespace".to_string()),
            (12, reads("VERSION")),
            (14, reads("Buf")),
            (14, reads("counter")),
            (15, reads("Buf")),
            (15, reads("VERSION")),
            (17, reads("Host")),
        ]
    );
    assert_eq!(
        program.notes,
        [
            "main.ts:13: now: 선언만 있고 값이 없는 이름이지만 진입점에서 닿지 않는 함수에만 있어 멈추지 않습니다"
        ]
    );
    // `process` is Node's own, declared or not: reading its arguments does
    // nothing else, so `args` needs no place in the order.
    let args = &constants(&program)[0];
    assert_eq!((args.0.as_str(), args.3), ("args", false));

    // A pattern declares each of its names.
    let program = read_main(
        "declare const { VERSION, at: { day } }: { VERSION: string; at: { day: number } };
const { own } = { own: 1 };
console.log(VERSION, day, own);
",
    );
    let names: Vec<&str> = program.modules[0].items.iter().map(Item::name).collect();
    assert_eq!(names, ["own"]);
    assert_eq!(
        listed(&program),
        [(3, reads("VERSION").as_str()), (3, reads("day").as_str())]
    );
}

/// Issue #265: the same for the globals of a `.d.ts` file and of `declare
/// global`, and for an exported name read in another file. A name the
/// program has itself is its own. What only Node has (`setTimeout`, issue
/// #267) is listed too and is not looked at here.
#[test]
fn globals_of_declaration_files_are_listed_where_they_are_read() {
    let dir = tempfile::tempdir().unwrap();
    for (name, text) in [
        (
            "globals.d.ts",
            "declare const BUILD: string, LEVEL: number;\ndeclare function trace(text: string): void;\ndeclare module \"pkg\" { export const inner: number }\n",
        ),
        (
            "more.d.ts",
            "export const hidden: number;\ndeclare global { var FLAG: boolean; interface Seen { n: number } }\n",
        ),
        (
            "lib.ts",
            "export declare const TAG: string;\ndeclare global { var seen: number }\nexport const ok = 1;\n",
        ),
        (
            "main.ts",
            "import * as lib from \"./lib.ts\";
import { TAG as tag, ok } from \"./lib.ts\";
const hidden = 1;
const inner = 2;
const options: any = { BUILD, LEVEL: 3 };
function show(BUILD: string): string { return BUILD; }
const { BUILD: renamed } = options;
console.log(options.BUILD, options.trace(1), hidden, inner, show(\"a\"), renamed);
if (FLAG) trace(tag);
let kind: typeof tag | undefined;
setTimeout(() => console.log(lib.TAG, lib.ok, ok, kind, seen), 1);
",
        ),
    ] {
        fs::write(dir.path().join(name), text).unwrap();
    }
    let program = extract_ts(dir.path()).unwrap_or_else(|e| panic!("{e:?}"));
    let found: Vec<(&str, u32, &str)> = program
        .unsupported
        .iter()
        .filter(|u| u.file == "main.ts" && !u.construct.starts_with(NODE_OUTSIDE_V1))
        .map(|u| (u.construct.as_str(), u.line, u.excerpt.as_str()))
        .collect();
    assert_eq!(
        found,
        [
            ("name declared without a value (BUILD)", 5, "BUILD"),
            ("name declared without a value (FLAG)", 9, "FLAG"),
            ("name declared without a value (trace)", 9, "trace"),
            ("name declared without a value (tag)", 9, "tag"),
            ("name declared without a value (TAG)", 11, "TAG"),
            ("name declared without a value (seen)", 11, "seen"),
        ]
    );
    let lib = program.module("lib.ts").unwrap();
    let names: Vec<&str> = lib.items.iter().map(Item::name).collect();
    assert_eq!(names, ["ok"]);

    // A reference to the file changes nothing.
    fs::write(
        dir.path().join("main.ts"),
        "/// <reference path=\"./globals.d.ts\" />
console.log(BUILD, LEVEL.toFixed(1), setTimeout);
export function unused(): void { trace(\"a\"); }
",
    )
    .unwrap();
    let program = extract_ts(dir.path()).unwrap_or_else(|e| panic!("{e:?}"));
    let found: Vec<(&str, u32)> = program
        .unsupported
        .iter()
        .filter(|u| u.file == "main.ts" && !u.construct.starts_with(NODE_OUTSIDE_V1))
        .map(|u| (u.construct.as_str(), u.line))
        .collect();
    assert_eq!(
        found,
        [
            ("name declared without a value (BUILD)", 2),
            ("name declared without a value (LEVEL)", 2),
        ]
    );
    assert!(program.notes[0].starts_with("main.ts:3: trace: 선언만 있고"));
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

/// Issue #159: what `process` and `node:fs` give has the type the runtime
/// gives it. The rest of Node, and `process` and `fs` as values, stay
/// unknown, and what the project declares itself goes first.
#[test]
fn values_from_node_have_the_types_the_runtime_gives_them() {
    let program = read_main(
        r#"import * as fs from "node:fs";
import def, { appendFileSync, existsSync, readFileSync, statSync } from "fs";
import { argv as given } from "node:process";
const args = process.argv.slice(2);
const [, , first] = given;
const lines = readFileSync(0, "utf8").split("\n");
const text = fs.readFileSync("a", { encoding: "utf-8" });
const there = def.existsSync("a");
const bytes = readFileSync("a");
const named: string = "utf8";
const dynamic = readFileSync("a", named);
const size = statSync("a").size;
const home = process.env.HOME;
const own = process;
const out = process.stdout.write;
const path = process.argv[2];
const sure = process.argv[2]!;
const command = args[0];
const next = process.argv.shift();
const add = (line: string) => appendFileSync("log", line);
const stop = () => process.exit(1);
const say = (line: string) => process.stdout.write(line);
export { existsSync };
"#,
    );
    let types: Vec<(String, String)> = constants(&program)
        .into_iter()
        .map(|(name, ty, ..)| (name, shown(&ty)))
        .collect();
    let any = "any";
    assert_eq!(
        types,
        owned(&[
            ("args", "string[]"),
            ("first", "undefined | string"),
            ("lines", "string[]"),
            ("text", "string"),
            ("there", "boolean"),
            ("bytes", any),
            ("named", "string"),
            ("dynamic", any),
            ("size", any),
            ("home", any),
            ("own", any),
            ("out", any),
            // Past the end of the arguments; the checker says `string`.
            ("path", "undefined | string"),
            ("sure", "string"),
            ("command", "undefined | string"),
            ("next", "undefined | string"),
        ])
    );
    // Reading a file and taking an argument away depend on when they run.
    let in_order: Vec<String> = constants(&program)
        .into_iter()
        .filter(|(.., in_order)| *in_order)
        .map(|(name, ..)| name)
        .collect();
    assert_eq!(
        in_order,
        ["lines", "text", "there", "bytes", "dynamic", "size", "next"]
    );
    let returns: Vec<String> = ["add", "stop", "say"]
        .iter()
        .map(|name| shown(&function_of(&program, name).returns))
        .collect();
    assert_eq!(returns, ["void", "never", "boolean"]);
}

/// Review of PR #251: a function that writes through a name of its own does
/// so when it runs, so the constant made with it is computed at its place.
#[test]
fn a_constant_made_by_a_function_that_writes_is_computed_in_order() {
    for (save, in_order) in [
        ("const { stdout } = process; stdout.write(text);", true),
        ("const out = process.stdout; out.write(text);", true),
        ("const f = fs; f.appendFileSync(\"log\", text);", true),
        ("process.stdout.write(text);", true),
        ("const { argv } = process; argv.slice(2);", false),
    ] {
        let program = read_main(&format!(
            "import fs from \"node:fs\";\nfunction save(text: string): number {{ {save} return text.length; }}\nconst size = save(\"abc\");\nconsole.log(size, size);\n"
        ));
        let sizes: Vec<bool> = constants(&program).iter().map(|c| c.3).collect();
        assert_eq!(sizes, [in_order], "{save}");
    }
    let program = read_main(
        "function save(text: string, out = process.stdout): number { out.write(text); return text.length; }
const size = save(\"abc\");
console.log(size, size);
",
    );
    let sizes: Vec<bool> = constants(&program).iter().map(|c| c.3).collect();
    assert_eq!(sizes, [true]);
}

/// Issue #159: declarations the project brings go before the frontend's:
/// its own `process`, and `@types/node` where it is in the source folder.
#[test]
fn node_declarations_of_the_project_go_first() {
    let program = read_main(
        r#"declare const process: { argv: number[] };
interface RustportNode { mine: string }
const args = process.argv.slice(2);
const x: RustportNode = { mine: "a" };
"#,
    );
    // `process` itself is no constant of the project (issue #265), and
    // `RustportNode` is the project's own.
    let types: Vec<(String, String)> = constants(&program)
        .into_iter()
        .map(|(name, ty, ..)| (name, shown(&ty)))
        .collect();
    assert_eq!(
        types,
        owned(&[("args", "number[]"), ("x", "@RustportNode")])
    );
    let x = &constants(&program)[1].1;
    assert!(
        matches!(x, Type::Named { file, .. } if file == "main.ts"),
        "{x:?}"
    );

    let dir = tempfile::tempdir().unwrap();
    let types = dir.path().join("node_modules/@types/node");
    fs::create_dir_all(&types).unwrap();
    fs::write(
        types.join("package.json"),
        r#"{"name": "@types/node", "types": "index.d.ts"}"#,
    )
    .unwrap();
    fs::write(
        types.join("index.d.ts"),
        r#"declare namespace NodeJS { interface Process { argv: string[]; uptime(): number } }
declare var process: NodeJS.Process;
declare module "node:process" { export = process; }
declare module "node:fs" { export function readFileSync(p: any, o?: any): number; }
"#,
    )
    .unwrap();
    fs::write(
        dir.path().join("main.ts"),
        r#"/// <reference types="node" />
import { readFileSync } from "node:fs";
import p from "node:process";
const up = process.uptime();
const read = readFileSync("a", "utf8");
const args = p.argv;
"#,
    )
    .unwrap();
    let program = extract_ts(dir.path()).unwrap_or_else(|e| panic!("{e:?}"));
    let types: Vec<(String, String)> = constants(&program)
        .into_iter()
        .map(|(name, ty, ..)| (name, shown(&ty)))
        .collect();
    assert_eq!(
        types,
        owned(&[("up", "number"), ("read", "number"), ("args", "string[]")])
    );

    // A declaration file about something else changes nothing.
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("globals.d.ts"),
        "declare const VERSION: string;\n",
    )
    .unwrap();
    fs::write(
        dir.path().join("main.ts"),
        "/// <reference path=\"globals.d.ts\" />\nconst args = process.argv.slice(2);\nconst version = VERSION;\n",
    )
    .unwrap();
    let program = extract_ts(dir.path()).unwrap_or_else(|e| panic!("{e:?}"));
    let types: Vec<(String, String)> = constants(&program)
        .into_iter()
        .map(|(name, ty, ..)| (name, shown(&ty)))
        .collect();
    assert_eq!(types, owned(&[("args", "string[]"), ("version", "string")]));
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
        // A name is there before the value of another changes the object (review of PR
        // #324): an element of it does, or the object is what both name.
        (
            "interface Row { n: number }
const rows: Row[] = [{ n: 1 }, { n: 2 }];
function touch(all: Row[]): Row[] { for (const row of all) row.n = 9; return all; }
const best = rows[0]!;
const all = touch(rows);
console.log(best.n, all.length);
",
            vec![("rows", true)],
            vec![4, 5],
        ),
        (
            "const names = [\"b\", \"a\"];
const sorted = names.sort();
const back = names.reverse();
console.log(sorted, back);
",
            vec![("names", true)],
            vec![2, 3],
        ),
        // The elements stay as they are.
        (
            "interface Row { n: number }
const rows: Row[] = [{ n: 2 }, { n: 1 }];
const best = rows[0]!;
const sorted = rows.sort((a, b) => a.n - b.n);
console.log(best.n, sorted.length);
",
            vec![("rows", true), ("best", false), ("sorted", false)],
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

/// Review of PR #324: `const { todos } = store` is there before the value of
/// a later name changes what is in `store`, which nothing else names. Refused
/// where the change may be in the part both have, or in one the first has.
#[test]
fn a_name_is_refused_when_the_value_of_a_later_one_changes_its_object() {
    let base = "type T = { done: boolean };
type Store = { todos: T[]; cols: T[] };
const store: Store = { todos: [{ done: false }], cols: [{ done: false }] };
function mark(t: T): T { t.done = true; return t; }
function markAll(ts: T[]): T[] { for (const t of ts) t.done = true; return ts; }
function markOne(a: T[], b: T[]): T[] { a[0]!.done = true; return b; }
function sizeOf(ts: T[]): number { return ts.length; }
";
    let second = "second top-level name for an object that changes";
    for (first, later, refused) in [
        (
            "const { todos: one } = store;",
            "markAll(store.todos)",
            true,
        ),
        (
            "const { todos: one = [] } = store;",
            "markAll(store.todos)",
            true,
        ),
        (
            "const { todos: [one] } = store;",
            "markAll(store.todos)",
            true,
        ),
        ("const [one] = store.todos;", "markAll(store.todos)", true),
        ("const one = store.todos;", "markAll(store.todos)", true),
        (
            "const one = store.todos[0]!;",
            "mark(store.todos[0]!)",
            true,
        ),
        ("const one = store.todos;", "store.todos.shift()", true),
        // It changes one part and gives another.
        (
            "const one = store.todos;",
            "markOne(store.todos, store.cols)",
            true,
        ),
        (
            "const one = store.todos;",
            "markOne(store[\"todos\"], store[\"cols\"])",
            true,
        ),
        // Another part, or no change.
        ("const one = store.cols;", "markAll(store.todos)", false),
        (
            "const one = store.cols;",
            "markAll(store[\"todos\"])",
            false,
        ),
        ("const one = store.todos;", "sizeOf(store.todos)", false),
    ] {
        let text = format!("{base}{first}\nconst all = {later};\nconsole.log(one, all);\n");
        let want = if refused {
            vec![(8, second), (9, second)]
        } else {
            vec![]
        };
        assert_eq!(listed(&read_main(&text)), want, "{text}");
    }
    // The change comes before the name.
    let text = format!(
        "{base}const all = markAll(store.todos);\nconst {{ todos }} = store;\nconsole.log(todos, all);\n"
    );
    assert_eq!(listed(&read_main(&text)), [], "{text}");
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
        (
            "export const rows = [{ done: false }];
function later(row: { done: boolean }): () => void { return () => { row.done = true; }; }
const run = later(rows[0]!);
const best = rows[0]!;
run();
console.log(best.done, rows.length);
",
            vec![4],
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
        // One case has an `async` callback, which stops for its own reason.
        let found = program
            .unsupported
            .iter()
            .filter(|u| u.file == file && !u.construct.starts_with(rustport::ir::ASYNC_OUTSIDE_V1));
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

/// Security review of PR #249: `this` as a return type is an object of the
/// same class, not the same object. The `return` statements say which.
#[test]
fn the_return_statements_say_whether_a_method_returns_this() {
    let program = read_main(
        "class Money {
  n = 0;
  plus(m: number): this { const next = new Money() as this; next.n = this.n + m; return next; }
}
const a = new Money();
const b = a.plus(2);
b.n += 1;
console.log(a.n, b.n);
",
    );
    assert_eq!(program.unsupported, []);
    let plus = &class_of(&program, "Money").methods[0];
    assert!(!plus.returns_this && !plus.mutates_this);
    let state: Vec<(String, bool)> = constants(&program)
        .into_iter()
        .map(|(name, _, mutated, _)| (name, mutated))
        .collect();
    assert_eq!(state, [("a".to_string(), false), ("b".to_string(), true)]);

    // Each of 60 methods hands on the next one's value twice.
    let steps: String = (0..60)
        .map(|i| {
            let next = i + 1;
            format!("  step{i}(c: boolean): this {{ return c ? this.step{next}(c) : this.step{next}(!c); }}\n")
        })
        .collect();
    let program = read_main(&format!(
        "class Base {{
  xs: number[] = [];
  push(n: number): this {{ this.xs.push(n); return this; }}
}}
class Bag extends Base {{
  add(n: number): this {{ this.xs.push(n); return this; }}
  addAll(ns: number[]): this {{ for (const n of ns) this.xs.push(n); return this.add(0); }}
  twice(n: number) {{ return this.add(n)!.addAll([n]) as Bag; }}
  above(n: number): this {{ return super.push(n); }}
  even(n: number): this {{ return n === 0 ? this : this.odd(n - 1); }}
  odd(n: number): this {{ return n === 0 ? this : this.even(n - 1); }}
  maybe(n: number) {{ return n > 0 ? this : n < 0 ? null : undefined; }}
  each(): this {{ this.xs.forEach((n) => {{ return n; }}); return this; }}
  over(n: number): this;
  over(n: string): this;
  over(n: number | string): this {{ this.xs.push(Number(n)); return this; }}
  both(n: number): this {{ return this.over(n).over(\"1\"); }}
{steps}  step60(c: boolean): this {{ return c ? this : this.step0(!c); }}
  // Another object, or one that may be.
  fresh(): this {{ return new Bag() as this; }}
  copy(): this {{ return this.fresh(); }}
  copied(): this {{ return this.fresh().add(1); }}
  pick(ok: boolean, other: Bag) {{ return ok ? this : other; }}
  ping(n: number): this {{ return n > 0 ? this.pong(n - 1) : this; }}
  pong(n: number): this {{ return n > 0 ? this.ping(n - 1) : (new Bag() as this); }}
  of(other: Bag) {{ return other.add(1); }}
  size() {{ return this.xs.length; }}
  clear() {{ this.xs = []; }}
}}
console.log(new Bag().add(1).size());
"
    ));
    let own: Vec<&str> = class_of(&program, "Bag")
        .methods
        .iter()
        .filter(|m| m.returns_this)
        .map(|m| m.function.name.as_str())
        .filter(|name| !name.starts_with("step"))
        .collect();
    assert_eq!(
        own,
        [
            "add", "addAll", "twice", "above", "even", "odd", "maybe", "each", "over", "both"
        ]
    );
    let steps = class_of(&program, "Bag").methods.iter();
    let steps = steps.filter(|m| m.function.name.starts_with("step") && m.returns_this);
    assert_eq!(steps.count(), 61);
}

/// Review of PR #249: only a method whose type is its own class hands out a
/// `&mut` to it. A `Point` of a `Vector` is another type in Rust.
#[test]
fn a_method_typed_as_something_else_gives_a_value() {
    let program = read_main(
        "interface Point { x: number }
class Vector<T> implements Point {
  x = 0;
  tag: T | undefined;
  move(n: number): Point { this.x += n; return this; }
  toJSON(): object { return this; }
  by(n: number): Vector<T> { this.x += n; return this; }
  maybe(n: number): this | undefined { this.x += n; return n ? this : undefined; }
  plain(n: number) { this.x += n; return this; }
}
const v = new Vector<string>();
v.move(1);
console.log(v.by(2).plain(3).x);
",
    );
    let methods = &class_of(&program, "Vector").methods;
    let own: Vec<&str> = methods
        .iter()
        .filter(|m| m.returns_this)
        .map(|m| m.function.name.as_str())
        .collect();
    assert_eq!(own, ["by", "maybe", "plain"]);
    assert_eq!(program.unsupported, []);
}

/// Issues #156 and #281 together: the checker gives a signature of an
/// overloaded method, and `returns_this` is read from the one with the body.
#[test]
fn a_chain_of_overloaded_methods_returns_this() {
    let program = read_main(
        "class Sum {
  n = 0;
  add(x: number): this;
  add(x: string): this;
  add(x: any): this { this.n += Number(x); return this; }
  twice(x: number): this { return this.add(x).add(x); }
}
const sum = new Sum();
sum.twice(2).add(\"3\");
console.log(sum.n);
",
    );
    let methods = &class_of(&program, "Sum").methods;
    let own: Vec<(&str, bool)> = methods
        .iter()
        .map(|m| (m.function.name.as_str(), m.returns_this))
        .collect();
    assert_eq!(own, [("add", true), ("twice", true)]);
}

/// Review of PR #249: what a function, a method or a getter gives is a copy
/// in Rust. Where it is a top-level value, a static field or a part of the
/// object to JavaScript, a change of it is lost, and listed.
#[test]
fn changes_of_what_a_function_hands_out_are_listed() {
    const LOST: &str = "returned top-level value or field that the caller changes";
    const SECOND: &str = "second top-level name for an object that changes";
    let config = "class Config {
  static instance: Config | null = null;
  mode = \"none\";
  static getInstance(): Config { if (Config.instance === null) Config.instance = new Config(); return Config.instance; }
  set(mode: string): void { this.mode = mode; }
  get(): string { return this.mode; }
}
";
    let rooms = "const rooms = [{ id: \"a\", booked: false, tags: [\"x\"] }];
const store = { open: false, rooms };
";
    let bank = "class Account { sum = 0; pay(n: number) { this.sum += n; } }
class Bank {
  all = new Map<string, Account>();
  open(id: string): Account { let a = this.all.get(id); if (!a) { a = new Account(); this.all.set(id, a); } return a; }
  find(id: string) { return this.all.get(id); }
  get list() { return [...this.all.values()]; }
  get map() { return this.all; }
  get first(): Account { this.all.set(\"a\", new Account()); return this.all.get(\"a\")!; }
}
const bank = new Bank();
";
    for (before, more, want) in [
        // The singleton.
        (
            config,
            "Config.getInstance().set(\"fast\");\nconsole.log(Config.getInstance().get());\n",
            vec![(4, LOST)],
        ),
        (
            config,
            "function main() { const c = Config.getInstance(); c.mode = \"fast\"; }\nmain();\n",
            vec![(4, LOST)],
        ),
        (
            config,
            "function change(c: Config) { c.mode = \"fast\"; }\nchange(Config.getInstance());\n",
            vec![(4, LOST)],
        ),
        (
            config,
            "const c = Config.getInstance();\nc.set(\"fast\");\nconsole.log(Config.getInstance().get());\n",
            vec![(8, SECOND)],
        ),
        // Only read.
        (
            config,
            "const c = Config.getInstance();\nconsole.log(Config.getInstance().get(), c.get());\n",
            vec![],
        ),
        // A top-level value, a part of it, and one function through another.
        (
            rooms,
            "const getStore = () => store;\ngetStore().open = true;\nconsole.log(store.open);\n",
            vec![(3, LOST)],
        ),
        (
            rooms,
            "const getRooms = () => getStore().rooms;\nfunction getStore() { return store; }\ngetRooms().sort();\n",
            vec![(3, LOST)],
        ),
        (
            rooms,
            "function find(id: string) { return rooms.find((r) => r.id === id); }\nfunction book() { const r = find(\"a\"); if (r) r.booked = true; }\nbook();\n",
            vec![(3, LOST)],
        ),
        (
            rooms,
            "function find(id: string) { return rooms.find((r) => r.id === id); }\nrooms[0]!.booked = true;\nconsole.log(find(\"a\")!.tags.length);\n",
            vec![],
        ),
        // A new array of the elements: its own change is not theirs.
        (
            rooms,
            "const free = () => rooms.filter((r) => !r.booked);\nfree()[0]!.booked = true;\n",
            vec![(3, LOST)],
        ),
        (
            rooms,
            "const free = () => rooms.filter((r) => !r.booked);\nfree().sort();\nfree().push(rooms[0]!);\n",
            vec![],
        ),
        (
            rooms,
            "const free = () => rooms.filter((r) => !r.booked);\nfree().find((r) => r.id === \"a\")!.booked = true;\n",
            vec![(3, LOST)],
        ),
        (
            rooms,
            "const free = () => rooms.filter((r) => !r.booked);\nfree().sort().push(rooms[0]!);\n",
            vec![],
        ),
        // Made where it is asked for first.
        (
            rooms,
            "let made: { n: number } | undefined;\nfunction make() { return (made ??= { n: 0 }); }\nmake().n = 1;\n",
            vec![(4, LOST)],
        ),
        // Made anew, or no longer there.
        (
            rooms,
            "const views = () => rooms.map((r) => ({ id: r.id }));\nconst next = () => rooms.shift();\nviews()[0]!.id = \"b\";\nfunction take() { const r = next(); if (r) r.booked = true; }\ntake();\n",
            vec![],
        ),
        // A part of its object: `open` and `first` change it and give a
        // `&mut` of a class, the others a copy.
        (
            bank,
            "bank.open(\"a\").pay(5);\nbank.first.pay(5);\nconsole.log(bank.find(\"a\")!.sum, bank.map.size);\n",
            vec![],
        ),
        (bank, "bank.find(\"a\")!.pay(5);\n", vec![(5, LOST)]),
        (
            bank,
            "bank.list[0]!.pay(5);\nbank.map.clear();\n",
            vec![(6, LOST), (7, LOST)],
        ),
        // Not a part of the desk: it cannot be borrowed from it.
        (
            bank,
            "class Desk { n = 0; main() { this.n += 1; return bank; } }\nconst desk = new Desk();\ndesk.main().open(\"a\");\n",
            vec![(11, LOST)],
        ),
        (bank, "bank.list.pop();\n", vec![]),
        (
            bank,
            "const a = bank.open(\"a\");\na.pay(5);\nconsole.log(bank.open(\"a\").sum);\n",
            vec![(11, SECOND)],
        ),
    ] {
        let program = read_main(&format!("{before}{more}"));
        assert_eq!(listed(&program), want, "{more}");
    }
}

/// Functions of object literals. One that uses `this` works on the object
/// it is a field of, which it cannot reach in Rust (issue #297); an arrow
/// function has the `this` around it.
const LITERAL_THIS: &str = r#"interface Counter { n: number; inc(): number }
class Shop {
  n = 0;
  table = { up: () => ++this.n, down: () => { this.n -= 1; return this.n; } };
  handlers(): { add: (by: number) => number } { return { add: (by) => (this.n += by) }; }
}
const own = {
  n: 0,
  inc(): number { return ++this.n; }, // refused
  get next(): number { return this.n + 1; }, // refused
  set last(v: number) { this.n = v; }, // refused
  twice: function (): number { return this.n * 2; }, // refused
  half: (function (this: Counter): number { return this.n / 2; }) as () => number, // refused
  later(): number { return [1].map((x) => x + this.n)[0]; }, // refused
  read(): string { const { n } = this; return String(n); }, // refused
  add(a: number, b: number): number { return a + b; },
  make(): Shop { return new (class extends Shop { up(): number { return this.n; } })(); },
  sum: (a: number, b: number): number => a + b,
};
function make(): Counter {
  return {
    n: 0,
    inc() { return ++this.n; }, // refused
  };
}
export function unused(): Counter {
  return { n: 0, inc() { return ++this.n; } }; // noted
}
function byValue(): Counter { return { n: 0, inc() { return ++this.n; } }; } // refused
interface Makes { make(): Counter }
class Maker implements Makes {
  make(): Counter { return { n: 0, inc() { return ++this.n; } }; } // refused
}
const maker: Makes = new Maker();
console.log([byValue].map((f) => f().inc()), maker.make().inc());
const shop = new Shop();
console.log(own.inc(), own.n, own.next, own.twice(), own.half(), own.later(), own.read(), own.add(1, 2), own.sum(1, 2), own.make().n);
own.last = 5;
console.log(own.n, make().inc(), shop.table.up(), shop.handlers().add(2));
"#;

#[test]
fn a_function_of_an_object_literal_that_uses_this_is_outside_v1() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("main.ts"), LITERAL_THIS).unwrap();
    let program = extract_ts(dir.path()).unwrap_or_else(|e| panic!("{e:?}"));
    let marked: Vec<usize> = program
        .unsupported
        .iter()
        .filter(|u| {
            u.construct
                == "class use outside the v1 range (this in a function that is no class member)"
        })
        .map(|u| u.line as usize)
        .collect();
    let lines = |mark: &str| -> Vec<usize> {
        (1..)
            .zip(LITERAL_THIS.lines())
            .filter(|(_, line)| line.ends_with(mark))
            .map(|(n, _)| n)
            .collect()
    };
    assert_eq!(lines("// refused").len(), 10);
    assert_eq!(marked, lines("// refused"));
    // Nothing calls the last one.
    let noted = format!(
        "main.ts:{}: 클래스의 멤버가 아닌 함수가 this를 쓰는 코드(v1 범위 밖)",
        lines("// noted")[0]
    );
    let notes: Vec<&String> = program
        .notes
        .iter()
        .filter(|n| n.contains("this를 쓰는 코드"))
        .collect();
    assert_eq!(notes.len(), 1, "{notes:?}");
    assert!(notes[0].starts_with(&noted), "{notes:?}");
}

/// Reviews of PR #305: the same for a function that is not written in the
/// literal itself, or not in one at all. `this` is the object it is called
/// on there too.
const LOOSE_THIS: &str = r#"interface Counter { n: number; inc(): number }
function inc(this: Counter): number { return ++this.n; } // refused
function make(): Counter { return { n: 0, inc }; }
function double(this: { value: number }): void { this.value *= 2; } // refused
const obj = { value: 10, double };
const late: Counter = { n: 0, inc: () => 0 };
late.inc = function () { return ++this.n; }; // refused
const either: Counter = {
  n: 0,
  inc: obj.value > 5
    ? function (this: Counter) { return ++this.n; } // refused
    : () => 0,
};
const list = [function (this: unknown) { return this === undefined; }]; // refused
export function unused(this: Counter): number { return this.n; } // noted
function plain(n: number): number { return n + 1; }
class Shop {
  static open = 0;
  static { this.open = 1; }
  n = Shop.open;
  up = () => ++this.n;
  add = [1].map((by) => by + this.n);
  constructor() { this.n = plain(this.n); }
  get next(): number { return this.n + 1; }
}
const c = make();
obj.double();
const shop = new Shop();
console.log(c.inc(), c.inc(), c.n, obj.value, late.inc(), either.inc(), list.map((f) => f()), shop.up(), shop.next);
"#;

#[test]
fn a_function_that_is_no_class_member_and_uses_this_is_outside_v1() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("main.ts"), LOOSE_THIS).unwrap();
    let program = extract_ts(dir.path()).unwrap_or_else(|e| panic!("{e:?}"));
    let lines = |mark: &str| -> Vec<usize> {
        (1..)
            .zip(LOOSE_THIS.lines())
            .filter(|(_, line)| line.ends_with(mark))
            .map(|(n, _)| n)
            .collect()
    };
    let marked: Vec<usize> = (program.unsupported.iter())
        .filter(|u| {
            u.construct
                == "class use outside the v1 range (this in a function that is no class member)"
        })
        .map(|u| u.line as usize)
        .collect();
    assert_eq!(lines("// refused").len(), 5);
    assert_eq!(marked, lines("// refused"));
    // Nothing calls the last one.
    let noted = format!(
        "main.ts:{}: 클래스의 멤버가 아닌 함수가 this를 쓰는 코드(v1 범위 밖)",
        lines("// noted")[0]
    );
    let notes: Vec<&String> = (program.notes.iter())
        .filter(|n| n.contains("this를 쓰는 코드"))
        .collect();
    assert_eq!(notes.len(), 1, "{notes:?}");
    assert!(notes[0].starts_with(&noted), "{notes:?}");
}

/// Review of PR #249: assigning to a static field through a class that
/// extends the field's gives that class a field of its own, and an error's
/// getter for `name` is not what the code that reports errors reads. Both
/// stop the conversion where they run, and are a note elsewhere.
#[test]
fn static_fields_of_subclasses_and_error_getters_are_listed_where_they_run() {
    const SUBCLASS: &str =
        "class use outside the v1 range (a static field assigned through a subclass)";
    const GETTER: &str =
        "class use outside the v1 range (a getter for the name or message of an error)";
    let app = "class AppError extends Error {
  static count = 0;
  static seen: string[] = [];
  static bump() { this.count += 1; }
  static twice() { this.bump(); AppError.count += 1; this.seen.push(\"a\"); }
}
class NotFound extends AppError {}
class Alone { static n = 0; static bump() { this.n += 1; } }
";
    let total = "class Total {
  static n = 0;
  static set all(n: number) { this.n = n; }
}
class Sub extends Total {}
";
    let coded = "class Coded extends Error {
  code = 1;
  get name() { return `E${this.code}`; }
  get text() { return `${this.name}: ${this.message}`; }
}
class Late extends Coded { get message() { return \"late\"; } }
class Tag { get name() { return \"tag\"; } }
";
    for (before, more, want, noted) in [
        (
            app,
            "NotFound.count = 5;\nNotFound.seen.push(\"b\");\n",
            vec![(9, SUBCLASS)],
            vec![4],
        ),
        // `this` is the class the method is called on.
        (app, "NotFound.twice();\n", vec![(4, SUBCLASS)], vec![]),
        (app, "AppError.twice();\nAlone.bump();\n", vec![], vec![4]),
        (
            app,
            "class Low extends AppError { static go() { this.bump(); } static own() {} }\nLow.go();\n",
            vec![(4, SUBCLASS)],
            vec![],
        ),
        (
            app,
            "class Low extends AppError { static go() { this.bump(); } static own() {} }\nLow.own();\n",
            vec![],
            vec![4],
        ),
        (total, "Sub.all = 5;\n", vec![(3, SUBCLASS)], vec![]),
        (total, "Total.all = 5;\n", vec![], vec![3]),
        // A getter read by a pattern.
        (
            total,
            "class Count { static n = 0; static get next() { return ++this.n; } }\nclass Low extends Count {}\nconst { next } = Low;\nconsole.log(next);\n",
            vec![(6, SUBCLASS)],
            vec![3],
        ),
        (
            total,
            "class Count { static n = 0; static get next() { return ++this.n; } }\nclass Low extends Count {}\nlet next = 0;\n({ next } = Low);\nconsole.log(next);\n",
            vec![(6, SUBCLASS)],
            vec![3],
        ),
        (
            total,
            "class Count { static n = 0; static get next() { return ++this.n; } }\nclass Low extends Count {}\nconst { next } = Count;\nconsole.log(next);\n",
            vec![],
            vec![3, 6],
        ),
        (
            app,
            "function unused() { NotFound.count = 5; }\n",
            vec![],
            vec![4, 9],
        ),
        (
            coded,
            "console.log(new Late().text, new Tag().name);\n",
            vec![(3, GETTER), (6, GETTER)],
            vec![],
        ),
        (
            coded,
            "try { throw new Coded(\"a\"); } catch (e) { console.log(String(e)); }\n",
            vec![(3, GETTER)],
            vec![6],
        ),
        (
            coded,
            "function unused() { throw new Late(); }\nconsole.log(new Tag().name);\n",
            vec![],
            vec![3, 6],
        ),
    ] {
        let program = read_main(&format!("{before}{more}"));
        assert_eq!(listed(&program), want, "{more}");
        let lines: Vec<u32> = program
            .notes
            .iter()
            .filter(|n| n.contains("진입점에서 그렇게 쓰는 곳을 찾지 못해 멈추지 않습니다"))
            .map(|n| n.split(':').nth(1).unwrap().parse().unwrap())
            .collect();
        assert_eq!(lines, noted, "{more}: {:?}", program.notes);
    }
}

/// Review of PR #249: the prompt of the code that changes what a function
/// gave it says so, and what to change instead. Where the value may be a new
/// one, or is only read, no prompt says anything.
#[test]
fn prompts_say_where_a_copy_is_changed() {
    let told = |text: &str| -> Vec<(String, String)> {
        let program = read_main(text);
        let skeleton = rustport::skeleton::generate(&program, "app");
        let slots = skeleton.slots.iter().filter(|s| !s.hints.is_empty());
        slots
            .map(|s| {
                let asked = rustport::fill::prompt::describe_slot(s);
                assert!(asked.contains(&s.hints.join(" ")), "{asked}");
                (s.id.clone(), s.hints.join(" "))
            })
            .collect()
    };
    let bank = "class Account { sum = 0; pay(n: number) { this.sum += n; } }
class Bank {
  all = new Map<string, Account>();
  open(id: string): Account { const a = new Account(); this.all.set(id, a); return a; }
  get(id: string): Account { return this.all.get(id)!; }
  transfer(a: string, b: string, n: number): void {
    this.get(a).pay(-n);
    const to = this.get(b);
    to.pay(n);
  }
  total(): number { return [...this.all.values()].reduce((n, a) => n + a.sum, 0) + this.get(\"a\").sum; }
}
const bank = new Bank();
bank.open(\"a\");
bank.open(\"b\");
bank.transfer(\"a\", \"b\", 5);
console.log(bank.total());
";
    let stays = "`get` gives a copy here (lines 7, 9); in the original the change stays in the object `get` is asked of, as long as the value is still in there. Change it in its place (`get_mut(..)`, `iter_mut()` or `&mut` on the field of that object that holds the value), not in what `get` gives.";
    assert_eq!(
        told(bank),
        [("main_ts::Bank::transfer".to_string(), stays.to_string())]
    );
    let config = "class Config {
  static instance: Config | null = null;
  mode = \"none\";
  static getInstance(): Config { if (Config.instance === null) Config.instance = new Config(); return Config.instance; }
  set(mode: string): void { this.mode = mode; }
}
function setup(): void {
  Config.getInstance().set(\"fast\");
}
setup();
console.log(Config.getInstance().mode);
";
    let state = "`getInstance` gives a copy here (line 8); in the original the change stays in `Config.instance`, as long as the value is still in there. Change it in its place (`crate::main_ts::CONFIG_INSTANCE_STATE.with_borrow_mut(|v| ...)`), not in what `getInstance` gives.";
    assert_eq!(
        told(config),
        [("main_ts::setup".to_string(), state.to_string())]
    );
    // Only read.
    let read = config.replace("Config.getInstance().set(\"fast\");", "");
    assert!(told(&read).is_empty());
    let hints = |text: &str| -> Vec<(u32, String, Vec<String>, bool)> {
        let program = read_main(text);
        let changes = program.copy_changes.into_iter();
        changes
            .map(|c| {
                let values = c.values.into_iter().map(|v| v.name).collect();
                (c.line, c.from, values, c.of_object)
            })
            .collect()
    };
    let rooms = "const rooms = [{ id: 1, done: false }];
const open = () => rooms.filter((r) => !r.done);
function finish(r: { done: boolean }) { r.done = true; }
function drain(q: { id: number }[]) { while (q.length > 0) q.pop(); }
";
    let open = |line: u32| (line, "open".to_string(), vec!["rooms".to_string()], false);
    let log = "type Row = { n: number };
const row = (): Row => ({ n: 0 });
class Log {
  rows: Row[] = [row()];
  byId = new Map<string, Row>([[\"a\", row()]]);

";
    let in_log = |f: &str, use_of: &str| format!("{log}  f() {{ {f} }}\n}}\nnew Log().{use_of};\n");
    let f = |line: u32| (line, "f".to_string(), vec![], true);
    for (text, want) in [
        // An element, also through a function that is given it.
        (format!("{rooms}open().forEach(finish);\nfinish(open()[0]!);\n"), vec![open(5), open(6)]),
        // The new array of them.
        (format!("{rooms}drain(open());\nopen().reverse();\n"), vec![]),
        // The second side of `??`, and a getter read by a pattern.
        (
            "const DEFAULTS = { n: 1 };\nfunction pick(o?: { n: number }) { return o ?? DEFAULTS; }\npick().n = 5;\n".to_string(),
            vec![(3, "pick".to_string(), vec!["DEFAULTS".to_string()], false)],
        ),
        (
            "class Box { rows: number[] = []; get items() { return this.rows; } }\nfunction add(b: Box) {\n  const { items } = b;\n  items.push(1);\n}\nadd(new Box());\n".to_string(),
            vec![(4, "items".to_string(), vec![], true)],
        ),
        // What the first of two gave is a copy too, but not a new object.
        (
            "class Row { n = 0; }\nclass Table { rows = [new Row()]; first() { return this.rows[0]!; } }\nconst table = new Table();\nconst it = () => table;\nconst made = () => new Table();\nit().first().n = 1;\nmade().first().n = 2;\n".to_string(),
            vec![
                (6, "first".to_string(), vec![], true),
                (6, "it".to_string(), vec!["table".to_string()], false),
                (7, "first".to_string(), vec![], true),
            ],
        ),
        // What a function took out is no longer in the object.
        (in_log("const all = this.rows; this.rows = []; return all;", "f().push(row())"), vec![]),
        (in_log("const r = this.byId.get(\"a\")!; this.byId.delete(\"a\"); return r;", "f().n = 1"), vec![]),
        (in_log("const r = this.rows[0]!; const last = this.rows.pop()!; if (this.rows.length > 0) this.rows[0] = last; return r;", "f().n = 1"), vec![]),
        (in_log("const r = this.rows[0]!; this.rows.shift(); return r;", "f().n = 1"), vec![]),
        (in_log("const r = this.rows[this.rows.length - 1]!; this.rows.pop(); return r;", "f().n = 1"), vec![]),
        (in_log("const r = this.rows.find((x) => x.n > 0)!; this.rows.splice(this.rows.indexOf(r), 1); return r;", "f().n = 1"), vec![]),
        (in_log("const r = this.rows.find((x) => x.n > 0)!; this.rows = this.rows.filter((x) => x !== r); return r;", "f().n = 1"), vec![]),
        ("let rows: { n: number }[] = [];\nfunction drain() { const all = rows; rows = []; return all; }\ndrain().push({ n: 1 });\n".to_string(), vec![]),
        // It is again, or it was another field, or before the value was read.
        (in_log("const r = this.byId.get(\"a\")!; this.byId.delete(\"a\"); this.byId.set(\"a\", r); return r;", "f().n = 1"), vec![f(9)]),
        (in_log("const r = this.byId.get(\"a\")!; this.rows = []; return r;", "f().n = 1"), vec![f(9)]),
        (in_log("while (this.rows.length > 1) this.rows.pop(); return this.rows[0]!;", "f().n = 1"), vec![f(9)]),
        // Another element was taken out, or this one on a way that ends
        // before the `return`.
        (in_log("const r = this.byId.get(\"a\")!; if (r.n > 3) { this.byId.delete(\"a\"); return row(); } return r;", "f().n = 1"), vec![f(9)]),
        (in_log("const r = this.byId.get(\"a\")!; if (r.n > 3) { this.byId.delete(\"a\"); throw new Error(\"old\"); } return r;", "f().n = 1"), vec![f(9)]),
        (in_log("const r = this.byId.get(\"a\")!; if (r.n > 3) this.byId.delete(\"a\"); else return r; return row();", "f().n = 1"), vec![f(9)]),
        (in_log("const r = this.byId.get(\"a\")!; this.byId.delete(\"b\"); return r;", "f().n = 1"), vec![f(9)]),
        (in_log("const r = this.rows[0]!; this.rows[1] = row(); return r;", "f().n = 1"), vec![f(9)]),
        (in_log("const r = this.rows[0]!; while (this.rows.length > 2) this.rows.pop(); return r;", "f().n = 1"), vec![f(9)]),
        (in_log("const r = this.rows[0]!; this.rows = this.rows.filter((x) => x.n < 9); return r;", "f().n = 1"), vec![f(9)]),
        (in_log("const all = this.rows; this.rows.pop(); return all;", "f().push(row())"), vec![f(9)]),
        // The project has only the type of `make`, which may give a new one.
        (
            "interface Maker { make(): { n: number } }\nclass Db {\n  maker: Maker;\n  constructor(m: Maker) { this.maker = m; }\n  conn() { return this.maker.make(); }\n}\nnew Db({ make: () => ({ n: 0 }) }).conn().n = 1;\n".to_string(),
            vec![],
        ),
    ] {
        assert_eq!(hints(&text), want, "{text}");
    }
}

/// Issue #278: a function that gives a part of its parameter gives a copy
/// too. The code that changes it changes its own argument, so that is `&mut`
/// where it is a parameter, and the prompt says to change it there.
#[test]
fn a_part_of_an_argument_that_a_function_gave_is_changed_in_the_argument() {
    let types = "type In = { k: number };\ntype Row = { n: number; in: In; tags: string[] };\n";
    let gives = "const byId = (rows: Row[], n: number): Row => rows.find((r) => r.n === n)!;
const open = (rows: Row[]): Row[] => rows.filter((r) => r.n > 0);
const same = (r: Row): Row => r;
const inner = (r: Row): In => r.in;
const larger = (a: Row, b: Row): Row => (a.n > b.n ? a : b);
const twice = (rows: Row[], n: number): Row => same(byId(rows, n));
const copied = (r: Row): Row => ({ ...r });
const first = (rows: Row[]): Row => { const r = rows[0]!; rows.shift(); return r; };
const count = (r: Row): number => r.n;
const label = (r: Row, tag: string): void => { r.tags.push(tag); };
";
    // The function under test is in line 13.
    let changes = |params: &str, body: &str| {
        let program = read_main(&format!(
            "{types}{gives}export function go({params}): void {{ {body} }}\n"
        ));
        let go = program.modules[0]
            .items
            .iter()
            .find_map(|item| match item {
                Item::Function(f) if f.name == "go" => Some(f),
                _ => None,
            })
            .unwrap();
        let mutated: Vec<String> = go
            .params
            .iter()
            .filter(|p| p.mutated)
            .map(|p| p.name.clone())
            .collect();
        let told: Vec<(u32, String, Vec<String>)> = program
            .copy_changes
            .into_iter()
            .map(|c| (c.line, c.from, c.of_params))
            .collect();
        (mutated.join(" "), told)
    };
    let told = |from: &str, params: &[&str]| {
        let params = params.iter().map(|p| p.to_string()).collect();
        (13, from.to_string(), params)
    };
    for (params, body, mutated, want) in [
        (
            "todos: Row[]",
            "const t = byId(todos, 1); t.n = 2;",
            "todos",
            vec![told("byId", &["rows"])],
        ),
        // An element of the new array, and a call that changes its argument.
        (
            "todos: Row[]",
            "for (const t of open(todos)) t.n += 1;",
            "todos",
            vec![told("open", &["rows"])],
        ),
        (
            "todos: Row[]",
            "label(byId(todos, 1), \"a\");",
            "todos",
            vec![told("byId", &["rows"])],
        ),
        // One of two, through a second function, and a part of a part.
        (
            "x: Row, y: Row",
            "larger(x, y).n = 1;",
            "x y",
            vec![told("larger", &["a", "b"])],
        ),
        (
            "todos: Row[]",
            "twice(todos, 1).n = 1;",
            "todos",
            vec![told("twice", &["rows"])],
        ),
        (
            "x: Row",
            "inner(same(x)).k = 1;",
            "x",
            vec![told("inner", &["r"]), told("same", &["r"])],
        ),
        // Only read, the new array itself, a new object, a number.
        ("todos: Row[]", "console.log(byId(todos, 1).n);", "", vec![]),
        ("todos: Row[]", "open(todos).reverse();", "", vec![]),
        ("x: Row", "copied(x).n = 1;", "", vec![]),
        (
            "x: Row",
            "let n = count(x); n += 1; console.log(n);",
            "",
            vec![],
        ),
        // What the function took out is not in the argument any more.
        ("todos: Row[]", "first(todos).n = 1;", "todos", vec![]),
        // What it gives takes the place of the argument.
        ("x: Row", "x = same(x); x.n = 1;", "x", vec![]),
        (
            "x: Row",
            "let y = same(x); y = same(y); y.n = 1;",
            "x",
            vec![told("same", &["r"])],
        ),
        // Nothing else has the argument.
        (
            "",
            "same({ n: 1, in: { k: 1 }, tags: [] }).n = 2;",
            "",
            vec![],
        ),
    ] {
        assert_eq!(changes(params, body), (mutated.to_string(), want), "{body}");
    }
    let program = read_main(&format!(
        "{types}{gives}class Store {{
  rows: Row[] = [];
  mark(): void {{ byId(this.rows, 1).n = 2; }}
}}
const shared: Row[] = [];
function touch(): void {{ byId(shared, 1).n = 2; }}
new Store().mark();
touch();
"
    ));
    let skeleton = rustport::skeleton::generate(&program, "app");
    let hints = |id: &str| {
        let slot = skeleton.slots.iter().find(|s| s.id == id);
        slot.unwrap().hints.join(" ")
    };
    let copy = |line: u32| {
        format!(
            "`byId` gives a copy here (line {line}); in the original the change stays in what `byId` is given as `rows`, as long as the value is still in there. Change it in its place (`get_mut(..)`, `iter_mut()` or `&mut` on the argument for `rows`), not in what `byId` gives."
        )
    };
    assert_eq!(hints("main_ts::Store::mark"), copy(15));
    assert_eq!(hints("main_ts::touch"), copy(18));
    let mark = skeleton
        .slots
        .iter()
        .find(|s| s.id == "main_ts::Store::mark");
    let signature = mark.unwrap().signature.clone().unwrap();
    assert_eq!(signature, "pub fn mark(&mut self)");
}

/// Review of PR #324: `[...rows].sort()` gives the new array, so what is done
/// to it is not done to `rows`, and a function that gave its parameter a new
/// value gives nothing of its argument.
#[test]
fn what_is_done_to_a_copy_is_not_done_to_the_original() {
    let base = "type Row = { n: number }; type Day = { rows: Row[] };\nconst all: Row[] = [{ n: 2 }, { n: 1 }];\n";
    // The constants, parameters and objects that the program changes.
    let changed = |program: &rustport::ir::Program| -> String {
        let items = program.modules[0].items.iter();
        let names: Vec<String> = items
            .flat_map(|item| match item {
                Item::Const(c) if c.mutated => vec![c.name.clone()],
                Item::Function(f) => {
                    let params = f.params.iter().filter(|p| p.mutated);
                    params.map(|p| format!("{}.{}", f.name, p.name)).collect()
                }
                Item::Class(c) => {
                    let methods = c.methods.iter().filter(|m| m.mutates_this);
                    methods
                        .map(|m| format!("{}.{}", c.name, m.function.name))
                        .collect()
                }
                _ => Vec::new(),
            })
            .collect();
        names.join(" ")
    };
    let told = |line: u32, from: &str, params: &[&str]| {
        let params: Vec<String> = params.iter().map(|p| p.to_string()).collect();
        (line, from.to_string(), params)
    };
    for (text, want, hints) in [
        // The copy a method or a function gave, and one of its own (these were wrong before issue #278 too).
        (
            "class Box { rows: Row[] = []; sorted(): Row[] { return [...this.rows].sort((a, b) => a.n - b.n); } }\nfunction go(): void { const box = new Box(); box.sorted().pop(); }\n",
            "",
            vec![],
        ),
        (
            "function sorted(): Row[] { return all.slice().sort((a, b) => a.n - b.n); }\nfunction go(): void { sorted().shift(); }\n",
            "",
            vec![],
        ),
        (
            "function go(): void { const queue = [...all].sort((a, b) => a.n - b.n); queue.shift(); }\n",
            "",
            vec![],
        ),
        (
            "class Box { rows: Row[] = []; last(): Row | undefined { return this.rows.filter((r) => r.n > 0).reverse().shift(); } }\n",
            "",
            vec![],
        ),
        (
            "function sorted(rows: Row[]): Row[] { return [...rows].sort((a, b) => a.n - b.n); }\nconst queue = sorted(all);\nqueue.shift();\n",
            "queue",
            vec![],
        ),
        (
            "function sorted(rows: Row[]): Row[] { return [...rows].sort((a, b) => a.n - b.n); }\nfunction go(rows: Row[]): void { sorted(rows).shift(); }\n",
            "",
            vec![],
        ),
        (
            "function back(rows: Row[]): Row[] { return Array.from(rows).reverse(); }\nfunction go(rows: Row[]): void { back(rows).push({ n: 3 }); }\n",
            "",
            vec![],
        ),
        // An element is still one of the original, and `sort` alone gives the array.
        (
            "function sorted(rows: Row[]): Row[] { return [...rows].sort((a, b) => a.n - b.n); }\nfunction go(rows: Row[]): void { sorted(rows)[0]!.n = 1; }\n",
            "go.rows",
            vec![told(4, "sorted", &["rows"])],
        ),
        (
            "function go(): void { all.sort((a, b) => a.n - b.n).shift(); }\n",
            "all",
            vec![],
        ),
        // A parameter that has a new value, surely or maybe, or another one again.
        (
            "function next(r: Row): Row { r = { ...r }; r.n += 1; return r; }\nfunction go(r: Row): void { next(r).n = 0; }\n",
            "",
            vec![],
        ),
        (
            "function next(r: Row, copy: boolean): Row { if (copy) { r = { ...r }; } return r; }\nfunction go(r: Row): void { next(r, false).n = 0; }\n",
            "go.r",
            vec![told(4, "next", &["r"])],
        ),
        (
            "function next(r: Row, other: Row): Row { r = { ...r }; r = other; return r; }\nfunction go(a: Row, b: Row): void { next(a, b).n = 0; }\n",
            "go.b",
            vec![told(4, "next", &["other"])],
        ),
        // What is in a new value that is made of the old one is still the argument's.
        (
            "function go(rows: Row[]): void { rows = [...rows]; rows[0]!.n = 1; }\n",
            "go.rows",
            vec![],
        ),
        (
            "function next(day: Day): Day { day = { ...day }; return day; }\nfunction go(day: Day): void { next(day).rows.pop(); }\n",
            "go.day",
            vec![told(4, "next", &["day"])],
        ),
        (
            "function go(day: Day): void { day = { rows: [] }; day.rows.push({ n: 1 }); }\n",
            "",
            vec![],
        ),
        // One of two by a name.
        (
            "function larger(a: Row, b: Row): Row { const best = a.n > b.n ? a : b; return best; }\nfunction go(x: Row, y: Row): void { larger(x, y).n = 0; }\n",
            "go.x go.y",
            vec![told(4, "larger", &["a", "b"])],
        ),
        // Only the call has the new array, and then a name has it too.
        (
            "function same(rows: Row[]): Row[] { return rows; }\nfunction go(rows: Row[]): void { same(rows.slice()).pop(); }\n",
            "",
            vec![],
        ),
        (
            "function same(rows: Row[]): Row[] { return rows; }\nfunction go(text: string): void { same(JSON.parse(text)).pop(); }\n",
            "",
            vec![],
        ),
        (
            "function same(rows: Row[]): Row[] { return rows; }\nfunction go(rows: Row[]): void { const own = rows.slice(); same(own).pop(); console.log(own.length); }\n",
            "",
            vec![told(4, "same", &["rows"])],
        ),
        // A new value of something else has the members of that; of two, the old one's.
        (
            "function go(day: Day, all: boolean): void { let rows = day.rows; if (all) { rows = [...day.rows]; for (const r of rows) r.n = 5; } }\n",
            "go.day",
            vec![],
        ),
        (
            "function go(): void { let rows = all; rows = [...all]; rows[0]!.n = 5; }\n",
            "all",
            vec![],
        ),
        (
            "class Box { rows: Row[] = []; go(): void { let rows = this.rows; rows = [...this.rows]; rows[0]!.n = 5; } }\n",
            "Box.go",
            vec![],
        ),
        (
            "function go(day: Day, rows: Row[]): void { day = { rows }; day.rows.pop(); }\n",
            "go.rows",
            vec![],
        ),
        (
            "function go(a: Row[], b: Row[]): void { let rows = a; rows = [...b, ...a]; rows[0]!.n = 5; }\n",
            "go.a",
            vec![],
        ),
        (
            "function clear(day: Day): void { day.rows.pop(); }\nfunction go(day: Day): void { day = { ...day }; clear(day); }\n",
            "clear.day go.day",
            vec![],
        ),
        // What a callback makes is not what the function gave, but may have a part of it.
        (
            "function open(rows: Row[]): Row[] { return rows.filter((r) => r.n > 0); }\nfunction go(rows: Row[]): void { for (const r of open(rows).map((r) => ({ ...r }))) r.n = 5; }\n",
            "",
            vec![],
        ),
        (
            "function open(rows: Row[]): Row[] { return rows.filter((r) => r.n > 0); }\nfunction view(r: Row): Row { return { n: r.n }; }\nfunction go(rows: Row[]): void { open(rows).map((r) => view(r))[0]!.n = 5; }\n",
            "",
            vec![],
        ),
        (
            "function open(rows: Row[]): Row[] { return rows.filter((r) => r.n > 0); }\nfunction go(rows: Row[]): void { open(rows).flatMap((r) => [{ ...r }])[0]!.n = 5; }\n",
            "",
            vec![],
        ),
        (
            "function open(rows: Row[]): Row[] { return rows.filter((r) => r.n > 0); }\nfunction go(rows: Row[]): void { Array.from(open(rows), (r) => ({ ...r }))[0]!.n = 5; }\n",
            "",
            vec![],
        ),
        (
            "function open(rows: Row[]): Row[] { return rows.filter((r) => r.n > 0); }\nfunction go(rows: Row[]): void { open(rows).map((r) => r)[0]!.n = 5; }\n",
            "go.rows",
            vec![told(4, "open", &["rows"])],
        ),
        (
            "function open(days: Day[]): Day[] { return days.filter((d) => d.rows.length > 0); }\nfunction go(days: Day[]): void { open(days).map((d) => ({ ...d }))[0]!.rows.pop(); }\n",
            "go.days",
            vec![told(4, "open", &["days"])],
        ),
        // A name has what a function made, or what is in it, unless only the call has it.
        (
            "function first(rows: Row[]): Row { return rows[0]!; }\nfunction load(): Day { return { rows: [{ n: 1 }] }; }\nfunction go(): void { const day = load(); first(day.rows).n = 5; console.log(day); }\n",
            "",
            vec![told(5, "first", &["rows"])],
        ),
        (
            "function first(rows: Row[]): Row { return rows[0]!; }\nfunction go(): void { const days = new Map([[\"a\", [{ n: 1 }]]]); first(days.get(\"a\")!).n = 5; console.log(days); }\n",
            "",
            vec![told(4, "first", &["rows"])],
        ),
        (
            "function first(rows: Row[]): Row { return rows[0]!; }\nfunction go(): void { const rows: Row[] = [{ n: 1 }]; first(rows.filter((r) => r.n > 0)).n = 5; console.log(rows); }\n",
            "",
            vec![told(4, "first", &["rows"])],
        ),
        (
            "function first(rows: Row[]): Row { return rows[0]!; }\nfunction go(): void { const days: Day[] = [{ rows: [{ n: 1 }] }]; first(days.find((d) => d.rows.length > 0)!.rows).n = 5; first(days.at(-1)!.rows).n = 6; console.log(days); }\n",
            "",
            vec![told(4, "first", &["rows"])],
        ),
        (
            "function first(rows: Row[]): Row { return rows[0]!; }\nfunction go(): void { const rows: Record<string, Row> = { a: { n: 1 } }; first(Object.values(rows)).n = 5; console.log(rows); }\n",
            "",
            vec![told(4, "first", &["rows"])],
        ),
        (
            "function first(rows: Row[]): Row { return rows[0]!; }\nfunction load(): Day { return { rows: [{ n: 1 }] }; }\nfunction go(): void { first(load().rows).n = 5; }\n",
            "",
            vec![],
        ),
        // `reduce` gives one of the elements, or what it began with.
        (
            "function best(rows: Row[]): Row { return rows.reduce((a, b) => (a.n > b.n ? a : b)); }\nfunction go(rows: Row[]): void { best(rows).n = 5; }\n",
            "go.rows",
            vec![told(4, "best", &["rows"])],
        ),
        (
            "function open(rows: Row[]): Row[] { return rows.filter((r) => r.n > 0); }\nfunction go(rows: Row[]): void { open(rows).reduce((a, b) => (a.n > b.n ? a : b)).n = 5; }\n",
            "go.rows",
            vec![told(4, "open", &["rows"])],
        ),
        (
            "function open(rows: Row[]): Row[] { return rows.filter((r) => r.n > 0); }\nfunction go(rows: Row[]): void { const byN = open(rows).reduce((all, r) => ({ ...all, [r.n]: r.n }), {} as Record<string, number>); byN[\"0\"] = 5; }\n",
            "",
            vec![],
        ),
        (
            "function apply(steps: any[], row: Row): Row { return steps.reduce((r, step) => step(r), row); }\nfunction go(steps: any[]): void { apply(steps, { n: 1 }).n = 5; }\n",
            "",
            vec![],
        ),
    ] {
        let program = read_main(&format!("{base}{text}"));
        assert_eq!(listed(&program), [], "{text}");
        assert_eq!(changed(&program), want, "{text}");
        let copies = program.copy_changes.into_iter();
        let found: Vec<_> = copies.map(|c| (c.line, c.from, c.of_params)).collect();
        assert_eq!(found, hints, "{text}");
    }
}

/// Review of PR #324: `rel.get(row)` gives a part of `row`, so a change of it
/// is one of `row`. It is told of as one of `rel` too: whether a method may
/// give something of its own, by whatever way, is not known, and a change that
/// is not told of is lost.
#[test]
fn a_change_of_what_a_method_gave_is_told_of_for_its_object_and_its_argument() {
    const LOST: &str = "returned top-level value or field that the caller changes";
    let before = "type Row = { n: number };
function bump(r: Row): void { r.n = 9; }
function same(r: Row): Row { return r; }
function pick(rows: Row[], e: Row): Row { let r: Row; if (e.n === 1) { r = rows[0]!; } else { r = e; } return r; }
class Base { rows: Row[] = [{ n: 1 }]; own(): Row { return this.rows[0]!; } list(rows: Row[]): Row[] { return rows; } }
";
    let after = "class Holder { all = [new Rel()]; first(): Rel { return this.all[0]!; } }
const holder = new Holder();
holder.first().touch({ n: 1 });
const rel = new Rel();
rel.touch({ n: 1 });
function go(r: Rel): void { r.touch({ n: 1 }); }
go(rel);
";
    for (get, touch, below, argument) in [
        // Only a part of the argument.
        ("return e;", "const r = this.get(e); bump(r);", "", true),
        ("return e;", "bump(same(this.get(e)));", "", true),
        // What is in a new list is not seen to be the argument.
        ("return e;", "this.list([e]).forEach(bump);", "", false),
        (
            "if (this.rows.length > 5) return e; return e;",
            "bump(this.get(e));",
            "",
            true,
        ),
        // A part of its own too, in one of the branches or by another name.
        (
            "return e.n === 1 ? this.rows[0]! : e;",
            "bump(this.get(e));",
            "",
            true,
        ),
        (
            "let r: Row; if (e.n === 1) { r = this.rows[0]!; } else { r = e; } return r;",
            "bump(this.get(e));",
            "",
            true,
        ),
        (
            "let r: Row; switch (e.n) { case 1: r = this.rows[0]!; break; default: r = e; } return r;",
            "bump(this.get(e));",
            "",
            true,
        ),
        (
            "let r: Row; try { r = this.rows[0]!; if (e.n > 1) throw new Error(\"x\"); } catch { r = e; } return r;",
            "bump(this.get(e));",
            "",
            true,
        ),
        (
            "let r: Row | undefined = e.n > 1 ? e : undefined; r ??= this.rows[0]!; return r;",
            "bump(this.get(e));",
            "",
            true,
        ),
        (
            "const own = (): Row => this.rows[0]!; return e.n === 1 ? own() : e;",
            "bump(this.get(e));",
            "",
            true,
        ),
        (
            // Of the two that `r` may be, only the later is seen: not the argument.
            "let r = e; this.rows.forEach((x) => { if (x.n === e.n) r = x; }); return r;",
            "bump(this.get(e));",
            "",
            false,
        ),
        (
            "return e.n === 1 ? super.own() : e;",
            "bump(this.get(e));",
            "",
            true,
        ),
        ("return pick(this.rows, e);", "bump(this.get(e));", "", true),
        // The class below gives its own.
        (
            "return e;",
            "bump(this.get(e));",
            "class Low extends Rel { override get(e: Row): Row { return this.rows[0]!; } }\n",
            true,
        ),
    ] {
        let text = format!(
            "{before}class Rel extends Base {{ get(e: Row): Row {{ {get} }} touch(e: Row): void {{ {touch} }} }}\n{below}{after}"
        );
        let program = read_main(&text);
        let line = |start: &str| {
            let before = text.lines().take_while(|line| !line.starts_with(start));
            before.count() as u32 + 1
        };
        let refused = listed(&program).contains(&(line("class Holder"), LOST));
        assert!(refused, "{text}");
        let call = line("holder.first()");
        let mut copies = program.copy_changes.iter();
        let hinted = copies.any(|c| c.line == call && c.from == "first");
        assert!(hinted, "{text}");
        let mut copies = program.copy_changes.iter();
        let hinted = copies.any(|c| c.from == "get" && c.of_params == ["e"]);
        assert_eq!(hinted, argument, "{text}");
        let rel = class_of(&program, "Rel");
        let touch = rel.methods.iter().find(|m| m.function.name == "touch");
        assert!(touch.unwrap().mutates_this, "{text}");
        let of_touch = &touch.unwrap().function;
        assert_eq!(of_touch.params[0].mutated, argument, "{text}");
        let Some(Item::Function(go)) = program.item("main.ts", "go") else {
            panic!("{:?}", program.modules[0].items);
        };
        assert!(go.params[0].mutated, "{text}");
        let state = constants(&program);
        let rel = state.iter().find(|(name, ..)| name == "rel");
        assert!(rel.unwrap().2, "{text}");
    }
}

/// A `Rel` that a method gives and one that a function gives, each changed by
/// its `touch`.
const REL_GIVEN: &str = "class Holder { all = [new Rel()]; first(): Rel { return this.all[0]!; } }
const holder = new Holder();
const REG = new Rel();
function reg(): Rel { return REG; }
holder.first().touch({ n: 1 }, []);
reg().touch({ n: 1 }, []);
";

/// Whether the changes of the two `Rel` of [`REL_GIVEN`] are told of: in the
/// list, in the prompt and by the mark of the top-level one.
fn assert_told_of_rel(text: &str, own: bool) {
    const LOST: &str = "returned top-level value or field that the caller changes";
    let program = read_main(text);
    let line = |start: &str| {
        let before = text.lines().take_while(|line| !line.starts_with(start));
        before.count() as u32 + 1
    };
    let given = line("class Holder");
    let mut stops = listed(&program);
    stops.retain(|(line, _)| *line >= given);
    let lost = [(given, LOST), (line("function reg"), LOST)];
    assert_eq!(stops, &lost[..if own { 2 } else { 0 }], "{text}");
    let copies = program.copy_changes.iter().filter(|c| c.line >= given);
    let found: Vec<_> = copies.map(|c| (c.line, c.from.as_str())).collect();
    let told = [
        (line("holder.first()"), "first"),
        (line("reg().touch"), "reg"),
    ];
    assert_eq!(found, &told[..if own { 2 } else { 0 }], "{text}");
    let state = constants(&program);
    let reg = state.iter().find(|(name, ..)| name == "REG");
    assert_eq!(reg.unwrap().2, own, "{text}");
    let rel = class_of(&program, "Rel");
    let touch = rel.methods.iter().find(|m| m.function.name == "touch");
    assert_eq!(touch.unwrap().mutates_this, own, "{text}");
}

/// Review of PR #324: `this.collect(out)` may put something of the object in
/// `out`, so a method that calls it may give that. Its object is told of as
/// changed, whoever gave it: a function or a method.
#[test]
fn a_method_that_lets_a_call_fill_what_it_gives_may_give_its_own() {
    let before = "type Row = { n: number; next?: Row };
function bump(r: Row): void { r.n = 9; if (r.next) r.next.n = 9; }
class Store { rows: Row[] = [{ n: 1 }]; copy(out: Row[]): void { out.push(this.rows[0]!); } }
class Rel {
  rows: Row[] = [{ n: 1 }];
  store = new Store();
  take = (out: Row[]): void => { out.push(this.rows[0]!); };
  collect(out: Row[]): void { out.push(this.rows[0]!); }
  walk(i: number, out: Row[]): void { if (i < 1) { out.push(this.rows[i]!); this.walk(i + 1, out); } }
  each(f: (r: Row) => void): void { for (const r of this.rows) f(r); }
  has(n: number, out: Row[]): boolean { out.push(...this.rows); return out.length >= n; }
  index(m: Map<number, Row>): void { for (const r of this.rows) m.set(r.n, r); }
  link(e: Row): void { e.next = this.rows[0]!; }
  log(n: number): void { console.log(n); }
  touch(e: Row, es: Row[]): void { bump(this.get(e)); }
";
    for get in [
        "const out: Row[] = []; this.collect(out); return out[0] ?? e;",
        "const found: Row[] = []; this.walk(0, found); return found[0] ?? e;",
        "let best = e; this.each((r) => { best = r; }); return best;",
        "const out: Row[] = []; if (this.has(e.n, out)) return out[0]!; return e;",
        "const out: Row[] = []; this.store.copy(out); return out[0] ?? e;",
        "const m = new Map<number, Row>(); this.index(m); return m.get(1) ?? e;",
        "this.link(e); return e;",
        // A function that a field has.
        "const out: Row[] = []; this.take(out); return out[0] ?? e;",
        // The last of a comma is what it gives.
        "let i = 0; let r = e; r = (i++, this.rows[0]!); return r;",
        // Only a part of the argument: told of all the same.
        "this.log(1); return e;",
        "if (this.rows.indexOf(e) > 5) return e; return (this.rows.length, e);",
    ] {
        let text = format!("{before}  get(e: Row): Row {{ {get} }}\n}}\n{REL_GIVEN}");
        assert_told_of_rel(&text, true);
    }
}

/// Review of PR #324: a method that gives a part of its arguments gives a part
/// of its object where the caller puts that in one of them. So does one that
/// gives what it caught.
#[test]
fn a_part_of_an_object_in_an_argument_or_an_error_is_told_of() {
    let before = "type Row = { n: number; next?: Row };
class Hit extends Error { row: Row; constructor(row: Row) { super(\"hit\"); this.row = row; } }
class Box { row: Row; constructor(row: Row) { this.row = row; } open(): Row { return this.row; } }
function bump(r: Row): void { r.n = 9; }
function pick(rows: Row[], e: Row): Row { let r: Row; if (e.n === 1) { r = rows[0]!; } else { r = e; } return r; }
function tie(e: Row, rel: Rel): void { e.next = rel.rows[0]!; }
class Rel {
  rows: Row[] = [{ n: 1 }];
  get(e: Row): Row { return e; }
  first(rows: Row[], e: Row): Row { return rows[0] ?? e; }
  orMake(e: Row, make: () => Row): Row { if (e.n > 5) return e; return make(); }
  seek(n: number): void { for (const r of this.rows) if (r.n === n) throw new Hit(r); }
  tried(e: Row): Row { try { this.seek(e.n); } catch (x) { if (x instanceof Hit) return x.row; } return e; }
  next(e: Row): Row { return e.next!; }
  last(rows: Row[]): Row { return rows[rows.length - 1]!; }
  link(e: Row): void { e.next = this.rows[0]!; }
  collect(out: Row[]): void { out.push(this.rows[0]!); }
  late(r: Row = this.rows[0]!): void { bump(this.get(r)); }
";
    for (touch, own) in [
        ("bump(this.orMake(e, () => this.rows[0]!));", true),
        ("bump(this.first([this.rows[0]!], e));", true),
        (
            "let r: Row; if (e.n === 1) { r = this.rows[0]!; } else { r = e; } bump(this.get(r));",
            true,
        ),
        ("bump(this.tried(e));", true),
        // What a function, or a method of another object, was given.
        ("bump(this.get(pick(this.rows, e)));", true),
        (
            "const box = new Box(this.rows[0]!); bump(this.get(box.open()));",
            true,
        ),
        // One of two values.
        ("bump(this.get(e.next ?? this.rows[0]!));", true),
        ("bump(this.get(e.n === 9 ? e : this.rows[0]!));", true),
        (
            "const hit = es.find((r) => r.n === 1) ?? this.rows.find((r) => r.n === 1); if (hit) bump(this.get(hit));",
            true,
        ),
        (
            "const { next = this.rows[0]! } = e; bump(this.get(next));",
            true,
        ),
        ("this.late();", true),
        ("bump(this.first(es.concat(this.rows), e));", true),
        (
            "for (let i = 0; i < 2; i++) { bump(this.get(e)); e = this.rows[0]!; }",
            true,
        ),
        // Put in the argument before.
        ("e.next = this.rows[0]!; bump(this.next(e));", true),
        ("this.link(e); bump(this.next(e));", true),
        ("tie(e, this); bump(this.next(e));", true),
        ("es.push(this.rows[0]!); bump(this.last(es));", true),
        ("this.collect(es); bump(this.last(es));", true),
        ("const f = es; this.collect(f); bump(this.last(es));", true),
        // What no method of the object gave.
        (
            "bump(e); es.forEach(bump); console.log(this.get(e).n);",
            false,
        ),
    ] {
        let text =
            format!("{before}  touch(e: Row, es: Row[]): void {{ {touch} }}\n}}\n{REL_GIVEN}");
        assert_told_of_rel(&text, own);
    }
}

/// Review of PR #324: `function mark({ todos }: Store)` that changes `todos`
/// changes its argument.
#[test]
fn a_change_of_what_a_parameter_pattern_names_changes_the_argument() {
    let base = "type T = { done: boolean };
type Store = { todos: T[]; cols: T[] };
const store: Store = { todos: [{ done: false }], cols: [] };
";
    let second = "second top-level name for an object that changes";
    for (function, argument, changes) in [
        (
            "{ todos }: Store): T[] { todos[0]!.done = true; return todos; }",
            "store",
            true,
        ),
        (
            "{ todos: list }: Store): T[] { list.pop(); return list; }",
            "store",
            true,
        ),
        (
            "{ todos: list = [] }: Partial<Store>): T[] { list.pop(); return list; }",
            "store",
            true,
        ),
        (
            "{ todos: [one] }: Store): T { one!.done = true; return one!; }",
            "store",
            true,
        ),
        (
            "[one]: T[]): T { one!.done = true; return one!; }",
            "store.todos",
            true,
        ),
        (
            "{ todos }: Store): number { return todos.length; }",
            "store",
            false,
        ),
        (
            "{ todos }: Store): T[] { const own = [...todos]; own.pop(); return own; }",
            "store",
            false,
        ),
    ] {
        let program = read_main(&format!(
            "{base}function mark({function}\nconst {{ todos }} = store;\nconst all = mark({argument});\nconsole.log(todos, all);\n"
        ));
        let Some(Item::Function(mark)) = program.item("main.ts", "mark") else {
            panic!("{:?}", program.modules[0].items);
        };
        assert_eq!(mark.params[0].mutated, changes, "{function}");
        let lines: Vec<(u32, &str)> = listed(&program);
        assert_eq!(lines.contains(&(5, second)), changes, "{function}");
    }
}

/// Issue #278, for a method called through an interface (issue #157): told
/// only where the method of each class gives a part of the argument.
#[test]
fn a_part_of_an_argument_that_a_method_of_an_interface_gave() {
    let before = "interface Row { n: number }
interface Finder { find(rows: Row[]): Row }
class First implements Finder { find(rows: Row[]): Row { return rows[0]!; } }
class Last implements Finder { find(rows: Row[]): Row { return rows[rows.length - 1]!; } }
class Made implements Finder { find(rows: Row[]): Row { return { n: rows.length }; } }
function go(finder: Finder, todos: Row[]): void { finder.find(todos).n = 2; }
";
    let told = vec![(6, "find", vec!["rows"], true)];
    for (second, want) in [("Last", told), ("Made", vec![])] {
        let program = read_main(&format!(
            "{before}go(new First(), [{{ n: 1 }}]);\ngo(new {second}(), [{{ n: 1 }}]);\n"
        ));
        assert_eq!(listed(&program), []);
        let found: Vec<_> = (program.copy_changes.iter())
            .map(|c| {
                let params: Vec<_> = c.of_params.iter().map(|p| p.as_str()).collect();
                (c.line, c.from.as_str(), params, c.by_interface)
            })
            .collect();
        assert_eq!(found, want, "{second}");
    }
}

/// Review of PR #249: a prompt names the first few values and functions and
/// tells the number of the others, however many the program has.
#[test]
fn a_prompt_names_a_few_of_the_copies_it_changes() {
    let hints_of = |id: &str, text: &str| -> Vec<String> {
        let skeleton = rustport::skeleton::generate(&read_main(text), "app");
        let slot = skeleton.slots.iter().find(|s| s.id == id);
        slot.unwrap().hints.clone()
    };
    let hints = |text: &str| hints_of("main_ts::go", text);
    // `pick` gives one of `n` values.
    let pick = |n: usize| {
        let values: String = (0..n)
            .map(|i| format!("const v{i} = {{ n: 0 }};\n"))
            .collect();
        let either: String = (1..n).map(|i| format!("i === {i} ? v{i} : ")).collect();
        format!(
            "{values}const pick = (i: number) => {either}v0;\nfunction go() {{\n  pick(1).n = 1;\n}}\ngo();\n"
        )
    };
    let five = hints(&pick(5)).remove(0);
    assert!(!five.contains("more"), "{five}");
    assert_eq!(five.matches("with_borrow_mut").count(), 5, "{five}");
    let six = hints(&pick(6)).remove(0);
    assert_eq!(six.matches("with_borrow_mut").count(), 5, "{six}");
    assert!(six.contains(" or 1 more, as long as"), "{six}");
    assert!(six.contains("; the 1 more the same way), not in"), "{six}");
    // `go` changes what `n` functions give, from line `2 * n + 2` on.
    let parts = |n: usize| {
        let gives: String = (0..n)
            .map(|i| format!("const v{i} = {{ n: 0 }};\nconst f{i} = () => v{i};\n"))
            .collect();
        let changes: String = (0..n).map(|i| format!("  f{i}().n = 1;\n")).collect();
        (gives, changes)
    };
    let functions = |n: usize| {
        let (gives, changes) = parts(n);
        format!("{gives}function go() {{\n{changes}}}\ngo();\n")
    };
    assert_eq!(hints(&functions(8)).len(), 8);
    for (n, last) in [
        (
            9,
            "The same holds here for what 1 other function gives (line 28).",
        ),
        (
            11,
            "The same holds here for what 3 other functions give (lines 32, 33, 34).",
        ),
    ] {
        let told = hints(&functions(n));
        assert_eq!(told.len(), 9);
        assert!(told[7].starts_with("`f7` gives a copy here"), "{}", told[7]);
        assert_eq!(told[8], last);
    }
    // All the statements at the top of a module are one slot.
    let (gives, changes) = parts(9);
    let told = hints_of(
        "main_ts::module_init",
        &format!("{gives}{changes}f0().n = 2;\n"),
    );
    assert_eq!(told.len(), 9, "{told:?}");
    assert!(
        told[0].starts_with("`f0` gives a copy here (lines 19, 28);"),
        "{}",
        told[0]
    );
    assert_eq!(
        told[8],
        "The same holds here for what 1 other function gives (line 27)."
    );
}

/// Review of PR #249: what a constructor gives `name` is the name of the
/// classes that extend its class without a constructor.
#[test]
fn the_name_a_constructor_sets_is_read() {
    let program = read_main(
        "class Base extends Error { constructor(m: string) { super(m); this.name = this.constructor.name; } }
class Made extends Error { constructor(m: string) { super(m); this.name = new.target.name; } }
class Fixed extends Error { constructor(m: string) { super(m); this.name = \"First\"; this.name = 'FixedError'; } }
class Own extends Error { constructor(m: string) { super(m); this.name = Own.name; } }
class Some extends Error { constructor(m: string) { super(m); if (m) this.name = \"Some\"; } }
class Given extends Error { constructor(name: string) { super(\"\"); this.name = name; } }
class Plain extends Error { constructor(m: string) { super(m); } }
class A extends Base {}
class B extends Made {}
class C extends Fixed {}
class D extends Own {}
class E extends Some {}
class F extends Given {}
class G extends Plain {}
class Alone extends Error { constructor(m: string) { super(m); this.name = \"Alone\"; } }
console.log([new A(\"\"), new B(\"\"), new C(\"\"), new D(\"\"), new E(\"\"), new F(\"\"), new G(\"\")].map((e) => e.name));
",
    );
    let name = |class: &str| class_of(&program, class).sets_name.as_deref();
    assert_eq!(name("Base"), Some("constructor.name"));
    assert_eq!(name("Made"), Some("constructor.name"));
    assert_eq!(name("Fixed"), Some("'FixedError'"));
    assert_eq!(name("Own"), Some("\"Own\""));
    assert_eq!(name("Some"), Some("if (m) this.name = \"Some\";"));
    assert_eq!(name("Given"), Some("name"));
    assert_eq!(name("Plain"), None);
    // Nothing extends it.
    assert_eq!(name("Alone"), None);
}

/// Review of PR #249: a pattern that takes a getter's value runs the getter
/// also at the top level and in the parameters.
#[test]
fn a_pattern_outside_a_body_runs_the_getters_it_reads() {
    let id = "class Id {
  n = 0;
  get next() { this.n += 1; if (this.n > 9) throw new Error(\"full\"); return this.n; }
}
";
    let program = read_main(&format!(
        "{id}const id = new Id();
const still = new Id();
const {{ next }} = id;
const {{ n }} = still;
const f = ({{ next }}: Id) => next;
function g(box: number, {{ id: {{ next: n = 1 }} }}: {{ id: Id }}) {{ return n + box; }}
function each(ids: Id[]) {{ return ids.map(({{ next }}) => next); }}
function loop(ids: Id[]) {{ for (const {{ next }} of ids) console.log(next); }}
function none({{ n }}: Id) {{ return n; }}
console.log(next, n, f(id), g(1, {{ id }}), each([id]), none(id));
"
    ));
    let state: Vec<(String, bool)> = constants(&program)
        .into_iter()
        .map(|(name, _, mutated, _)| (name, mutated))
        .collect();
    let state: Vec<(&str, bool)> = state.iter().map(|(n, m)| (n.as_str(), *m)).collect();
    assert_eq!(
        state,
        [
            ("id", true),
            ("still", false),
            ("next", false),
            ("n", false)
        ]
    );
    let facts = |name: &str| {
        let f = function_of(&program, name);
        let mutated: Vec<bool> = f.params.iter().map(|p| p.mutated).collect();
        (mutated, f.throws)
    };
    assert_eq!(facts("f"), (vec![true], true));
    assert_eq!(facts("g"), (vec![false, true], true));
    assert_eq!(facts("each"), (vec![true], true));
    assert_eq!(facts("loop"), (vec![true], true));
    assert_eq!(facts("none"), (vec![false], false));

    // `({ next } = id)` is one too.
    let program = read_main(&format!(
        "{id}const id = new Id();\nlet next = 0;\n({{ next }} = id);\nconsole.log(next);\n"
    ));
    let mutated = constants(&program).into_iter().find(|c| c.0 == "id");
    assert_eq!(mutated.map(|c| c.2), Some(true));

    // Below a spread the checker cannot say what a name reads.
    let program = read_main(
        "let length = 0;\nlet first = \"\";\nconst xs = [\"a\", \"b\"];\n[...{ length }] = xs;\n[...[first]] = xs;\n[first, ...{ length: length }] = xs;\nconsole.log(length, first);\n",
    );
    let mutated = constants(&program).into_iter().map(|c| (c.0, c.2));
    assert_eq!(
        mutated.collect::<Vec<_>>(),
        [("length", true), ("first", true), ("xs", false)].map(|(n, m)| (n.to_string(), m))
    );

    let clock = "class Clock {
  get hour() { return new Date().getHours(); }
  get two() { return 2; }
}
const clock = new Clock();
let hour = 0;
";
    let local = "local time outside the v1 range";
    let stops = [
        (2, format!("{local} (Date.getHours)")),
        (2, format!("{local} (new Date())")),
    ];
    for (more, runs) in [
        ("const { hour: h } = clock;\n", true),
        // The key is known, or may be the getter's name.
        ("const { [\"hour\"]: h } = clock;\n", true),
        ("const key = \"hour\";\nconst { [key]: h } = clock;\n", true),
        (
            "function read<K extends \"hour\">(c: Clock, k: K) { return c[k]; }\nread(clock, \"hour\");\n",
            true,
        ),
        (
            "function read(k: keyof Clock) { return clock[k]; }\nread(\"two\");\n",
            true,
        ),
        ("({ hour } = clock);\n", true),
        ("[{ hour: hour }] = [clock];\n", true),
        // Another getter, and code that does not run.
        (
            "const { [\"two\"]: h } = clock;\nconsole.log(clock[\"two\"]);\n",
            false,
        ),
        ("({ two: hour } = clock);\n", false),
        (
            "export function read(k: keyof Clock) { return clock[k]; }\n",
            false,
        ),
    ] {
        let program = read_main(&format!("{clock}{more}"));
        let want: &[(u32, String)] = if runs { &stops } else { &[] };
        let want: Vec<(u32, &str)> = want.iter().map(|(l, c)| (*l, c.as_str())).collect();
        assert_eq!(listed(&program), want, "{more}");
        assert_eq!(
            program.notes.is_empty(),
            runs,
            "{more}: {:?}",
            program.notes
        );
    }
}

/// Issue #156: `const same = table.add(1)` is `table` when the method
/// returns `this`, and `Table.all` one object whatever its other name.
#[test]
fn second_names_from_methods_that_return_this_and_static_fields_are_refused() {
    let table = "class Table {
  static all = { n: 0 };
  rows: number[] = [];
  add(n: number): this { this.rows.push(n); return this; }
  copy(): Table { return new Table().add(this.rows.length); }
}
const table = new Table();
";
    for (more, refused) in [
        // `same.rows.length` is 2.
        (
            "const same = table.add(1);\ntable.add(2);\nconsole.log(same.rows.length, table.rows.length);\n",
            vec![8],
        ),
        (
            "const all = Table.all;\nall.n = 4;\nconsole.log(Table.all.n);\n",
            vec![8],
        ),
        // The first name is not used again.
        (
            "const same = table.add(1).add(2);\nsame.add(3);\nconsole.log(same.rows.length);\n",
            vec![],
        ),
        // Another table.
        (
            "const other = table.copy();\ntable.add(2);\nconsole.log(other.rows.length, table.rows.length);\n",
            vec![],
        ),
        // Nothing changes it.
        (
            "const same = table;\nconsole.log(same.rows.length, table.rows.length);\n",
            vec![],
        ),
    ] {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("main.ts"), format!("{table}{more}")).unwrap();
        let program = extract_ts(dir.path()).unwrap_or_else(|e| panic!("{e:?}"));
        let lines: Vec<u32> = program.unsupported.iter().map(|u| u.line).collect();
        assert_eq!(lines, refused, "{more}{:?}", program.unsupported);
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

/// Issue #281: for a call of an overloaded function the checker gives one of
/// its signatures. What its body does counted for no caller.
#[test]
fn a_call_of_an_overloaded_function_reads_its_body() {
    let program = read_main(
        "function pick(x: string): number;
function pick(x: number): number;
function pick(x: any): number { if (!x) throw new Error(\"empty\"); return Number(x); }
function use(x: string): number { return pick(x); }
function safe(x: string): number { try { return pick(x); } catch { return 0; } }
function add(xs: number[], x: number): void;
function add(xs: number[]): void;
function add(xs: number[]): void { xs.push(1); }
function fill(xs: number[]): void { add(xs, 1); }
class Tally {
  n = 0;
  constructor(n: number);
  constructor(n: string);
  constructor(n: any) { if (n === \"\") throw new Error(\"empty\"); this.n = Number(n); }
  add(x: number): void;
  add(x: string): void;
  add(x: any): void { this.n += Number(x); }
  static of(n: number): Tally;
  static of(n: string): Tally;
  static of(n: any): Tally { return new Tally(n); }
  twice(x: number): void { this.add(x); this.add(x); }
}
function make(n: string): Tally { return Tally.of(n); }
function bump(t: Tally): void { t.add(1); }
// No body to read.
interface Shape { area(): number; area(scale: number): number }
declare function given(x: number): number;
declare function given(x: string): number;
function other(s: Shape): number { return s.area(2) + given(1); }
const all: number[] = [];
fill(all);
const tally = make(\"1\");
bump(tally);
tally.twice(2);
console.log(use(\"1\"), safe(\"\"), all.length, tally.n);
",
    );
    let throws = |name: &str| function_of(&program, name).throws;
    assert!(throws("pick") && throws("use") && throws("make"));
    assert!(!throws("safe") && !throws("fill") && !throws("bump") && !throws("other"));
    let changes = |name: &str| function_of(&program, name).params[0].mutated;
    assert!(changes("add") && changes("fill") && changes("bump"));
    assert!(!changes("use") && !changes("make") && !changes("other"));
    let class = program.modules[0].items.iter().find_map(|item| match item {
        Item::Class(c) => Some(c),
        _ => None,
    });
    let methods: Vec<(&str, bool, bool)> = class
        .unwrap()
        .methods
        .iter()
        .map(|m| (m.function.name.as_str(), m.function.throws, m.mutates_this))
        .collect();
    assert_eq!(
        methods,
        [
            ("add", false, true),
            ("of", true, false),
            ("twice", false, true)
        ]
    );
    let changed: Vec<(String, bool)> = constants(&program)
        .into_iter()
        .map(|(name, _, mutated, _)| (name, mutated))
        .collect();
    assert_eq!(
        changed,
        [("all".to_string(), true), ("tally".to_string(), true)]
    );
}

/// Issue #281: local time in an overloaded function stopped nothing, as if
/// nothing called it. By its name, too, and through an import.
#[test]
fn local_time_in_an_overloaded_function_is_found_where_it_runs() {
    let day = "export function day(x: number): number;
export function day(x: string): number;
export function day(x: any): number { return new Date(2020, 1, Number(x)).getDay(); }
";
    let why = [
        "local time outside the v1 range (Date.getDay)",
        "local time outside the v1 range (new Date(year, month, ...))",
    ];
    for (main, runs) in [
        (
            "import { day } from \"./day.ts\";\nconsole.log(day(1));\n",
            true,
        ),
        (
            "import { day as d } from \"./day.ts\";\nfunction all() { return [1].map(d); }\nconsole.log(all());\n",
            true,
        ),
        (
            "import * as lib from \"./day.ts\";\nconsole.log(lib.day(\"1\"));\n",
            true,
        ),
        (
            "import { day } from \"./day.ts\";\nexport function unused() { return day(1); }\nconsole.log(1);\n",
            false,
        ),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("src");
        fs::create_dir(&src).unwrap();
        fs::write(src.join("day.ts"), day).unwrap();
        fs::write(src.join("main.ts"), main).unwrap();
        let program = extract_ts(&src).unwrap_or_else(|e| panic!("{e:?}"));
        let mut listed: Vec<(u32, &str)> = program
            .unsupported
            .iter()
            .map(|u| (u.line, u.construct.as_str()))
            .filter(|(_, construct)| *construct != "overload signature")
            .collect();
        listed.sort();
        let expected: Vec<(u32, &str)> = why.map(|why| (3, why)).to_vec();
        assert_eq!(listed, if runs { expected } else { vec![] }, "{main}");
        assert_eq!(program.notes.len(), if runs { 0 } else { 2 }, "{main}");
    }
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

fn interface<'a>(program: &'a rustport::ir::Program, name: &str) -> &'a rustport::ir::Interface {
    match program.item("main.ts", name) {
        Some(Item::Interface(i)) => i,
        other => panic!("{name} is not an interface: {other:?}"),
    }
}

fn class<'a>(program: &'a rustport::ir::Program, name: &str) -> &'a rustport::ir::Class {
    match program.item("main.ts", name) {
        Some(Item::Class(c)) => c,
        other => panic!("{name} is not a class: {other:?}"),
    }
}

/// Issue #157: `constructor(public id: number)` declares a field, before
/// the class's own, with what its modifiers and `?` say. Classes with one
/// came out without it.
#[test]
fn parameter_properties_are_fields_before_the_others() {
    let program = read_main(
        "export class Item {
  count = 1;
  constructor(public readonly id: number, protected label = \"none\", private note?: string, plain = 0, readonly tags: string[] = []) {
    id = plain;
  }
}
export class Failure extends Error {
  constructor(public code: number, message: string) { super(message); }
}
export class Plain { count = 1; constructor(id: number) { this.count = id; } }
",
    );
    assert!(program.unsupported.is_empty(), "{:?}", program.unsupported);
    let fields = |name: &str| -> Vec<(String, bool, bool, bool, Option<String>)> {
        let fields = class(&program, name).fields.iter();
        fields
            .map(|f| {
                (
                    f.name.clone(),
                    f.optional,
                    f.readonly,
                    f.private,
                    f.initializer.clone(),
                )
            })
            .collect()
    };
    let field = |name: &str, optional, readonly, private| {
        (name.to_string(), optional, readonly, private, None)
    };
    assert_eq!(
        fields("Item"),
        [
            field("id", false, true, false),
            field("label", false, false, false),
            field("note", true, false, true),
            field("tags", false, true, false),
            ("count".into(), false, false, false, Some("1".into())),
        ]
    );
    let note = &class(&program, "Item").fields[2];
    assert_eq!(note.ty, Type::String, "without the `undefined` of `?`");
    assert_eq!(fields("Failure"), [field("code", false, false, false)]);
    assert_eq!(fields("Plain").len(), 1, "a plain parameter is no field");
    let ctor = class(&program, "Item").constructor.as_ref().unwrap();
    let params: Vec<&str> = ctor.params.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(params, ["id", "label", "note", "plain", "tags"]);
}

const SINKS: &str = "interface Sink { name: string; lines: string[]; write(line: string): void; size: () => number }
class Memory implements Sink {
  lines: string[] = [];
  constructor(public name: string) {}
  write(line: string): void { this.lines.push(line); }
  size(): number { return this.lines.length; }
}
class Strict {
  name = \"strict\";
  lines: string[] = [];
  write(line: string): void { if (line === \"\") throw new Error(\"empty\"); }
  size(): number { return 0; }
}
";

/// Issue #157: an interface the program gives objects of its classes for
/// has them listed, whether they say `implements` or not, and its
/// functions are methods, which do what those of the classes do.
#[test]
fn interfaces_know_the_classes_whose_objects_they_stand_for() {
    let program = read_main(&format!(
        "{SINKS}
class Logger {{
  constructor(private sink: Sink) {{}}
  log(text: string): void {{ this.sink.write(text); }}
  size(): number {{ return this.sink.size(); }}
}}
function fill(sink: Sink): void {{ sink.write(\"x\"); }}
function lines(sink: Sink | null): number {{ return sink ? sink.lines.length : 0; }}
function pass(sink: Sink): number {{ return lines(sink); }}
function keep(sink: Sink): Logger {{ return new Logger(sink); }}
function later(sink: Sink): () => void {{ return () => sink.write(\"y\"); }}
const strict = new Strict();
fill(strict);
const shared: Sink = new Memory(\"m\");
const logger = keep(shared);
const n = 1;
later(shared)();
logger.log(\"a\");
console.log(logger.size(), pass(strict), n);
"
    ));
    assert!(program.unsupported.is_empty(), "{:?}", program.unsupported);
    let sink = interface(&program, "Sink");
    let objects = sink.objects.as_ref().expect("objects of classes");
    let classes: Vec<&str> = objects.classes.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(classes, ["Strict", "Memory"], "in the order they are given");
    assert_eq!((&objects.changed, &objects.refused), (&vec![], &None));
    let fields: Vec<&str> = sink.fields.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(fields, ["name", "lines"]);
    let methods: Vec<(&str, bool, bool)> = (sink.methods.iter())
        .map(|m| (m.function.name.as_str(), m.mutates_this, m.function.throws))
        .collect();
    assert_eq!(
        methods,
        [("write", true, true), ("size", false, false)],
        "Memory's write changes it, and Strict's throws"
    );
    // What calls one does as much.
    let param = |name: &str| {
        let f = function_of(&program, name);
        (f.throws, f.params[0].mutated, f.params[0].kept)
    };
    assert_eq!(param("fill"), (true, true, false));
    assert_eq!(param("lines"), (false, false, false));
    assert_eq!(param("pass"), (false, false, false));
    assert_eq!(param("keep"), (false, false, true));
    assert!(param("later").2, "a function that is given back uses it");
    let log = &class(&program, "Logger").methods[0];
    assert!(log.function.throws && log.mutates_this);
    let ctor = class(&program, "Logger").constructor.as_ref().unwrap();
    assert!(ctor.params[0].kept);
    // A second reading of these has to give the same object.
    let in_order: Vec<String> = (constants(&program).into_iter())
        .filter(|(.., in_order)| *in_order)
        .map(|(name, ..)| name)
        .collect();
    assert_eq!(in_order, ["shared", "logger"]);
}

/// Issue #157: `&mut dyn Sink` borrows the object for the whole call. A
/// function that runs other code of the program, which may reach the same
/// object, takes an `Rc` instead; where one of its calls has no more than a
/// borrow to give, the place that gives it a shared object is told.
#[test]
fn a_function_that_runs_other_code_takes_an_object_of_its_own() {
    let program = |body: &str, more: &str| {
        read_main(&format!(
            "{SINKS}
class Logger {{
  constructor(private sink: Sink) {{}}
  get size(): number {{ return this.sink.size(); }}
  log(): void {{ this.sink.write(\"\"); }}
}}
function other(): number {{ return 1; }}
function pass(sink: Sink): void {{ sink.write(\"\"); }}
function deep(sink: Sink): void {{ sink.write(String(other())); }}
function use(sink: Sink, logger: Logger, items: string[]): void {{ {body} }}
const shared: Sink = new Memory(\"m\");
const logger = new Logger(shared);
const strict = new Strict();
{more}
use(shared, logger, []);
console.log(strict.size());
"
        ))
    };
    let line = SINKS.lines().count() + 15;
    for (body, alone) in [
        (
            "sink.write(\"a\"); for (const i of items) sink.write(i.trim());",
            true,
        ),
        (
            "console.log(sink.lines.length, items.map((i) => i + \"b\"), Math.max(1));",
            true,
        ),
        ("sink.lines.push(...items); pass(sink);", true),
        ("logger.log();", false),
        ("console.log(logger.size);", false),
        ("console.log(items.map(other));", false),
        ("const f: any = other; f();", false),
        ("console.log(new Logger(shared) === logger);", false),
        ("console.log(`${logger}`);", false),
        ("deep(sink);", false),
    ] {
        let facts = |more: &str| {
            let program = program(body, more);
            let objects = interface(&program, "Sink").objects.clone().unwrap();
            assert_eq!(objects.refused, None, "{body}");
            (function_of(&program, "use").params[0].kept, objects.lent)
        };
        assert_eq!(facts(""), (!alone, None), "{body}");
        let place = (!alone).then(|| format!("main.ts:{line}"));
        assert_eq!(facts("use(strict, logger, []);"), (false, place), "{body}");
    }
}

/// Issue #157: what is done with the property of an object known by an
/// interface decides whether the trait gives it to change.
#[test]
fn properties_changed_through_an_interface_are_listed() {
    for (code, changed) in [
        (
            "console.log(s.lines.length, s.name, s.lines[0], s.lines.join());",
            vec![],
        ),
        ("s.lines.push(\"a\");", vec!["lines"]),
        ("s.lines[0] = \"a\";", vec!["lines"]),
        ("s.name += \"a\";", vec!["name"]),
        ("s.lines = []; delete s.lines[0];", vec!["lines"]),
        ("const l = s.lines; l.push(\"a\");", vec!["lines"]),
        (
            "const { lines, name } = s; lines.push(name);",
            vec!["lines"],
        ),
        (
            "s.lines.forEach((l, i, all) => all.push(l));",
            vec!["lines"],
        ),
        ("[s.name] = [\"a\"];", vec!["name"]),
    ] {
        let text = format!("{SINKS}const s: Sink = new Memory(\"m\");\n{code}\n");
        let program = read_main(&text);
        let objects = interface(&program, "Sink").objects.clone().expect(code);
        assert_eq!(objects.refused, None, "{code}");
        assert_eq!(objects.changed, changed, "{code}");
    }
}

/// Issue #157: an object in an `Rc` has one more name for each clone, and
/// one behind a name of its class is another object. What would need both,
/// or more than a trait can do, is refused with the place, never copied.
#[test]
fn objects_a_trait_cannot_stand_for_are_refused() {
    const AGAIN: &str = "an object used again after it is handed over";
    const HELD: &str = "an object something else holds";
    const OTHER: &str = "a value of another type";
    const USE: &str = "used other than through its members";
    let logger = "class Logger { constructor(private sink: Sink) {} log(): void { this.sink.write(\"\"); } }\nfunction lend(s: Sink): void { s.write(\"x\"); }\n";
    let from = SINKS.lines().count() + 2;
    for (code, why) in [
        // Handed over once, as the last thing done with the name.
        (
            "function f() { const m = new Memory(\"m\"); m.write(\"a\"); if (m.size() > 0) m.name = \"b\"; return new Logger(m); }\nf();",
            None,
        ),
        (
            "function make(n: string) { return n ? new Memory(n) : new Memory(\"-\"); }\nnew Logger(make(\"a\"));",
            None,
        ),
        ("const m = new Memory(\"m\");\nnew Logger(m);", None),
        // Lent as often as the program likes.
        (
            "const m = new Memory(\"m\");\nlend(m); lend(m);\nconsole.log(m.lines);",
            None,
        ),
        (
            "const list: Sink[] = [new Memory(\"a\"), new Strict()];\nlist.push(new Strict());\nfor (const s of list) s.write(\"a\");\nconsole.log(list.filter((s) => s.size() > 0).length, list[0] === list[1]);",
            None,
        ),
        (
            "let list: Sink[] | string | null = null;\nlist = \"none\";\nlist = [new Memory(\"a\")];\nconsole.log(list.length);",
            None,
        ),
        (
            "const m = new Memory(\"m\");\nnew Logger(m);\nconsole.log(m.lines);",
            Some((2, AGAIN)),
        ),
        (
            "const m = new Memory(\"m\");\nfor (let i = 0; i < 2; i++) new Logger(m);",
            Some((2, AGAIN)),
        ),
        (
            "const m = new Memory(\"m\");\nfunction f() { new Logger(m); }\nf();",
            Some((2, AGAIN)),
        ),
        (
            "const m = new Memory(\"m\");\nconst l = m.lines;\nnew Logger(m);\nl.push(\"a\");",
            Some((3, AGAIN)),
        ),
        (
            "const m = new Memory(\"m\");\nconst all = [m];\nnew Logger(m);\nall.pop();",
            Some((3, AGAIN)),
        ),
        (
            "let m = new Memory(\"m\");\nm = new Memory(\"n\");\nnew Logger(m);",
            Some((3, AGAIN)),
        ),
        (
            "function f(m: Memory) { return new Logger(m); }\nf(new Memory(\"m\"));",
            Some((1, HELD)),
        ),
        (
            "class Box { m = new Memory(\"m\"); l(): Logger { return new Logger(this.m); } }\nnew Box().l();",
            Some((1, HELD)),
        ),
        (
            "const all = [new Memory(\"m\")];\nfunction first() { return all[0]; }\nnew Logger(first());",
            Some((3, HELD)),
        ),
        // More than one kind of value.
        (
            "new Logger(new Memory(\"m\"));\nconst s: Sink = { name: \"\", lines: [], write() {}, size: () => 0 };\nlend(s);",
            Some((2, "an object literal of the same interface")),
        ),
        (
            "new Logger(new Memory(\"m\"));\nconst all = [new Memory(\"n\")];\nconst sinks: Sink[] = all;\nsinks.pop();",
            Some((3, OTHER)),
        ),
        (
            "const all = [new Memory(\"n\"), new Strict()];\nfunction last(sinks: Sink[]) { return sinks[1].size(); }\nlast(all);",
            Some((3, OTHER)),
        ),
        (
            "new Logger(new Memory(\"m\"));\nlend(JSON.parse(\"{}\"));",
            Some((2, OTHER)),
        ),
        (
            "const s: Sink = new Memory(\"m\");\nObject.assign(s, { name: \"b\" });",
            Some((2, USE)),
        ),
        (
            "class Page { id = 7; name = \"\"; lines: string[] = []; write(l: string): void {} size() { return 0; } }\nconst s: Sink = new Page();\nfunction isPage(sink: Sink): sink is Page { return sink.name === \"\"; }\nif (isPage(s)) console.log(s.id);",
            Some((4, USE)),
        ),
        (
            "const sink = new Memory(\"m\");\nconst deps: { sink: Sink } = { sink };\ndeps.sink.write(\"a\");",
            None,
        ),
        (
            "const sink = new Memory(\"m\");\nconst deps: { sink: Sink } = { sink };\ndeps.sink.write(sink.name);",
            Some((2, AGAIN)),
        ),
        (
            "const s: Sink = new Memory(\"m\");\nconsole.log(s);",
            Some((2, USE)),
        ),
        (
            "const s: Sink = new Memory(\"m\");\nconsole.log(s instanceof Memory);",
            Some((2, USE)),
        ),
        (
            "const s: Sink = new Memory(\"m\");\nconst write = s.write;\nwrite(\"a\");",
            Some((2, USE)),
        ),
        (
            "const s: Sink = new Memory(\"m\");\nconst copy = { ...s };\ncopy.name = \"\";",
            Some((2, USE)),
        ),
        (
            "const s: Sink = new Memory(\"m\");\nconst named: { name: string } = s;\nnamed.name = \"\";",
            Some((2, USE)),
        ),
        // In a type the library writes, and in `this`: no other type.
        (
            "const all: Record<string, Sink> = { a: new Memory(\"a\") };\nfor (const [k, s] of Object.entries(all)) s.write(k);\nfor (const s of Object.values(all)) s.write(\"\");",
            None,
        ),
        (
            "class Machine { constructor(public sink: Sink) {} run(): void { press(this); } }\nfunction press(m: Machine): void { m.sink.write(\"a\"); }\nnew Machine(new Memory(\"m\")).run();",
            None,
        ),
        (
            "new Logger(new Memory(\"m\"));\nconst all = { a: new Memory(\"a\") };\nconst sinks: Record<string, Sink> = all;\ndelete sinks.a;",
            Some((3, OTHER)),
        ),
        // All of an object is read, private fields too.
        (
            "const all: Sink[] = [new Memory(\"m\")];\nconsole.log(JSON.stringify(all));",
            Some((2, USE)),
        ),
        (
            "const all: Sink[] = [new Memory(\"m\")];\nconsole.log(all);",
            Some((2, USE)),
        ),
        (
            "const all: Sink[] = [new Memory(\"m\")];\nconsole.log({ all });",
            Some((2, USE)),
        ),
        (
            "const all: Sink[] = [new Memory(\"m\")];\nconsole.log(...all);",
            Some((2, USE)),
        ),
        (
            "const all: Sink[] = [new Memory(\"m\")];\nconst copy = structuredClone(all); copy.pop();",
            Some((2, USE)),
        ),
        (
            "const all: Sink[] = [new Memory(\"m\")];\nconst any: any = all; any.pop();",
            Some((2, USE)),
        ),
        (
            "const l = new Logger(new Memory(\"m\"));\nconsole.log(l);",
            Some((2, USE)),
        ),
        (
            "const all: Sink[] = [new Memory(\"m\")];\nconsole.log(all.length, Array.isArray(all), all.map((s) => s.name));",
            None,
        ),
        (
            "class Report { constructor(private sink: Sink) {} toJSON() { return { n: this.sink.size() }; } }\nconsole.log(JSON.stringify(new Report(new Memory(\"m\"))));",
            None,
        ),
        // Given on by a spread or to a callback.
        (
            "const all = [new Memory(\"a\")];\nconst sinks: Sink[] = [...all, new Strict()]; sinks.pop();",
            Some((2, OTHER)),
        ),
        (
            "const all = [new Memory(\"a\")];\nall.forEach(lend);",
            Some((2, OTHER)),
        ),
        (
            "const all = [new Memory(\"a\")];\nconsole.log(all.map((s: Sink) => s.size()).length);",
            Some((2, OTHER)),
        ),
        (
            "const all = [new Memory(\"a\")];\nclass Group { constructor(...sinks: Sink[]) { sinks.pop(); } }\nnew Group(...all, new Strict());",
            Some((3, OTHER)),
        ),
        (
            "const all: Sink[] = [new Memory(\"m\")];\nall.forEach(console.log);",
            Some((2, USE)),
        ),
        (
            "const all: Sink[] = [new Memory(\"m\")];\nall.map((s: { name: string }) => s.name).join();",
            Some((2, USE)),
        ),
        (
            "const all: Sink[] = [new Memory(\"m\")];\nconst more: Sink[] = [...all, ...new Set<Sink>([new Strict()])];\nmore.forEach(lend);\nconst same = <T>(x: T): T => x;\nconsole.log(more.map(same).map((s: Sink) => s.size()).reduce((a, b) => Math.max(a, b), 0));",
            None,
        ),
        // `T | undefined` takes any object, and gives the same one on.
        (
            "const all: Sink[] = [new Memory(\"m\")];\nconst some = [all[0], undefined].filter(Boolean) as Sink[];\nsome.forEach(lend);",
            None,
        ),
        (
            "const all: Sink[] = [new Memory(\"m\")];\nfunction present<T>(x: T | null | undefined): x is T { return x != null; }\nall.map((s) => (s.size() > 0 ? s : undefined)).filter(present).forEach(lend);",
            None,
        ),
        // Classes and interfaces no trait is written for.
        (
            "class Arrow { name = \"\"; lines: string[] = []; write = (l: string): void => { this.lines.push(l); }; size() { return 0; } }\nnew Logger(new Arrow());",
            Some((2, "write() that is no method of Arrow")),
        ),
        (
            "class Box<T> { name = \"\"; lines: string[] = []; v?: T; write(l: string): void {} size() { return 0; } }\nnew Logger(new Box<number>());",
            Some((2, "a class with type parameters")),
        ),
        (
            "interface Bag<T> { all(): T[] }\nclass Ints implements Bag<number> { all() { return [1]; } }\nconst b: Bag<number> = new Ints();\nb.all();",
            Some((1, "an interface with type parameters")),
        ),
        (
            "interface Bag { move(): Bag }\nclass Ints implements Bag { n = 0; move(): Bag { this.n += 1; return this; } }\nconst b: Bag = new Ints();\nb.move().move();",
            Some((2, HELD)),
        ),
        (
            "interface Bag { all?(): number[] }\nclass Ints implements Bag { all() { return [1]; } }\nconst b: Bag = new Ints();\nb.all?.();",
            Some((1, "a method that may be missing")),
        ),
        (
            "interface Bag extends Iterator<string> {}\nclass Ints { next(): IteratorResult<string> { return { done: true, value: \"\" }; } }\nconst b: Bag = new Ints();\nb.next();",
            Some((1, "a method that may be missing")),
        ),
    ] {
        let text = format!("{SINKS}{logger}{code}\n");
        let program = read_main(&text);
        let name = if code.starts_with("interface Bag") {
            "Bag"
        } else {
            "Sink"
        };
        let i = interface(&program, name);
        let refused = i
            .objects
            .as_ref()
            .unwrap_or_else(|| panic!("no objects: {code}"))
            .refused
            .clone();
        let expected = why.map(|(line, why)| (from + line, why));
        assert_eq!(
            refused,
            expected.map(|(line, why)| format!("{why}, main.ts:{line}")),
            "{code}"
        );
        assert_eq!(i.methods.is_empty(), why.is_some(), "{code}");
        let construct = expected.map(|(line, why)| {
            (
                line as u32,
                format!("object of a class as the interface {name}: {why}"),
            )
        });
        let listed = program
            .unsupported
            .iter()
            .map(|u| (u.line, u.construct.clone()));
        let listed: Vec<_> = listed.filter(|(_, c)| c.starts_with("object of")).collect();
        assert_eq!(listed, Vec::from_iter(construct), "{code}");
    }
}

/// Issue #157: an object that one part of the program knows by one
/// interface and another by a second would need both traits.
#[test]
fn an_object_by_two_interfaces_refuses_both() {
    let program = read_main(&format!(
        "{SINKS}interface Numbered extends Sink {{ id: number }}
class Page implements Numbered {{ id = 1; name = \"\"; lines: string[] = []; write(line: string): void {{}} size() {{ return 0; }} }}
function lend(sink: Sink): void {{ sink.write(\"x\"); }}
const page: Numbered = new Page();
lend(page);
"
    ));
    let line = SINKS.lines().count() + 5;
    let refused = |name: &str| {
        let objects = interface(&program, name).objects.clone().expect(name);
        assert_eq!(objects.classes[0].name, "Page", "{name}");
        objects.refused.expect(name)
    };
    assert_eq!(
        refused("Numbered"),
        format!("used other than through its members, main.ts:{line}")
    );
    assert_eq!(
        refused("Sink"),
        format!("a value of another type, main.ts:{line}")
    );
}

/// Issue #157 with the review of PR #249: an object by its interface is an
/// `Rc`, the same one for whoever gets it, so a change of what a function
/// gives is lost only where that is a part of the object.
#[test]
fn only_parts_of_objects_by_an_interface_are_copies() {
    const LOST: &str = "returned top-level value or field that the caller changes";
    let before = "interface Sink { lines: string[]; write(line: string): void; rows(): string[]; fresh(): string[] }
class Memory implements Sink { lines: string[] = []; private kept: string[] = []; write(line: string): void { this.lines.push(line); } rows(): string[] { return this.kept; } fresh(): string[] { return [...this.kept]; } }
class Hub { private sinks: Sink[] = [new Memory()]; all(): Sink[] { return this.sinks; } first(): Sink { return this.sinks[0]!; } }
const shared: Sink = new Memory();
const hub = new Hub();
function getShared(): Sink { return shared; }
function lines(): string[] { return getShared().lines; }
function getHub(): Hub { return hub; }
function end(sink: Sink): void { sink.write(\"end\"); }
";
    let none = || (vec![], vec![]);
    for (more, (want, changes)) in [
        // The object itself, by its functions, its properties and names.
        (
            "getShared().write(\"a\");\ngetShared().lines.push(\"b\");\n",
            none(),
        ),
        (
            "hub.first().write(\"a\");\ngetHub().first().write(\"b\");\nend(hub.first());\n",
            none(),
        ),
        (
            "for (const s of hub.all()) s.write(\"a\");\nhub.all()[0]!.lines.push(\"b\");\nhub.all().forEach(end);\n",
            none(),
        ),
        (
            "function main() { const s = getShared(); s.write(\"a\"); s.lines.push(\"b\"); }\nmain();\n",
            none(),
        ),
        (
            "const again = getShared();\nagain.write(\"a\");\nconsole.log(shared.lines.length);\n",
            none(),
        ),
        // Only read, or made anew.
        (
            "console.log(lines().length, getShared().rows().length);\ngetShared().fresh().push(\"a\");\n",
            none(),
        ),
        // The array of the objects, and a part of one.
        (
            "hub.all().push(new Memory());\n",
            (vec![(3, LOST)], vec![(10, "all", vec![], true, false)]),
        ),
        (
            "lines().push(\"a\");\n",
            (
                vec![(7, LOST)],
                vec![(10, "lines", vec!["shared"], false, false)],
            ),
        ),
        (
            "getShared().rows().push(\"a\");\n",
            (vec![(1, LOST)], vec![(10, "rows", vec![], true, true)]),
        ),
    ] {
        let program = read_main(&format!("{before}{more}"));
        let sinks = interface(&program, "Sink").objects.as_ref().expect(more);
        assert_eq!(sinks.refused, None, "{more}");
        assert_eq!(listed(&program), want, "{more}");
        let found = program.copy_changes.iter().map(|c| {
            let values = c.values.iter().map(|v| v.name.as_str()).collect();
            (c.line, c.from.as_str(), values, c.of_object, c.by_interface)
        });
        assert_eq!(Vec::from_iter(found), changes, "{more}");
    }
    // Beside another type, which is a copy.
    let either = "interface Sink { kind: \"sink\"; write(line: string): void }
interface Row { kind: \"row\"; n: number }
class Memory implements Sink { kind: \"sink\" = \"sink\"; lines: string[] = []; write(line: string): void { this.lines.push(line); } }
const row: Row = { kind: \"row\", n: 1 };
const sink: Sink = new Memory();
function pick(a: boolean): Sink | Row { return a ? sink : row; }
";
    let program = read_main(&format!(
        "{either}function main(): void {{
  const got = pick(false);
  if (got.kind === \"row\") got.n = 5;
  console.log(row.n);
}}
main();
"
    ));
    let sinks = interface(&program, "Sink").objects.as_ref().unwrap();
    assert_eq!(sinks.refused, None);
    assert_eq!(listed(&program), [(6, LOST)]);
    let found: Vec<_> = (program.copy_changes.iter())
        .map(|c| (c.line, c.from.as_str(), c.by_interface))
        .collect();
    assert_eq!(found, [(9, "pick", false)]);
    let program = read_main(&format!(
        "{either}const got = pick(false);
if (got.kind === \"row\") got.n = 5;
console.log(row.n);
"
    ));
    const SECOND: &str = "second top-level name for an object that changes";
    let lines = listed(&program);
    assert!(lines.contains(&(7, SECOND)), "{lines:?}");
    // What the prompt says: a trait shows no field to change.
    let program = read_main(&format!(
        "{before}function main(): void {{\n  getShared().write(\"a\");\n  getShared().rows().push(\"b\");\n}}\nmain();\n"
    ));
    let skeleton = rustport::skeleton::generate(&program, "app");
    let told: Vec<_> = (skeleton.slots.iter())
        .filter(|s| !s.hints.is_empty())
        .map(|s| (s.id.as_str(), s.hints.join(" ")))
        .collect();
    assert_eq!(
        told,
        [(
            "main_ts::main",
            "`rows` gives a copy here (line 12); in the original the change stays in the object `rows` is asked of, as long as the value is still in there. Change it in its place (a method of that object's trait that takes the changed value), not in what `rows` gives.".to_string()
        )]
    );
}

/// Issue #157: where only one of two classes gives a part of its object, the
/// prompt cannot say that a change stays there.
#[test]
fn a_copy_that_only_one_class_gives_is_listed_without_a_hint() {
    let program = read_main(
        "interface Rows { rows(): string[] }
class Kept implements Rows { private kept: string[] = []; rows(): string[] { return this.kept; } }
class Fresh implements Rows { rows(): string[] { return []; } }
const all: Rows[] = [new Kept(), new Fresh()];
for (const one of all) one.rows().push(\"a\");
",
    );
    let lost = "returned top-level value or field that the caller changes";
    assert_eq!(listed(&program), [(1, lost)]);
    assert_eq!(program.copy_changes, []);
}

/// Review of PR #273: a constant that holds objects by their interface is
/// computed once, also where the library writes its type. Each reading would
/// make new objects otherwise, and what was done to them would be lost.
#[test]
fn constants_with_objects_in_a_library_type_are_computed_once() {
    for (table, in_order) in [
        (
            "table: Record<string, Sink> = { a: new Memory(\"a\") }",
            true,
        ),
        (
            "table: Partial<Record<\"a\" | \"b\", Sink>> = { a: new Memory(\"a\") }",
            true,
        ),
        (
            "table: Readonly<{ a: Sink }> = { a: new Memory(\"a\") }",
            true,
        ),
        (
            "table: Record<string, Sink[]> = { a: [new Memory(\"a\")] }",
            true,
        ),
        (
            "table: { [name: string]: Sink } = { a: new Memory(\"a\") }",
            true,
        ),
        ("table: Record<string, number> = { a: 1 }", false),
    ] {
        let program = read_main(&format!(
            "{SINKS}const {table};\nfunction pick() {{ return table[\"a\"]; }}\nconsole.log(pick() === undefined);\n"
        ));
        let found = constants(&program).into_iter().find(|c| c.0 == "table");
        assert_eq!(found.expect(table).3, in_order, "{table}");
    }
}

/// Review of PR #273: a generic type that names itself with other arguments
/// has no end when it is written out, with and without an interface that
/// stands for objects.
#[test]
fn types_that_name_themselves_with_other_arguments_have_an_end() {
    for (code, in_order) in [
        (
            "type Maybe<T> = { value: T | null; map: <U>(f: (v: T) => U) => Maybe<U> };
function wrap<T>(value: T | null): Maybe<T> {
  return { value, map: (f) => wrap(value === null ? null : f(value)) };
}
const first = wrap(\"3\");
console.log(first.map((s) => s.length).value);
",
            false,
        ),
        (
            "class Box<T> { constructor(readonly v: T) {} map = <U>(f: (v: T) => U): Box<U> => new Box(f(this.v)); }
const first = new Box(\"3\");
console.log(first.map((s) => s.length).v);
",
            false,
        ),
        (
            "interface Nest<T> { value: T; deeper?: Nest<Nest<T>> }
const first: Nest<number> = { value: 1 };
console.log(first.value);
",
            false,
        ),
        (
            "interface Nest<T> { value: T; deeper?: Nest<Nest<T>> }
const first: Nest<Sink> = { value: new Memory(\"m\") };
first.value.write(\"a\");
",
            true,
        ),
        // One declaration written out ten times beside each other.
        (
            "const one = <T>(v: T) => ({ v });
const first = [
  one(1), one(\"2\"), one([3]), one([\"4\"]), one([[5]]), one([[\"6\"]]), one(true), one([true]), one([[true]]),
  one<Sink>(new Memory(\"m\")),
] as const;
first[9].v.write(\"a\");
",
            true,
        ),
    ] {
        let program = read_main(&format!("{SINKS}{code}"));
        let found = constants(&program).into_iter().find(|c| c.0 == "first");
        assert_eq!(found.expect(code).3, in_order, "{code}");
    }
}

/// Review of PR #273: what a function gives is looked up once, however many
/// functions give it on and however many `return` each has.
#[test]
fn objects_that_many_functions_give_on_are_followed_once() {
    let mut code = SINKS.to_string();
    for i in 0..12 {
        let next = format!("return make{}(n);", i + 1);
        let all = (0..6).map(|k| format!("if (n === {k}) {next} "));
        let all: String = all.collect();
        code += &format!("function make{i}(n: number): Memory {{ {all}{next} }}\n");
    }
    code += "function make12(n: number): Memory { return new Memory(String(n)); }\nconst s: Sink = make0(1);\ns.write(\"a\");\n";
    let program = read_main(&code);
    let objects = interface(&program, "Sink").objects.clone().unwrap();
    assert_eq!(objects.refused, None);
    // One that gives what it gave itself.
    let text = code.replace(
        "return new Memory(String(n));",
        "return n > 9 ? make0(n) : new Memory(\"\");",
    );
    let program = read_main(&text);
    let objects = interface(&program, "Sink").objects.clone().unwrap();
    let line = SINKS.lines().count() + 14;
    let held = format!("an object something else holds, main.ts:{line}");
    assert_eq!(objects.refused, Some(held));
}

/// Review of PR #273: a callback that runs at once uses the object while the
/// function does, so a borrow is enough; any other keeps it.
#[test]
fn callbacks_that_run_at_once_borrow_their_object() {
    for (body, kept) in [
        ("return items.map((i) => sink.size() + i.length);", false),
        (
            "items.forEach((i) => { if (items.some((j) => j !== i)) sink.write(i); });",
            false,
        ),
        (
            "items.filter((i) => items.some((j) => sink.size() > j.length + i.length));",
            false,
        ),
        ("items.forEach(async (i) => sink.write(i));", true),
        ("return items.map((i) => () => sink.write(i));", true),
        ("const later = () => sink.size(); return later;", true),
    ] {
        let program = read_main(&format!(
            "{SINKS}function use(sink: Sink, items: string[]) {{ {body} }}
const strict = new Strict();
use(strict, []);
use(strict, []);
"
        ));
        let objects = interface(&program, "Sink").objects.clone().expect(body);
        let line = SINKS.lines().count() + 3;
        let refused = format!("an object used again after it is handed over, main.ts:{line}");
        assert_eq!(objects.refused, kept.then_some(refused), "{body}");
    }
}

/// Second security review of PR #273: a type that is not followed to its end
/// may hold an object. JavaScript computes every constant once, so to do the
/// same is safe where it holds none.
#[test]
fn constants_of_a_type_too_long_to_follow_are_computed_once() {
    // `z` is looked at last, after nine others of the same `Field`.
    let names = ["a", "b", "c", "d", "e", "f", "g", "h", "i"];
    let all = |each: &dyn Fn(&str) -> String| names.map(each).concat();
    for (ty, value, in_order) in [("Sink", "new Memory(\"z\")", true), ("number", "0", false)] {
        let program = read_main(&format!(
            "{SINKS}interface Model {{ {}z: {ty} }}
interface Field<K extends keyof Model> {{ value: Model[K] }}
const form: {{ z: Field<\"z\">; {}}} = {{ z: {{ value: {value} }}, {}}};
function last() {{ return form.z.value; }}
console.log(last() === last());
",
            all(&|n| format!("{n}: number; ")),
            all(&|n| format!("{n}: Field<\"{n}\">; ")),
            all(&|n| format!("{n}: {{ value: 1 }}, ")),
        ));
        let found = constants(&program).into_iter().find(|c| c.0 == "form");
        assert_eq!(found.expect(ty).3, in_order, "{ty}");
    }
}

/// Second security review of PR #273: the same two types inside a generic
/// type with many arguments are compared once. Compared for every argument
/// at every depth, these took all the memory there is.
#[test]
fn types_with_many_arguments_in_each_other_are_compared_once() {
    let params: Vec<String> = (0..10).map(|i| format!("T{i}")).collect();
    let mut code = format!("{SINKS}interface P<{}> {{ v: T0 }}\n", params.join(", "));
    for name in ["Memory", "Sink"] {
        let mut held = name.to_string();
        for i in 0..8 {
            code += &format!("type {name}{i} = P<{}>;\n", vec![held; 10].join(", "));
            held = format!("{name}{i}");
        }
    }
    code += "function use(p: Sink7): void {}\nuse({} as Memory7);\n";
    let program = read_main(&code);
    let objects = interface(&program, "Sink").objects.clone().unwrap();
    let line = code.lines().count();
    let other = format!("a value of another type, main.ts:{line}");
    assert_eq!(objects.refused, Some(other));
}

/// Issue #302: `call([1, 2])` calls a function of the program, and has no
/// other function before it as `isArray.call(..)` does. `call` ended the
/// frontend with a TypeError.
#[test]
fn functions_named_like_those_of_every_function_are_plain_functions() {
    for name in ["call", "apply", "bind"] {
        for (of, callee) in [
            (
                format!("function {name}(rows: number[]) {{ console.log(rows); }}"),
                name.to_string(),
            ),
            (
                format!("const own = {{ {name}: (rows: number[]) => console.log(rows) }};"),
                format!("own.{name}"),
            ),
        ] {
            let program = read_main(&format!(
                "{SINKS}{of}\nconst sink: Sink = new Memory(\"a\");\nsink.write(\"b\");\n{callee}([1, 2]);\n"
            ));
            let objects = interface(&program, "Sink").objects.clone();
            assert_eq!(objects.expect(&callee).refused, None, "{callee}");
        }
    }
    // What is given to the function before `call` is still looked at.
    let program = read_main(&format!(
        "{SINKS}const sink: Sink = new Memory(\"a\");\nconsole.log.call(console, [sink]);\n"
    ));
    let refused = interface(&program, "Sink").objects.clone().unwrap().refused;
    let line = SINKS.lines().count() + 2;
    assert_eq!(
        refused,
        Some(format!(
            "used other than through its members, main.ts:{line}"
        ))
    );
}

/// Issue #157: an interface with functions stays an object with functions
/// in it where no object of a class goes to it.
#[test]
fn interfaces_without_objects_of_classes_stay_as_they_are() {
    let program = read_main(
        "interface Op { name: string; run(n: number): number }
class Unused implements Op { name = \"\"; run(n: number): number { return n; } }
interface Point { x: number }
class Dot { x = 1; }
const ops: Op[] = [{ name: \"inc\", run: (n) => n + 1 }];
function use(op: Op, at: Point): number { return op.run(at.x); }
console.log(ops.map((op) => use(op, new Dot())));
",
    );
    for name in ["Op", "Point"] {
        let i = interface(&program, name);
        assert!(i.objects.is_none() && i.methods.is_empty(), "{i:?}");
    }
    let fields: Vec<&str> = (interface(&program, "Op").fields.iter())
        .map(|f| f.name.as_str())
        .collect();
    assert_eq!(fields, ["name", "run"]);
    assert!(!function_of(&program, "use").params[0].kept);
    let constructs: Vec<&str> = (program.unsupported.iter())
        .map(|u| u.construct.as_str())
        .collect();
    assert_eq!(constructs, ["interface member other than a property"]);
}
