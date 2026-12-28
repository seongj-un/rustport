//! The `core` crate of a partial conversion (`docs/partial.md`): the
//! skeleton of the chosen functions and the project functions they call,
//! as a library. The program is cut down to those functions (plus the
//! module constants, type aliases and exception classes the skeleton may
//! name), so the usual rules write their signatures and, in 5B, the model
//! fills them under the stage 1-4 answer checks. `src/lib.rs` forbids
//! `unsafe`; the crate check refuses `fs`, `process` and any dependency
//! outside the allowlist as for any converted crate.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use crate::ir::{Import, ImportedName, Item, Module, Program};
use crate::partial::fill::{has_name, python};
use crate::skeleton::{Filled, Rendered, Skeleton};

/// `program` with only the functions in `keep` (file to names; a method
/// as `Class.name`), the record classes in `records` ((file, class): the
/// struct, its constructor and only the methods in `keep`), their
/// modules' constants, type aliases, enums and exception classes; no
/// top-level statements, no entry point, and imports cut to what is left.
pub fn prune(
    program: &Program,
    keep: &BTreeMap<String, BTreeSet<String>>,
    records: &BTreeSet<(String, String)>,
) -> Program {
    let none = BTreeSet::new();
    let mut pruned = program.clone();
    pruned.modules.retain(|m| stays(m, keep, records));
    let kept_items: BTreeMap<String, BTreeSet<String>> = pruned
        .modules
        .iter()
        .map(|m| {
            let names = keep.get(&m.file).unwrap_or(&none);
            let items = m
                .items
                .iter()
                .filter(|item| keeps(item, names, &m.file, records))
                .map(|item| item.name().to_string())
                .collect();
            (m.file.clone(), items)
        })
        .collect();
    for module in &mut pruned.modules {
        let names = keep.get(&module.file).unwrap_or(&none);
        let file = module.file.clone();
        module
            .items
            .retain(|item| keeps(item, names, &file, records));
        for item in &mut module.items {
            if let Item::Class(class) = item
                && class.error_chain.is_empty()
            {
                let name = class.name.clone();
                class
                    .methods
                    .retain(|m| names.contains(&format!("{name}.{}", m.function.name)));
            }
        }
        module.statements.clear();
        module.main_guard = None;
        module.imports.retain_mut(|import| match &import.file {
            None => true,
            Some(file) => match kept_items.get(file) {
                None => false,
                Some(items) => {
                    import
                        .names
                        .retain(|n| n.name == "*" || items.contains(&n.name));
                    !import.names.is_empty()
                }
            },
        });
    }
    pruned.unsupported.retain(|u| keep.contains_key(&u.file));
    pruned
        .regex_helper_calls
        .retain(|l| keep.contains_key(&l.file));
    pruned.system_calls.retain(|c| keep.contains_key(&c.file));
    pruned.outside_uses.retain(|u| keep.contains_key(&u.file));
    pruned.enum_values.retain(|v| keep.contains_key(&v.file));
    pruned.json_reads.retain(|r| keep.contains_key(&r.file));
    // The prompts of the core describe the runtime functions its own
    // functions need, not those of the rest of the program.
    let mut calls = std::mem::take(&mut pruned.library_calls);
    calls.retain(|call| {
        pruned.modules.iter().flat_map(|m| &m.items).any(
            |item| matches!(item, Item::Function(f) if f.snippet.source.contains(call.as_str())),
        )
    });
    pruned.library_calls = calls;
    // The constants of every module left stay, also those that are patterns.
    pruned
        .regex_patterns
        .retain(|p| kept_items.contains_key(&p.file));
    pruned.float_sums.retain(|l| keep.contains_key(&l.file));
    pruned.prints.retain(|p| keep.contains_key(&p.file));
    // A core reads no input: its runtime refuses `py::input`.
    pruned.inputs.clear();
    pruned.entry = None;
    pruned
}

fn keeps(
    item: &Item,
    functions: &BTreeSet<String>,
    file: &str,
    records: &BTreeSet<(String, String)>,
) -> bool {
    match item {
        Item::Function(f) => functions.contains(&f.name),
        Item::Class(c) => {
            !c.error_chain.is_empty() || records.contains(&(file.to_string(), c.name.clone()))
        }
        Item::Const(_) | Item::TypeAlias(_) | Item::Enum(_) | Item::Interface(_) => true,
    }
}

/// Whether [`prune`] leaves the module: `keep` names it, or it holds a
/// record class of `records`.
fn stays(
    module: &Module,
    keep: &BTreeMap<String, BTreeSet<String>>,
    records: &BTreeSet<(String, String)>,
) -> bool {
    keep.contains_key(&module.file)
        || module.items.iter().any(|item| {
            matches!(item, Item::Class(c) if records.contains(&(module.file.clone(), c.name.clone())))
        })
}

/// An item's source as the frontend read it.
fn source(item: &Item) -> &str {
    match item {
        Item::TypeAlias(t) => &t.snippet.source,
        Item::Interface(i) => &i.snippet.source,
        Item::Class(c) => &c.snippet.source,
        Item::Function(f) => &f.snippet.source,
        Item::Const(c) => &c.snippet.source,
        Item::Enum(e) => &e.snippet.source,
    }
}

