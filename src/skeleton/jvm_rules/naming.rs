//! The Rust names of the program's types, methods and fields.

use std::collections::{BTreeMap, BTreeSet};

use crate::ir::{JvmKind, Program, Type};

use super::super::names::{self, Given, Numbers};
use super::super::{RESERVED_MODULES, types::RESERVED_TYPE_NAMES};
use super::decls::{Decls, Form, Id};
use super::source::Kind;

/// Method names the rules or Rust itself give every type, and those that say
/// something of an `Option` where the check for `null` is forgotten.
const OWN_METHODS: &[&str] = &[
    "as_ref",
    "asks",
    "borrow",
    "borrow_mut",
    "class_init",
    "class_name",
    "clone",
    "clone_from",
    "compare_v",
    "compared_to_null",
    "deep_equals",
    "deep_text",
    "deref",
    "eq",
    "equals_v",
    "erased",
    "from",
    "from_fn",
    "from_v",
    "into",
    "is_none",
    "is_null",
    "is_some",
    "narrowed",
    "ne",
    "new",
    "null",
    "same",
    "to_jstring",
    "to_owned",
    "to_v",
    "to_value_v",
    "try_from",
    "try_into",
    "type_id",
    "with_super",
];

/// What the rules add to the name of a type for a type of their own.
const BESIDE: &[&str] = &["Fields", "Object", "Class", "Methods", "Lambda"];

#[derive(Default)]
pub(super) struct Names {
    /// By file.
    pub modules: BTreeMap<String, String>,
    /// By declaration.
    pub types: Vec<String>,
    /// The Rust name of each method.
    pub methods: Vec<Vec<String>>,
    pub constructors: Vec<Vec<String>>,
    /// The same constructors for an object that is there already.
    pub late: Vec<Vec<String>>,
    /// The types a module brings in with `use`: the name there (`Tab`,
    /// `ShapeFields`) to the module it is from.
    pub imports: BTreeMap<String, BTreeMap<String, String>>,
}

impl Names {
    pub fn new(program: &Program, decls: &Decls) -> Names {
        let mut names = Names {
            modules: modules(program),
            ..Names::default()
        };
        names.name_types(program, decls);
        names.import(program, decls);
        names.name_methods(decls);
        names.name_constructors(decls);
        names
    }

    pub fn module(&self, decls: &Decls, id: Id) -> &str {
        &self.modules[decls[id].file]
    }

    /// `Tab` (and `TabFields` with a suffix) as the module `from` writes it.
    pub fn path(&self, decls: &Decls, from: &str, id: Id, suffix: &str) -> String {
        let home = self.module(decls, id);
        let name = format!("{}{suffix}", self.types[id]);
        let here = from == home
            || self
                .imports
                .get(from)
                .is_some_and(|i| i.contains_key(&name));
        if here {
            name
        } else {
            format!("crate::{home}::{name}")
        }
    }

    fn name_types(&mut self, program: &Program, decls: &Decls) {
        self.types = vec![String::new(); decls.all.len()];
        for module in &program.modules {
            let mut given = Given::default();
            for name in RESERVED_TYPE_NAMES {
                given.reserve(name.to_string());
            }
            let mut ids: Vec<Id> = decls
                .ids()
                .filter(|i| decls[*i].file == module.file)
                .collect();
            // `Row` before `Main.Row`, and a name of its own before one that
            // is made for an anonymous class.
            ids.sort_by_key(|i| {
                (
                    decls[*i].simple().is_none(),
                    decls[*i].name.matches('.').count(),
                )
            });
            let mut anonymous: BTreeMap<String, usize> = BTreeMap::new();
            for id in ids {
                if let Form::Body(owner) = decls[id].form {
                    self.types[id] = self.types[owner].clone();
                    continue;
                }
                let name = match decls[id].simple() {
                    Some(simple) => names::pascal(simple),
                    None => {
                        let base = names::pascal(&stands_for(decls, id));
                        let count = anonymous.entry(base.clone()).or_default();
                        *count += 1;
                        format!("{base}{count}")
                    }
                };
                let beside = |n: &str| BESIDE.iter().map(|b| format!("{n}{b}")).collect();
                self.types[id] = given.give(name, beside);
            }
        }
    }

