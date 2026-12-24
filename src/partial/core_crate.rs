//! The `core` crate of a partial conversion (`docs/partial.md`): the
//! skeleton of the chosen functions and the project functions they call,
//! as a library. The program is cut down to those functions (plus the
//! module constants, type aliases and exception classes the skeleton may
//! name), so the usual rules write their signatures and, in 5B, the model
//! fills them under the stage 1-4 answer checks. `src/lib.rs` forbids
//! `unsafe`; the crate check refuses `fs`, `process` and any dependency
//! outside the allowlist as for any converted crate.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use crate::ir::{Item, Program};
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
    pruned.modules.retain(|m| {
        keep.contains_key(&m.file)
            || m.items.iter().any(|item| {
                matches!(item, Item::Class(c) if records.contains(&(m.file.clone(), c.name.clone())))
            })
    });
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
    // The constants of every module left stay, also those that are patterns.
    pruned
        .regex_patterns
        .retain(|p| kept_items.contains_key(&p.file));
    pruned.float_sums.retain(|l| keep.contains_key(&l.file));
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
        // 49 interfaces are 98 deep, over the 96 the rules allow: four
        // times that.
        let deep = ring(49);
        let skeleton = root(library_files(&deep));
        assert!(
            skeleton.contains("#![forbid(unsafe_code)]\n#![recursion_limit = \"392\"]\n#![allow("),
            "{skeleton}"
        );
        assert_eq!(
            root(filled_library(&deep, &Filled::default()).files),
            skeleton
        );
        // One interface fewer is 96 deep: no line in either.
        let flat = ring(48);
        let skeleton = root(library_files(&flat));
        assert!(!skeleton.contains("recursion_limit"), "{skeleton}");
        assert_eq!(
            root(filled_library(&flat, &Filled::default()).files),
            skeleton
        );
    }
}