/// What of an item of the core can read a constant: its source, or for a
/// function of a Python file the source without the type hints of its
/// signature ([`python::without_hints`]), which is how a fill reads a
/// function for the values it asks for (`fill::unreached`). To the
/// Python frontend `UserId = NewType("UserId", int)` and `Names =
/// Sequence[str]` are constants. A function that names one of another
/// module only in a hint would bring that module into the core, and the
/// import that stays with it has the value asked for, which has no Rust
/// form to write.
fn reading<'a>(file: &str, item: &'a Item) -> Cow<'a, str> {
    match item {
        Item::Function(f) if file.ends_with(".py") => python::without_hints(&f.snippet.source),
        item => Cow::Borrowed(source(item)),
    }
}

/// How many times [`defined`] follows a name from a module that only
/// hands it on to the module that module imports it from.
const HANDED_ON: usize = 16;

/// Where the name `name` of the module `file` is defined: the module's
/// own item of that name, or, for a name the module only imports and
/// hands on (`from .inner import DEEP` in a package's `__init__.py`), the
/// item that import leads to. `None` for a name that is no item of the
/// program (an outside module's, a submodule).
fn defined<'a>(program: &'a Program, file: &str, name: &str) -> Option<(&'a str, &'a Item)> {
    let (mut file, mut name) = (file, name);
    // A name handed on in a circle, or more than `HANDED_ON` times, leads
    // nowhere.
    for _ in 0..=HANDED_ON {
        let module = program.module(file)?;
        if let Some(item) = module.items.iter().find(|item| item.name() == name) {
            return Some((module.file.as_str(), item));
        }
        (file, name) = module.imports.iter().find_map(|import| {
            let from = import.file.as_deref()?;
            let handed = import
                .names
                .iter()
                .find(|n| n.name != "*" && n.alias == name)?;
            Some((from, handed.name.as_str()))
        })?;
    }
    None
}

/// The module constants the code of a core reads, each as the file that
/// defines it and its name. The code of a core is what [`prune`] leaves
/// of `keep` and `records` apart from the constants: a constant counts
/// once code that is read names it, and its own source is read from then
/// on (`TABLE = [BASE * i for i in range(4)]` reads `BASE`). `reads` is
/// what the facts say the kept functions read, as (file, name): it knows
/// an import inside a function too, which the program's imports do not
/// list; a name that is no constant of the program is passed over.
///
/// A name is looked for as text ([`has_name`]): a constant of the
/// module's own by its name, an imported one by the name the import
/// gives it (`from consts import RATES as R` beside `R.get(k, 0)`), one
/// of a module imported whole by its own name beside the module's
/// (`import consts` and `consts.RATES`). A comment or a string names one
/// as well, so more may count as read than is; the hints of a Python
/// function's signature do not count ([`reading`]). A constant counts
/// where it is defined ([`defined`]): one that a package's `__init__.py`
/// hands on leads to its own module.
fn constants_read<'a>(
    program: &'a Program,
    keep: &BTreeMap<String, BTreeSet<String>>,
    records: &BTreeSet<(String, String)>,
    reads: &BTreeSet<(String, String)>,
) -> BTreeSet<(&'a str, &'a str)> {
    let none = BTreeSet::new();
    // Code that is read, with its file: the names in it are still to
    // follow.
    let mut texts: Vec<(&'a str, Cow<'a, str>)> = Vec::new();
    for module in program.modules.iter().filter(|m| stays(m, keep, records)) {
        let names = keep.get(&module.file).unwrap_or(&none);
        for item in &module.items {
            if !matches!(item, Item::Const(_)) && keeps(item, names, &module.file, records) {
                texts.push((module.file.as_str(), reading(&module.file, item)));
            }
        }
    }
    let mut read: BTreeSet<(&'a str, &'a str)> = BTreeSet::new();
    let mut found: Vec<(&'a str, &'a Item)> = reads
        .iter()
        .filter_map(|(file, name)| defined(program, file, name))
        .collect();
    loop {
        for (home, item) in found.drain(..) {
            if matches!(item, Item::Const(_)) && read.insert((home, item.name())) {
                texts.push((home, Cow::Borrowed(source(item))));
            }
        }
        let Some((file, text)) = texts.pop() else {
            break;
        };
        let Some(module) = program.module(file) else {
            continue;
        };
        let named = |name: &str| has_name(&text, name);
        found.extend(
            module
                .items
                .iter()
                .filter(|item| named(item.name()))
                .map(|item| (module.file.as_str(), item)),
        );
        for import in &module.imports {
            let Some(from) = import.file.as_deref() else {
                continue;
            };
            for name in import.names.iter().filter(|n| named(&n.alias)) {
                if name.name != "*" {
                    found.extend(defined(program, from, &name.name));
                    continue;
                }
                // `import consts`: what is named beside the module, its
                // own (`consts.RATES`) or one it hands on.
                let Some(whole) = program.module(from) else {
                    continue;
                };
                found.extend(
                    whole
                        .items
                        .iter()
                        .filter(|item| named(item.name()))
                        .map(|item| (whole.file.as_str(), item)),
                );
                for passed in &whole.imports {
                    let Some(from) = passed.file.as_deref() else {
                        continue;
                    };
                    found.extend(
                        passed
                            .names
                            .iter()
                            .filter(|n| n.name != "*" && named(&n.alias))
                            .filter_map(|n| defined(program, from, &n.name)),
                    );
                }
            }
        }
    }
    read
}