    /// The names of other modules that a file's source has, as `use` lines:
    /// each has to be one type there, and none of the file's own.
    fn import(&mut self, program: &Program, decls: &Decls) {
        for module in &program.modules {
            let home = &self.modules[&module.file];
            let mine: Vec<Id> = decls
                .ids()
                .filter(|i| decls[*i].file == module.file)
                .collect();
            let mut taken: BTreeSet<String> = BTreeSet::new();
            let mut words = BTreeSet::new();
            for id in &mine {
                taken.insert(self.types[*id].clone());
                let tokens = &decls[*id].tokens;
                words.extend(
                    tokens
                        .iter()
                        .filter(|t| t.kind == Kind::Word)
                        .map(|t| t.text),
                );
            }
            let mut found: BTreeMap<String, BTreeSet<Id>> = BTreeMap::new();
            for id in decls.ids().filter(|i| decls[*i].file != module.file) {
                let inside = matches!(decls[id].form, Form::Body(_));
                if !inside && decls[id].simple().is_some_and(|s| words.contains(s)) {
                    found.entry(self.types[id].clone()).or_default().insert(id);
                }
            }
            let mut imports = BTreeMap::new();
            for (name, ids) in found {
                let [id] = ids.into_iter().collect::<Vec<_>>()[..] else {
                    continue;
                };
                if taken.contains(&name) {
                    continue;
                }
                let from = self.module(decls, id).to_string();
                // The fields of a superclass, for the constructor below it.
                let extended = mine.iter().any(|m| decls.superclass(*m) == Some(id));
                if extended && decls[id].form == Form::Closed {
                    imports.insert(format!("{name}Fields"), from.clone());
                }
                imports.insert(name, from);
            }
            self.imports.insert(home.clone(), imports);
        }
    }

    fn name_methods(&mut self, decls: &Decls) {
        // Types that one object can have together share their method names.
        let mut family: Vec<usize> = decls.ids().collect();
        fn root(of: &[usize], mut at: usize) -> usize {
            while of[at] != at {
                at = of[at];
            }
            at
        }
        for id in decls.ids() {
            for (above, _) in &decls[id].supers {
                let (a, b) = (root(&family, id), root(&family, *above));
                family[a.max(b)] = a.min(b);
            }
        }
        // Each group once, by the signature it was first declared with.
        let mut groups: BTreeMap<usize, (usize, &str, &str)> = BTreeMap::new();
        for id in decls.ids() {
            for m in &decls[id].methods {
                let first = (root(&family, id), m.java, m.signature.as_str());
                groups.entry(m.group).or_insert(first);
            }
        }
        let mut signatures: BTreeMap<(usize, &str), BTreeSet<&str>> = BTreeMap::new();
        for (family, java, signature) in groups.values() {
            signatures
                .entry((*family, java))
                .or_default()
                .insert(signature);
        }
        let mut taken: BTreeMap<(usize, String), &str> = BTreeMap::new();
        let mut rust: BTreeMap<usize, String> = BTreeMap::new();
        let mut numbers: Numbers<usize> = Numbers::default();
        let mut given: BTreeMap<(usize, &str), String> = BTreeMap::new();
        for (group, (family, java, signature)) in &groups {
            // The same signature again is the same name.
            if let Some(name) = given.get(&(*family, *signature)) {
                rust.insert(*group, name.clone());
                continue;
            }
            // `equals(Q)` alone is not the `equals` that every object has.
            let other_equals = *java == "equals" && *signature != "equals(java.lang.Object)";
            let overloaded = signatures[&(*family, *java)].len() > 1 || other_equals;
            let name = method(java, overloaded.then_some(signature));
            let free = |n: &str| {
                taken
                    .get(&(*family, n.to_string()))
                    .is_some_and(|s| s != signature)
            };
            let name = numbers.unique(name, *family, free);
            taken.insert((*family, name.clone()), signature);
            given.insert((*family, signature), name.clone());
            rust.insert(*group, name);
        }
        self.methods = decls
            .ids()
            .map(|id| {
                decls[id]
                    .methods
                    .iter()
                    .map(|m| rust[&m.group].clone())
                    .collect()
            })
            .collect();
    }

