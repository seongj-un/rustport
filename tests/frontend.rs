//! The TypeScript frontend on small fixtures (`tests/fixtures/ts/<name>/src`):
//! the intermediate representation must equal the stored snapshot
//! (`ir.json` next to `src/`). `RUSTPORT_UPDATE_SNAPSHOTS=1` rewrites the
//! snapshots instead; review the diff before committing it.
//!
//! Needs `npm ci --prefix frontends/ts` (CI does it).

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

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
/// places that do not agree (`2`: both in one), `k 2` a key that tells the members of a union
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
        // Where these literals go is not followed: one in another order that
        // could be a Todo is enough to leave the declared one.
        (
            "function_passed",
            DECLARED,
            "5 3",
            "const make = () => ({ id: next, title, done: false });\nconst show = (f: () => Todo) => console.log(f()); show(make);\nconst t: Todo = { title, id: next, done: false }; console.log(t);",
        ),
        (
            "method_passed",
            DECLARED,
            "5 3",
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
            DECLARED,
            "3 4",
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
            "",
            "declare const s: string; const add = (o: Omit<Todo, 'a' | 'd'>): Todo => ({ a: 1, ...o, d: 4 }); console.log(add(JSON.parse(s)));",
        ),
        (
            "omit_unknown",
            "a b c d",
            "",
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
            "",
            "const add = (o: Pick<Todo, Key>): Todo => ({ a: 1, ...o, d: 4 }); declare const some: Pick<Todo, Key>; console.log(add(some));",
        ),
        (
            "record",
            "a b c d",
            "",
            "const add = (o: Record<'b' | 'c', number>): Todo => ({ a: 1, ...o, d: 4 }); declare const some: Record<'b' | 'c', number>; console.log(add(some));",
        ),
        (
            "required",
            "a b c d",
            "",
            "interface Part { c?: number; b?: number } const add = (o: Required<Part>): Todo => ({ a: 1, ...o, d: 4 }); declare const some: Required<Part>; console.log(add(some));",
        ),
        (
            "intersection",
            "a b c d",
            "",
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
            "a b c d",
            "1",
            "const t: Todo = { d: 4, a: 1, c: 3, b: 2 }; const copy = (o: Readonly<Todo>): Todo => ({ ...o, a: 9 }); console.log(copy(t));",
        ),
        (
            "no_literal_of_it",
            "a b c d",
            "",
            "interface Draft { c: number; b: number } const add = (o: Draft): Todo => ({ a: 1, ...o, d: 4 }); declare const some: Draft; console.log(add(some));",
        ),
        (
            "rest_of_a_value",
            "a b c d",
            "",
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
            "",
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
    let mut got = program.notes.clone();
    got.sort();
    assert_eq!(got, notes);
}

/// Issue #224, one program each: a value nobody knows the literals of leaves
/// the declared order, and so does a chain of spreads that is too long to
/// follow. A value that is spread in twice is looked at once.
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
        (fields, program.notes.len())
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
    assert_eq!(order(&chain(101, &once)), is("a b c", 0));
    let twice = |i: usize| format!("...v{i}, ...v{i}");
    assert_eq!(order(&chain(60, &twice)), is("b a c", 0));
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
