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
use crate::skeleton::Skeleton;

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

/// The crate's files: the skeleton rendered with every body `todo!()`,
/// `src/lib.rs` in place of `src/main.rs`.
pub fn library_files(skeleton: &Skeleton) -> BTreeMap<String, String> {
    let mut files = skeleton.render_alone().files;
    files.remove("src/main.rs");
    let mut modules: Vec<&str> = files
        .keys()
        .filter_map(|path| path.strip_prefix("src/")?.strip_suffix(".rs"))
        .filter(|name| !name.contains('/'))
        .collect();
    modules.sort_unstable();
    let mut lib = format!(
        "//! The Rust core of a partial conversion, written by rustport\n//! (docs/partial.md): the chosen functions and what they call.\n\n#![forbid(unsafe_code)]\n{}#![allow(\n    dead_code,\n    unused_imports,\n    unused_variables,\n    unused_mut,\n    unreachable_code,\n    non_snake_case,\n    clippy::all\n)]\n\n",
        skeleton.recursion_limit
    );
    for name in modules {
        let _ = writeln!(lib, "pub mod {name};");
    }
    files.insert("src/lib.rs".to_string(), lib);
    files
}