    fn name_constructors(&mut self, decls: &Decls) {
        let named = |word: &str, id: Id, taken: Vec<String>| {
            let all = &decls[id].jvm.constructors;
            let mut given = Given::default();
            for name in taken {
                given.reserve(name);
            }
            all.iter()
                .map(|c| {
                    let signature = c.jvm.as_ref().map(|j| j.signature.as_str());
                    let types = signature.filter(|_| all.len() > 1).map(suffix);
                    given.give(format!("{word}{}", types.unwrap_or_default()), |_| vec![])
                })
                .collect::<Vec<_>>()
        };
        let new = |id| named("new", id, self.methods[id].clone());
        let constructors = decls.ids().map(new).collect();
        let construct = |id| {
            let methods = self.of_type(decls, id);
            named(
                "construct",
                id,
                methods.into_iter().map(str::to_string).collect(),
            )
        };
        self.late = decls.ids().map(construct).collect();
        self.constructors = constructors;
    }

    /// Every method name of an object of the type, inherited ones included.
    pub fn of_type(&self, decls: &Decls, id: Id) -> BTreeSet<&str> {
        let mut ids = decls.above(id);
        ids.push(id);
        ids.iter()
            .flat_map(|i| &self.methods[*i])
            .map(String::as_str)
            .collect()
    }
}

/// What an anonymous class is an object of.
fn stands_for(decls: &Decls, id: Id) -> String {
    if let Some((above, _)) = decls[id].supers.first() {
        return decls[*above].simple().unwrap_or("Object").to_string();
    }
    let extends = decls[id].class().and_then(|c| c.extends.as_ref());
    let named = decls[id]
        .jvm
        .implements
        .iter()
        .chain(extends)
        .find_map(|ty| match ty {
            Type::Runtime { name, .. } => name.rsplit('.').next(),
            _ => None,
        });
    named.unwrap_or("Object").to_string()
}

/// A method's name, with its parameter types when it is `overloaded`.
fn method(java: &str, overloaded: Option<&&str>) -> String {
    let types = overloaded.map(|s| suffix(s)).unwrap_or_default();
    let name = if types.is_empty() {
        value(java)
    } else {
        apart(format!("{}{types}", names::snake_plain(java)))
    };
    if OWN_METHODS.contains(&name.as_str()) {
        format!("{name}_")
    } else {
        name
    }
}

/// `add(java.lang.String,int[])` gives `_string_int_array`.
fn suffix(signature: &str) -> String {
    let types = signature
        .split_once('(')
        .map_or("", |(_, rest)| rest.trim_end_matches(')'));
    types
        .split(',')
        .filter(|ty| !ty.is_empty())
        .map(|ty| {
            let arrays = ty.matches("[]").count();
            let simple = ty.trim_end_matches("[]").rsplit('.').next().unwrap_or(ty);
            let simple = simple.trim_start_matches(|c: char| c.is_ascii_digit());
            format!("_{}{}", names::snake_plain(simple), "_array".repeat(arrays))
        })
        .collect()
}

/// The field, parameter or static member `java` in Rust.
pub(super) fn value(java: &str) -> String {
    apart(names::value(names::snake(java)))
}

/// Not a name of the runtime's functions that change files, which start with
/// `rt_` and which a function that changes none may not have: `rtWrite` for a
/// `String` is `n_rt_write_string`.
pub(super) fn apart(name: String) -> String {
    match name.starts_with("rt_") {
        true => format!("n_{}", name.trim_end_matches('_')),
        false => name,
    }
}

/// One module for each file, named by its path without the folders that all
/// files have in common (`tabbook/Line.java` is `line`).
fn modules(program: &Program) -> BTreeMap<String, String> {
    let folders = |file: &str| {
        let mut parts: Vec<String> = file.split('/').map(str::to_string).collect();
        parts.pop();
        parts
    };
    let mut common = program
        .modules
        .first()
        .map(|m| folders(&m.file))
        .unwrap_or_default();
    for module in &program.modules {
        let own = folders(&module.file);
        let same = common.iter().zip(&own).take_while(|(a, b)| a == b).count();
        common.truncate(same);
    }
    let skipped = common.iter().map(|f| f.len() + 1).sum::<usize>();
    let mut given = Given::default();
    let mut found = BTreeMap::new();
    for module in &program.modules {
        let path = module.file[skipped..].trim_end_matches(".java");
        let mut name = names::module(path);
        let reserved = RESERVED_MODULES.contains(&name.as_str()) || name.starts_with("rt_");
        if reserved || !names::is_plain_ident(&name) {
            name.push_str("_java");
        }
        found.insert(module.file.clone(), given.give(name, |_| vec![]));
    }
    found
}

