//! Which types of a TypeScript program a `JSON.parse` result can become
//! (issue #189). JavaScript keeps the parsed object as it was read, a
//! struct only the fields it declares, so the runtime's `json_as` makes the
//! typed value and compares it with what was read. For that the types
//! derive `serde::Deserialize`, only in a program that reads JSON into an
//! object type: every other skeleton stays as it was.

use std::collections::{BTreeMap, BTreeSet};

use crate::ir::{Item, Program, Type};

type Key<'p> = (&'p str, &'p str);

/// The declared types JSON cannot give, by (file, name): classes, and types
/// that hold a `Map`, a `Date`, a function or another such type.
pub(super) struct JsonTypes<'p> {
    refused: BTreeSet<Key<'p>>,
}

impl<'p> JsonTypes<'p> {
    /// `None` when no value of unknown type becomes an object type JSON can
    /// give (or a type parameter: the caller of a generic reader names it).
    pub(super) fn of(program: &'p Program) -> Option<JsonTypes<'p>> {
        if program.json_reads.is_empty() {
            return None;
        }
        let mut items: BTreeMap<Key, &Item> = BTreeMap::new();
        for module in &program.modules {
            for item in &module.items {
                items.entry((&module.file, item.name())).or_insert(item);
            }
        }
        let mut holders: BTreeMap<Key, Vec<Key>> = BTreeMap::new();
        let mut pending = Vec::new();
        for (key, item) in &items {
            let mut named = Vec::new();
            let fits = match item {
                Item::Interface(i) => i.fields.iter().all(|f| parts(&f.ty, &mut named)),
                Item::TypeAlias(a) => parts(&a.ty, &mut named),
                _ => false,
            };
            if !fits || named.iter().any(|n| !items.contains_key(n)) {
                pending.push(*key);
            }
            for n in named {
                holders.entry(n).or_default().push(*key);
            }
        }
        let mut refused = BTreeSet::new();
        while let Some(key) = pending.pop() {
            if refused.insert(key) {
                pending.extend(holders.get(&key).into_iter().flatten());
            }
        }
        let types = JsonTypes { refused };
        program
            .json_reads
            .iter()
            .any(|r| types.holds(&r.ty) && has_object(&r.ty, &items))
            .then_some(types)
    }

    /// Whether JSON can give every part of `ty`.
    pub(super) fn holds(&self, ty: &Type) -> bool {
        let mut named = Vec::new();
        parts(ty, &mut named) && !named.iter().any(|n| self.refused.contains(n))
    }
}

/// Whether JSON can give `ty`, apart from the declared types in it, which
/// go to `named`.
fn parts<'t>(ty: &'t Type, named: &mut Vec<Key<'t>>) -> bool {
    match ty {
        Type::Number
        | Type::String
        | Type::Boolean
        | Type::Null
        | Type::Undefined
        | Type::Unknown
        | Type::Any
        | Type::Literal { .. }
        | Type::TypeParam { .. } => true,
        Type::Array { element } => parts(element, named),
        // The rules have no Rust type for a record with number keys.
        Type::Record { key, value } => {
            !matches!(**key, Type::Number) && parts(key, named) && parts(value, named)
        }
        Type::Tuple { elements: types } | Type::Union { types } | Type::Intersection { types } => {
            types.iter().all(|t| parts(t, named))
        }
        Type::Object { fields } => fields.iter().all(|f| parts(&f.ty, named)),
        Type::Named { name, file, args } => {
            named.push((file, name));
            args.iter().all(|a| parts(a, named))
        }
        _ => false,
    }
}

/// Whether an object with fields is somewhere in `ty`.
fn has_object(ty: &Type, items: &BTreeMap<Key, &Item>) -> bool {
    let mut seen = BTreeSet::new();
    let mut pending = vec![ty];
    while let Some(ty) = pending.pop() {
        match ty {
            Type::TypeParam { .. } => return true,
            Type::Object { fields } if !fields.is_empty() => return true,
            Type::Array { element } => pending.push(element),
            Type::Record { value, .. } => pending.push(value),
            Type::Tuple { elements: types }
            | Type::Union { types }
            | Type::Intersection { types } => pending.extend(types),
            Type::Named { name, file, args } => {
                pending.extend(args);
                if seen.insert((file.as_str(), name.as_str())) {
                    match items.get(&(file.as_str(), name.as_str())) {
                        Some(Item::Interface(i)) if !i.fields.is_empty() => return true,
                        Some(Item::TypeAlias(a)) => pending.push(&a.ty),
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
    false
}