/// [`prune`] for a Python or TypeScript core, with the constants of other
/// modules that its code reads ([`constants_read`]): `from consts import
/// RATES as R` beside a function that says `R`, `import { daysInYear }
/// from "./consts.ts"` beside one that says `daysInYear`. [`prune`] alone
/// leaves a module only for a function of `keep` or a record class, so
/// `consts.py` went and its import with it: the model was shown `R.get(k,
/// 0)` and nothing of `R`, and was not asked for it either (review of PR
/// #179; a TypeScript core was cut that way until the review of PR #180).
///
/// The module of such a constant stays as well, with its constants and
/// types and none of its functions, so the constant is a value of the
/// core like one of the function's own module: shown, asked for when it
/// is read (`fill::unreached`) and compiled.
///
/// A value that another module imports is asked for whatever reads it
/// (a core whose `use` names a value nobody wrote does not compile). So
/// in a module that stays only for a constant, and of such a module,
/// only the constants that are read stay imported: of `from consts
/// import RATES as R, UNUSED` beside a function that says `R`, `UNUSED`
/// goes. And a constant that is read through a module that only hands
/// it on (`from pkg import DEEP`, `pkg/__init__.py` holding `from .inner
/// import DEEP`) is imported from the module that defines it, which is
/// where the rules can find it.
///
/// A program whose kept code reads no constant of a module [`prune`]
/// drops, and none that is handed on, comes out as from [`prune`].
pub fn prune_with_constants(
    program: &Program,
    keep: &BTreeMap<String, BTreeSet<String>>,
    records: &BTreeSet<(String, String)>,
    reads: &BTreeSet<(String, String)>,
) -> Program {
    let read = constants_read(program, keep, records, reads);
    // The modules that stay only for a constant.
    let added: BTreeSet<&str> = read
        .iter()
        .map(|(file, _)| *file)
        .filter(|file| {
            program
                .module(file)
                .is_some_and(|m| !stays(m, keep, records))
        })
        .collect();
    let mut with = keep.clone();
    for file in &added {
        with.entry(file.to_string()).or_default();
    }
    let mut pruned = prune(program, &with, records);
    let constants: BTreeSet<(&str, &str)> = program
        .modules
        .iter()
        .flat_map(|m| {
            m.items
                .iter()
                .filter(|item| matches!(item, Item::Const(_)))
                .map(move |item| (m.file.as_str(), item.name()))
        })
        .collect();
    for module in &mut pruned.modules {
        let own = added.contains(module.file.as_str());
        module.imports.retain_mut(|import| {
            let Some(file) = import.file.as_deref() else {
                return true;
            };
            if own || added.contains(file) {
                import.names.retain(|n| {
                    let key = (file, n.name.as_str());
                    !constants.contains(&key) || read.contains(&key)
                });
            }
            !import.names.is_empty()
        });
        let Some(original) = program.module(&module.file) else {
            continue;
        };
        for import in &original.imports {
            let Some(from) = import.file.as_deref() else {
                continue;
            };
            for name in import.names.iter().filter(|n| n.name != "*") {
                let Some((home, item)) = defined(program, from, &name.name) else {
                    continue;
                };
                if home == from || home == module.file || !read.contains(&(home, item.name())) {
                    continue;
                }
                let handed = ImportedName {
                    name: item.name().to_string(),
                    alias: name.alias.clone(),
                    type_only: name.type_only,
                };
                match module
                    .imports
                    .iter_mut()
                    .find(|i| i.file.as_deref() == Some(home))
                {
                    Some(there) if there.names.iter().any(|n| n.alias == handed.alias) => {}
                    Some(there) => there.names.push(handed),
                    None => module.imports.push(Import {
                        from: import.from.clone(),
                        file: Some(home.to_string()),
                        names: vec![handed],
                    }),
                }
            }
        }
    }
    pruned
}

/// The crate's files: the skeleton rendered with every body `todo!()`,
/// `src/lib.rs` in place of `src/main.rs`.
pub fn library_files(skeleton: &Skeleton) -> BTreeMap<String, String> {
    as_library(skeleton.render_alone(), &skeleton.recursion_limit).files
}

/// The crate with the model's code in place (stage 5B): [`library_files`]
/// for `filled`, and where each function and helper is in its module
/// file. A function not written yet keeps `todo!()` when the rules gave
/// its signature; one whose signature the model writes too is left out
/// until it is written, with the thread-local the rules declare from it
/// ([`Skeleton::render`]).
pub fn filled_library(skeleton: &Skeleton, filled: &Filled) -> Rendered {
    as_library(skeleton.render(filled), &skeleton.recursion_limit)
}