/// The name for the static side of a type: the type itself, or a name of its
/// own for a generic one, whose type arguments a static call would leave
/// open.
pub(super) fn static_side(decls: &Decls, names: &Names, id: Id) -> String {
    static_path(decls, names, names.module(decls, id), id)
}

/// [`static_side`] as the module `from` writes it.
pub(super) fn static_path(decls: &Decls, names: &Names, from: &str, id: Id) -> String {
    let generic = !decls[id].type_params().is_empty();
    let beside = generic && decls[id].jvm.kind != JvmKind::Enum;
    names.path(decls, from, id, if beside { "Class" } else { "" })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_overload_is_named_by_its_parameter_types() {
        let name = |java: &str, signature: &str| method(java, Some(&signature));
        assert_eq!(name("add", "add(java.lang.String,int)"), "add_string_int");
        assert_eq!(
            name("remove", "remove(java.lang.Integer)"),
            "remove_integer"
        );
        assert_eq!(
            name("total", "total(Main.Row[],int[][])"),
            "total_row_array_int_array_array"
        );
        assert_eq!(name("put", "put(Main.1Local)"), "put_local");
        assert_eq!(name("run", "run()"), "run");
        assert_eq!(method("run", None), "run");
    }

    #[test]
    fn a_method_leaves_the_names_the_rules_use() {
        for (java, rust) in [
            ("clone", "clone_"),
            ("into", "into_"),
            ("same", "same_"),
            ("asks", "asks_"),
            ("isSome", "is_some_"),
            ("isNone", "is_none_"),
            ("classInit", "class_init_"),
            ("match", "r#match"),
            ("type", "r#type"),
            ("process", "process_"),
            ("toString", "to_string"),
            ("isEmpty", "is_empty"),
        ] {
            assert_eq!(method(java, None), rust, "{java}");
        }
        // The types make another name of it.
        assert_eq!(method("match", Some(&"match(int)")), "match_int");
    }

    /// `rtWrite(String)` would be `rt_write_string`, which changes files.
    #[test]
    fn no_name_starts_as_the_functions_that_change_files_do() {
        for (java, signature, rust) in [
            ("rtOpen", None, "n_rt_open"),
            ("rt_mkdir", None, "n_rt_mkdir"),
            (
                "rtWrite",
                Some("rtWrite(java.lang.String)"),
                "n_rt_write_string",
            ),
            (
                "rtOpen",
                Some("rtOpen(java.nio.file.Path)"),
                "n_rt_open_path",
            ),
            ("rt", None, "rt"),
            ("rt", Some("rt(int)"), "n_rt_int"),
            ("start", Some("start(int)"), "start_int"),
        ] {
            assert_eq!(method(java, signature.as_ref()), rust, "{java}");
        }
        assert_eq!(value("rtLevel"), "n_rt_level");
        assert_eq!(value("art_"), "art");
    }

    /// An `Option` has the methods of the trait `Object` too: with a name of
    /// one, a method of the program is not missed where the check for `null`
    /// is forgotten.
    #[test]
    fn a_method_leaves_the_names_of_the_trait_of_all_objects() {
        let source = include_str!("../runtime_jvm/object.rs");
        let from = source.split_once("pub trait Object").unwrap().1;
        let of_trait = from.split_once("\n}\n").unwrap().0;
        let names: Vec<&str> = of_trait
            .lines()
            .filter_map(|line| line.strip_prefix("    fn ")?.split(['(', '<']).next())
            .collect();
        assert!(names.contains(&"asks"), "{names:?}");
        // The methods of the same name in Java.
        let same = ["equals", "hash_code", "compare_to"];
        let free = names.iter().filter(|name| !same.contains(name));
        let free: Vec<_> = free.filter(|name| !OWN_METHODS.contains(name)).collect();
        assert!(free.is_empty(), "{free:?}");
    }
}
