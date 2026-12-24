//! The TypeScript frontend on small fixtures (`tests/fixtures/ts/<name>/src`):
//! the intermediate representation must equal the stored snapshot
//! (`ir.json` next to `src/`). `RUSTPORT_UPDATE_SNAPSHOTS=1` rewrites the
//! snapshots instead; review the diff before committing it.
//!
//! Needs `npm ci --prefix frontends/ts` (CI does it).

use std::fs;
use std::path::{Path, PathBuf};

use rustport::frontend::extract_ts;
use rustport::ir::{Item, Type};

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
/// places that do not agree, `k 2` a key that tells the members of a union
/// apart and the line that puts it in later.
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
            "spread_maybe",
            MADE,
            "",
            "declare const due: string | undefined; const t: Todo = { title, id: next, done: false, ...(due ? { due } : {}) }; console.log(t);",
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
    ];
    let dir = tempfile::tempdir().unwrap();
    let all = || {
        let cases = cases.iter().map(|case| (HEAD.trim_start(), case));
        cases.chain(own.iter().map(|case| ("", case)))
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
        let Some((a, b)) = note.split_once(' ') else {
            continue;
        };
        let why = if a.parse::<u32>().is_ok() {
            format!(
                "객체의 키 순서가 하나로 정해지지 않아({file}:{a}, {file}:{b}) 선언 순서로 둡니다"
            )
        } else {
            format!(
                "유니언을 가르는 필드를 맨 앞에 쓰지만 원본은 다른 자리에 넣습니다({a}, {file}:{b})"
            )
        };
        notes.push(format!(
            "{file}:1: Todo: {why}. JSON과 console.log에 나오는 키 순서가 원본과 다를 수 있습니다"
        ));
    }
    notes.sort();
    let mut got = program.notes.clone();
    got.sort();
    assert_eq!(got, notes);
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