/// A rendered crate as the core library: `src/lib.rs`, which forbids
/// `unsafe`, in place of `src/main.rs`. The module files, and so the
/// places in them, stay as rendered. `recursion_limit` is the skeleton's
/// line for types deep inside each other (`Skeleton::recursion_limit`,
/// empty for most programs): the types are the rules' own, so a core
/// needs the line with the model's bodies as much as with `todo!()`.
fn as_library(mut rendered: Rendered, recursion_limit: &str) -> Rendered {
    let files = &mut rendered.files;
    files.remove("src/main.rs");
    let mut modules: Vec<&str> = files
        .keys()
        .filter_map(|path| path.strip_prefix("src/")?.strip_suffix(".rs"))
        .filter(|name| !name.contains('/'))
        .collect();
    modules.sort_unstable();
    let mut lib = format!(
        "//! The Rust core of a partial conversion, written by rustport\n//! (docs/partial.md): the chosen functions and what they call.\n\n#![forbid(unsafe_code)]\n{recursion_limit}#![allow(\n    dead_code,\n    unused_imports,\n    unused_variables,\n    unused_mut,\n    unreachable_code,\n    non_snake_case,\n    clippy::all\n)]\n\n"
    );
    for name in modules {
        let _ = writeln!(lib, "pub mod {name};");
    }
    files.insert("src/lib.rs".to_string(), lib);
    rendered
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// The skeleton of `n` TypeScript interfaces in a circle, each with
    /// the next one or `null`: two types inside each other per interface
    /// (`Option<Box<..>>`), which is what the rules count for rustc's
    /// limit (`src/skeleton/tests.rs` has the count itself).
    fn ring(n: usize) -> Skeleton {
        let items: Vec<serde_json::Value> = (0..n)
            .map(|i| {
                json!({
                    "item": "interface", "name": format!("E{i}"), "exported": true,
                    "type_params": [],
                    "fields": [{
                        "name": "next", "optional": false, "readonly": false,
                        "ty": {"kind": "union", "types": [
                            {"kind": "named", "name": format!("E{}", (i + 1) % n),
                                "file": "a.ts", "args": []},
                            {"kind": "null"},
                        ]},
                    }],
                    "snippet": {
                        "span": {"line": i + 1, "column": 1, "end_line": i + 1},
                        "source": "...",
                    },
                })
            })
            .collect();
        let program = json!({
            "schema_version": 2, "lang": "typescript", "frontend": "typescript",
            "modules": [{"file": "a.ts", "imports": [], "statements": [], "items": items}],
            "unsupported": [],
        });
        let program = Program::from_json(&program.to_string()).unwrap();
        crate::skeleton::generate(&program, "partial_core")
    }

    /// The root of a core raises rustc's limit for types deep inside each
    /// other with the model's bodies in place as with `todo!()`: a fill
    /// compiles the filled core ([`filled_library`]), and without the
    /// line that core fails where the skeleton passed (E0320).
    #[test]
    fn a_filled_core_raises_the_limit_of_rustc_as_the_skeleton_does() {
        let root = |rendered: BTreeMap<String, String>| rendered["src/lib.rs"].clone();
        // 9 interfaces are 18 deep, over the 16 that need no line: rustc's
        // own 128 and four times that.
        let deep = ring(9);
        let skeleton = root(library_files(&deep));
        assert!(
            skeleton.contains("#![forbid(unsafe_code)]\n#![recursion_limit = \"200\"]\n#![allow("),
            "{skeleton}"
        );
        assert_eq!(
            root(filled_library(&deep, &Filled::default()).files),
            skeleton
        );
        // One interface fewer is 16 deep: no line in either.
        let flat = ring(8);
        let skeleton = root(library_files(&flat));
        assert!(!skeleton.contains("recursion_limit"), "{skeleton}");
        assert_eq!(
            root(filled_library(&flat, &Filled::default()).files),
            skeleton
        );
    }

    fn snippet(source: &str) -> serde_json::Value {
        json!({"span": {"line": 1, "column": 1, "end_line": 1}, "source": source})
    }

    /// A module constant as the Python frontend writes one whose type it
    /// does not know.
    fn constant(name: &str, source: &str) -> serde_json::Value {
        json!({
            "item": "const", "name": name, "exported": true, "ty": {"kind": "unknown"},
            "literal": null, "mutated": false, "snippet": snippet(source),
        })
    }

    fn function(name: &str, source: &str) -> serde_json::Value {
        json!({
            "item": "function", "name": name, "exported": true, "type_params": [],
            "params": [], "returns": {"kind": "int"}, "generator": false,
            "is_async": false, "arrow": false, "throws": false, "snippet": snippet(source),
        })
    }

    /// A dataclass as the Python frontend writes one, with only what the
    /// cut reads of it: its name and its source.
    fn dataclass(name: &str, source: &str) -> serde_json::Value {
        json!({
            "item": "class", "name": name, "exported": true, "type_params": [],
            "extends": null, "error_chain": [], "fields": [],
            "constructor": {
                "name": "constructor", "exported": true, "type_params": [], "params": [],
                "returns": {"kind": "void"}, "generator": false, "is_async": false,
                "arrow": false, "throws": false, "snippet": snippet(source),
            },
            "methods": [], "snippet": snippet(source), "decorators": ["dataclass"],
        })
    }

    /// An import of the project file `file`: each name with the name the
    /// module gives it (`*` is the module itself).
    fn import(from: &str, file: &str, names: &[(&str, &str)]) -> serde_json::Value {
        let names: Vec<serde_json::Value> = names
            .iter()
            .map(|(name, alias)| json!({"name": name, "alias": alias, "type_only": false}))
            .collect();
        json!({"from": from, "file": file, "names": names})
    }

    fn module(
        file: &str,
        imports: Vec<serde_json::Value>,
        items: Vec<serde_json::Value>,
    ) -> serde_json::Value {
        json!({"file": file, "imports": imports, "items": items, "statements": []})
    }

    /// The modules as a program of the Python frontend.
    fn program(modules: Vec<serde_json::Value>) -> Program {
        let program = json!({
            "schema_version": 2, "lang": "python", "frontend": "python",
            "modules": modules, "unsupported": [],
        });
        Program::from_json(&program.to_string()).unwrap()
    }

    /// A Python project whose `calc.py` reads constants of other modules
    /// in each way the frontend writes an import: under another name
    /// (`from consts import RATES as R`), through the module (`import
    /// consts` beside `consts.STEP`), one that reads a constant of a third
    /// module (`TABLE` and `BASE`), one of a module that holds a function
    /// too (`SCALE`), one of a package's `__init__.py` (`LIMIT`), one that
    /// `__init__.py` only hands on (`DEEP` of `pkg/inner.py`) and one
    /// imported inside the function (`OTHER`), which the imports of the
    /// program do not list. `shapes.py` holds a class that names a
    /// constant of `limits.py`.
    fn rates() -> Program {
        let modules = vec![
            module(
                "base.py",
                vec![],
                vec![
                    constant("BASE", "BASE = len(\"abc\") + 1"),
                    constant("OTHER", "OTHER = [1, 2, 3]"),
                ],
            ),
            module(
                "consts.py",
                vec![import("base", "base.py", &[("BASE", "BASE")])],
                vec![
                    constant("RATES", "RATES = {str(i): i * 2 for i in range(5)}"),
                    constant("STEP", "STEP = 3"),
                    constant("UNUSED", "UNUSED = [n * n for n in range(3)]"),
                    constant("TABLE", "TABLE = [BASE * i for i in range(4)]"),
                ],
            ),
            module(
                "tools.py",
                vec![],
                vec![
                    constant("SCALE", "SCALE = int(\"7\")"),
                    constant("LABELS", "LABELS = [\"a\", \"b\"]"),
                    function("helper", "def helper(n: int) -> int:\n    return n * SCALE"),
                ],
            ),
            module(
                "pkg/__init__.py",
                vec![import(".inner", "pkg/inner.py", &[("DEEP", "DEEP")])],
                vec![constant("LIMIT", "LIMIT = max(3, 4)")],
            ),
            module(
                "pkg/inner.py",
                vec![],
                vec![constant("DEEP", "DEEP = sorted([3, 1, 2])")],
            ),
            module(
                "limits.py",
                vec![],
                vec![constant("CAP", "CAP = max(2, 3)")],
            ),
            module(
                "shapes.py",
                vec![import("limits", "limits.py", &[("CAP", "CAP")])],
                vec![dataclass(
                    "Box",
                    "@dataclass\nclass Box:\n    w: int\n\n    def area(self) -> int:\n        return min(self.w, CAP)",
                )],
            ),
            module(
                "calc.py",
                vec![
                    import("consts", "consts.py", &[("*", "consts")]),
                    import(
                        "consts",
                        "consts.py",
                        &[("RATES", "R"), ("UNUSED", "UNUSED")],
                    ),
                    import(
                        "tools",
                        "tools.py",
                        &[("SCALE", "SCALE"), ("helper", "helper")],
                    ),
                    import(
                        "pkg",
                        "pkg/__init__.py",
                        &[("LIMIT", "LIMIT"), ("DEEP", "D2")],
                    ),
                ],
                vec![
                    function("rate", "def rate(k: str) -> int:\n    return R.get(k, 0)"),
                    function(
                        "step",
                        "def step(n: int) -> int:\n    return n + consts.STEP",
                    ),
                    function(
                        "table",
                        "def table(i: int) -> int:\n    return consts.TABLE[i]",
                    ),
                    function("scaled", "def scaled(n: int) -> int:\n    return n * SCALE"),
                    function(
                        "capped",
                        "def capped(n: int) -> int:\n    return min(n, LIMIT)",
                    ),
                    function("first", "def first() -> int:\n    return D2[0]"),
                    function(
                        "late",
                        "def late() -> int:\n    from base import OTHER\n    return OTHER[0]",
                    ),
                    function("plain", "def plain(n: int) -> int:\n    return n + 1"),
                ],
            ),
        ];
        program(modules)
    }

    /// The files of the modules of `program`, in order.
    fn files(program: &Program) -> Vec<&str> {
        program.modules.iter().map(|m| m.file.as_str()).collect()
    }

    /// The names of the items of the module `file`, in order.
    fn items<'a>(program: &'a Program, file: &str) -> Vec<&'a str> {
        let module = program.module(file).unwrap();
        module.items.iter().map(|item| item.name()).collect()
    }

    /// What a module imports: per import the project file it names, and
    /// each name with the name the module gives it.
    type Imports<'a> = Vec<(&'a str, Vec<(&'a str, &'a str)>)>;

    fn imports<'a>(program: &'a Program, file: &str) -> Imports<'a> {
        let module = program.module(file).unwrap();
        module
            .imports
            .iter()
            .map(|import| {
                let names = import
                    .names
                    .iter()
                    .map(|n| (n.name.as_str(), n.alias.as_str()))
                    .collect();
                (import.file.as_deref().unwrap_or(""), names)
            })
            .collect()
    }

    /// `keep` for functions of `calc.py`.
    fn calc(names: &[&str]) -> BTreeMap<String, BTreeSet<String>> {
        let names = names.iter().map(|name| (*name).to_string()).collect();
        BTreeMap::from([("calc.py".to_string(), names)])
    }

    /// Review of PR #179: a function that reads a constant of another
    /// module was shown `R.get(k, 0)` and nothing of `R`, since the module
    /// that only holds the constant went with its import.
    #[test]
    fn a_constant_of_another_module_stays_with_its_module_when_the_core_reads_it() {
        let program = rates();
        let none = BTreeSet::new();
        // `from consts import RATES as R, UNUSED` beside `R.get(k, 0)`.
        let keep = calc(&["rate"]);
        let before = prune(&program, &keep, &none);
        assert_eq!(files(&before), ["calc.py"]);
        assert!(imports(&before, "calc.py").is_empty());
        let cut = prune_with_constants(&program, &keep, &none, &none);
        assert_eq!(files(&cut), ["consts.py", "calc.py"]);
        // The module stays with its constants; which of them the model is
        // asked for is `fill::unreached`' to say.
        assert_eq!(
            items(&cut, "consts.py"),
            ["RATES", "STEP", "UNUSED", "TABLE"]
        );
        assert_eq!(items(&cut, "calc.py"), ["rate"]);
        // An import is a reader there, so of the constants only the one
        // that is read stays imported: `UNUSED` goes.
        assert_eq!(
            imports(&cut, "calc.py"),
            [
                ("consts.py", vec![("*", "consts")]),
                ("consts.py", vec![("RATES", "R")]),
            ]
        );
        // `TABLE` is not read, so the `BASE` it names is not: the third
        // module does not come, and `consts.py` imports nothing.
        assert!(imports(&cut, "consts.py").is_empty());

        // `import consts` beside `consts.STEP`.
        let cut = prune_with_constants(&program, &calc(&["step"]), &none, &none);
        assert_eq!(files(&cut), ["consts.py", "calc.py"]);
        assert_eq!(
            imports(&cut, "calc.py"),
            [("consts.py", vec![("*", "consts")])]
        );
    }

    #[test]
    fn a_constant_that_a_read_constant_names_stays_with_its_module_too() {
        let program = rates();
        let none = BTreeSet::new();
        // `consts.TABLE[i]`, with `TABLE = [BASE * i for i in range(4)]`
        // and `from base import BASE` in `consts.py`.
        let cut = prune_with_constants(&program, &calc(&["table"]), &none, &none);
        assert_eq!(files(&cut), ["base.py", "consts.py", "calc.py"]);
        assert_eq!(items(&cut, "base.py"), ["BASE", "OTHER"]);
        assert_eq!(
            imports(&cut, "consts.py"),
            [("base.py", vec![("BASE", "BASE")])]
        );
        assert_eq!(
            imports(&cut, "calc.py"),
            [("consts.py", vec![("*", "consts")])]
        );
    }

    #[test]
    fn a_module_that_stays_for_a_constant_keeps_none_of_its_functions() {
        let program = rates();
        let none = BTreeSet::new();
        // `from tools import SCALE, helper` beside `n * SCALE`: `helper`
        // is a function of `tools.py` that the core does not hold.
        let cut = prune_with_constants(&program, &calc(&["scaled"]), &none, &none);
        assert_eq!(files(&cut), ["tools.py", "calc.py"]);
        assert_eq!(items(&cut, "tools.py"), ["SCALE", "LABELS"]);
        assert_eq!(
            imports(&cut, "calc.py"),
            [("tools.py", vec![("SCALE", "SCALE")])]
        );
    }

    #[test]
    fn a_constant_a_package_hands_on_is_imported_from_the_module_that_defines_it() {
        let program = rates();
        let none = BTreeSet::new();
        // `from pkg import LIMIT`, defined in `pkg/__init__.py` itself.
        // What that file hands on and nothing reads brings no module.
        let cut = prune_with_constants(&program, &calc(&["capped"]), &none, &none);
        assert_eq!(files(&cut), ["pkg/__init__.py", "calc.py"]);
        assert_eq!(
            imports(&cut, "calc.py"),
            [("pkg/__init__.py", vec![("LIMIT", "LIMIT")])]
        );
        assert!(imports(&cut, "pkg/__init__.py").is_empty());

        // `from pkg import DEEP as D2` beside `D2[0]`, with `from .inner
        // import DEEP` in `pkg/__init__.py`: the constant is one of
        // `pkg/inner.py`, and the rules find an imported name only in the
        // module that defines it.
        let cut = prune_with_constants(&program, &calc(&["first"]), &none, &none);
        assert_eq!(files(&cut), ["pkg/inner.py", "calc.py"]);
        assert_eq!(
            imports(&cut, "calc.py"),
            [("pkg/inner.py", vec![("DEEP", "D2")])]
        );
        assert_eq!(cut.module("calc.py").unwrap().imports[0].from, "pkg");

        // Several at once: each import once, a new one after the others.
        let keep = calc(&["rate", "table", "first"]);
        let cut = prune_with_constants(&program, &keep, &none, &none);
        assert_eq!(
            files(&cut),
            ["base.py", "consts.py", "pkg/inner.py", "calc.py"]
        );
        assert_eq!(
            imports(&cut, "calc.py"),
            [
                ("consts.py", vec![("*", "consts")]),
                ("consts.py", vec![("RATES", "R")]),
                ("pkg/inner.py", vec![("DEEP", "D2")]),
            ]
        );
    }

    #[test]
    fn a_constant_imported_inside_a_function_counts_by_what_the_facts_say() {
        let program = rates();
        let none = BTreeSet::new();
        let keep = calc(&["late"]);
        let before = prune(&program, &keep, &none);
        // `from base import OTHER` inside `late`: the imports of the
        // program do not list it, so the text alone leads nowhere.
        assert_eq!(prune_with_constants(&program, &keep, &none, &none), before);
        // The facts name what a function reads by the file that defines
        // it.
        let reads = BTreeSet::from([("base.py".to_string(), "OTHER".to_string())]);
        let cut = prune_with_constants(&program, &keep, &none, &reads);
        assert_eq!(files(&cut), ["base.py", "calc.py"]);
        assert_eq!(items(&cut, "base.py"), ["BASE", "OTHER"]);
        assert!(imports(&cut, "calc.py").is_empty());
        // What they name and the program holds no constant for is passed
        // over: a class attribute, a file that is not there, a function.
        let reads = BTreeSet::from([
            ("base.py".to_string(), "Box.count".to_string()),
            ("gone.py".to_string(), "X".to_string()),
            ("tools.py".to_string(), "helper".to_string()),
        ]);
        assert_eq!(prune_with_constants(&program, &keep, &none, &reads), before);
    }

    #[test]
    fn a_core_that_reads_no_constant_of_a_dropped_module_is_cut_as_before() {
        let program = rates();
        let none = BTreeSet::new();
        // `plain` names nothing but its parameter.
        let keep = calc(&["plain"]);
        assert_eq!(
            prune_with_constants(&program, &keep, &none, &none),
            prune(&program, &keep, &none)
        );
        // `scaled` reads `SCALE` of `tools.py`, which stays anyway for its
        // function `helper`: the module and the import are as they were,
        // `helper` and all.
        let mut keep = calc(&["scaled"]);
        keep.insert(
            "tools.py".to_string(),
            BTreeSet::from(["helper".to_string()]),
        );
        let cut = prune_with_constants(&program, &keep, &none, &none);
        assert_eq!(cut, prune(&program, &keep, &none));
        assert_eq!(items(&cut, "tools.py"), ["SCALE", "LABELS", "helper"]);
        assert_eq!(
            imports(&cut, "calc.py"),
            [("tools.py", vec![("SCALE", "SCALE"), ("helper", "helper")])]
        );
    }

    #[test]
    fn a_class_of_the_core_that_names_a_constant_of_another_module_keeps_it() {
        let program = rates();
        let none = BTreeSet::new();
        // `Box` of `shapes.py` says `min(self.w, CAP)`, with `from limits
        // import CAP`.
        let records = BTreeSet::from([("shapes.py".to_string(), "Box".to_string())]);
        let keep = calc(&["plain"]);
        let before = prune(&program, &keep, &records);
        assert_eq!(files(&before), ["shapes.py", "calc.py"]);
        assert!(imports(&before, "shapes.py").is_empty());
        let cut = prune_with_constants(&program, &keep, &records, &none);
        assert_eq!(files(&cut), ["limits.py", "shapes.py", "calc.py"]);
        assert_eq!(
            imports(&cut, "shapes.py"),
            [("limits.py", vec![("CAP", "CAP")])]
        );
    }

    /// A `NewType` and an alias are constants to the Python frontend. A
    /// function that names one of another module only in the hints of its
    /// signature reads none of it: its module does not come for that, and
    /// beside a constant that is read it is not imported, which is what
    /// has a value asked for (`fill::unreached`).
    #[test]
    fn a_constant_only_the_hints_of_a_signature_name_is_not_read() {
        let kinds = module(
            "kinds.py",
            vec![],
            vec![
                constant("UserId", "UserId = NewType(\"UserId\", int)"),
                constant("Names", "Names = Sequence[str]"),
                constant("LIMIT", "LIMIT = max(3, 4)"),
            ],
        );
        let uses = module(
            "calc.py",
            vec![import(
                "kinds",
                "kinds.py",
                &[("LIMIT", "LIMIT"), ("Names", "Names"), ("UserId", "UserId")],
            )],
            vec![
                function(
                    "owner",
                    "def owner(u: UserId, names: Names) -> UserId:\n    return int(u) + len(names)",
                ),
                function(
                    "capped",
                    "def capped(n: int) -> int:\n    return min(n, LIMIT)",
                ),
                function("padded", "def padded(n: int = LIMIT) -> int:\n    return n"),
                function(
                    "made",
                    "def made(n: int) -> int:\n    return int(UserId(n)) + 1",
                ),
                function(
                    "local",
                    "def local(raw: list) -> int:\n    kept: Names = list(raw)\n    return len(kept)",
                ),
            ],
        );
        let project = program(vec![kinds, uses]);
        let none = BTreeSet::new();
        // `owner` alone: cut as before, without `kinds.py`.
        let keep = calc(&["owner"]);
        let before = prune(&project, &keep, &none);
        assert_eq!(files(&before), ["calc.py"]);
        assert_eq!(prune_with_constants(&project, &keep, &none, &none), before);
        // Beside `capped`, which reads `LIMIT`, the module comes, and of
        // its constants only that one stays imported.
        let keep = calc(&["owner", "capped"]);
        let cut = prune_with_constants(&project, &keep, &none, &none);
        assert_eq!(files(&cut), ["kinds.py", "calc.py"]);
        assert_eq!(items(&cut, "kinds.py"), ["UserId", "Names", "LIMIT"]);
        assert_eq!(
            imports(&cut, "calc.py"),
            [("kinds.py", vec![("LIMIT", "LIMIT")])]
        );
        // What is computed is read: a default value, a call in the body,
        // and the hint of a local variable, which stays in the text.
        for (name, read) in [("padded", "LIMIT"), ("made", "UserId"), ("local", "Names")] {
            let cut = prune_with_constants(&project, &calc(&[name]), &none, &none);
            assert_eq!(files(&cut), ["kinds.py", "calc.py"], "{name}");
            assert_eq!(
                imports(&cut, "calc.py"),
                [("kinds.py", vec![(read, read)])],
                "{name}"
            );
        }
    }

    /// `calc.py` reads `DEEP` through `m0.py`: `hops` modules in a row
    /// only hand the name on, each to the next, and the one after them
    /// defines it.
    fn handed_on(hops: usize) -> Program {
        let mut modules: Vec<serde_json::Value> = (0..hops)
            .map(|i| {
                let next = format!("m{}", i + 1);
                module(
                    &format!("m{i}.py"),
                    vec![import(&next, &format!("{next}.py"), &[("DEEP", "DEEP")])],
                    vec![],
                )
            })
            .collect();
        modules.push(module(
            &format!("m{hops}.py"),
            vec![],
            vec![constant("DEEP", "DEEP = sorted([3, 1, 2])")],
        ));
        modules.push(module(
            "calc.py",
            vec![import("m0", "m0.py", &[("DEEP", "DEEP")])],
            vec![function("first", "def first() -> int:\n    return DEEP[0]")],
        ));
        program(modules)
    }

    /// A name is followed through `HANDED_ON` modules that only hand it
    /// on and no further, and a circle of such modules ends.
    #[test]
    fn a_name_is_followed_through_sixteen_modules_that_hand_it_on_and_no_further() {
        let none = BTreeSet::new();
        let keep = calc(&["first"]);
        assert_eq!(HANDED_ON, 16);
        // `m0.py` to `m15.py` hand it on, `m16.py` defines it.
        let reached = handed_on(16);
        let cut = prune_with_constants(&reached, &keep, &none, &none);
        assert_eq!(files(&cut), ["m16.py", "calc.py"]);
        assert_eq!(
            imports(&cut, "calc.py"),
            [("m16.py", vec![("DEEP", "DEEP")])]
        );
        // One module more: the name leads nowhere, like an outside one.
        let past = handed_on(17);
        let before = prune(&past, &keep, &none);
        assert_eq!(files(&before), ["calc.py"]);
        assert_eq!(prune_with_constants(&past, &keep, &none, &none), before);
        // `a.py` and `b.py` hand the name on to each other.
        let circle = program(vec![
            module(
                "a.py",
                vec![import("b", "b.py", &[("DEEP", "DEEP")])],
                vec![],
            ),
            module(
                "b.py",
                vec![import("a", "a.py", &[("DEEP", "DEEP")])],
                vec![],
            ),
            module(
                "calc.py",
                vec![import("a", "a.py", &[("DEEP", "DEEP")])],
                vec![function("first", "def first() -> int:\n    return DEEP[0]")],
            ),
        ]);
        assert_eq!(
            prune_with_constants(&circle, &keep, &none, &none),
            prune(&circle, &keep, &none)
        );
    }
}
