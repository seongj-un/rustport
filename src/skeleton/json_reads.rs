//! Which types of a TypeScript program a `JSON.parse` result can become
//! (issue #189). JavaScript keeps the parsed object as it was read, a
//! struct only the fields it declares. Where the program could show the
//! difference, the runtime's `json_as` stops when there is one; where it
//! only reads fields, `json_as_declared` lets undeclared keys go. For both
//! the types derive `serde::Deserialize`, only in a program that reads JSON
//! into an object type: every other skeleton stays as it was.

use std::collections::{BTreeMap, BTreeSet};

use crate::ir::{Item, Program, Type};
use crate::text::escape_controls;

type Key<'p> = (&'p str, &'p str);

/// The types a program reads JSON into, as TypeScript writes them, by the
/// runtime function that makes them. Both empty: it reads none.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct JsonReads {
    /// `js::json_as`: undeclared keys and the key order could be seen.
    pub whole: BTreeSet<String>,
    /// `js::json_as_declared`: only declared fields are read.
    pub declared: BTreeSet<String>,
}

/// The declared types JSON cannot give, by (file, name): classes, and types
/// that hold a `Map`, a `Date`, a function or another such type.
pub(super) struct JsonTypes<'p> {
    refused: BTreeSet<Key<'p>>,
    pub(super) reads: JsonReads,
}

impl<'p> JsonTypes<'p> {
    /// `None` when no value of unknown type becomes an object type JSON can
    /// give (or a type parameter: the caller of a generic reader names it).
    pub(super) fn of(program: &'p Program) -> Option<JsonTypes<'p>> {
        if program.json_reads.is_empty() {
            return None;
        }
        // The type of a name, not the constant that shares it.
        let items = program.items_by_name();
        let mut holders: BTreeMap<Key, Vec<Key>> = BTreeMap::new();
        let mut pending = Vec::new();
        for (key, (_, item)) in &items {
            let mut named = Vec::new();
            let fits = match item {
                // A trait object; its methods are not among the fields.
                Item::Interface(i) if i.objects.is_some() => false,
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
        let mut types = JsonTypes {
            refused,
            reads: JsonReads::default(),
        };
        let mut reads = JsonReads::default();
        for read in &program.json_reads {
            if types.holds(&read.ty) && has_object(&read.ty, &items) {
                let kind = if read.keys_unseen {
                    &mut reads.declared
                } else {
                    &mut reads.whole
                };
                kind.insert(on_a_line(&written(&read.ty)));
            }
        }
        // Two types of one name in two files: the check that loses nothing.
        reads.declared.retain(|name| !reads.whole.contains(name));
        types.reads = reads;
        (types.reads != JsonReads::default()).then_some(types)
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

/// The text of a type for the line of the prompt that names it between
/// backticks: a text type of the program may hold a backtick, or characters
/// that end or turn the line.
pub(super) fn on_a_line(text: &str) -> String {
    escape_controls(text).replace('`', "\\u{60}")
}

/// `ty` as TypeScript writes it; of an object type without a name only the
/// field names.
fn written(ty: &Type) -> String {
    let all = |types: &[Type], between: &str| {
        let parts: Vec<String> = types.iter().map(written).collect();
        parts.join(between)
    };
    match ty {
        Type::Named { name, args, .. } if args.is_empty() => name.clone(),
        Type::Named { name, args, .. } => format!("{name}<{}>", all(args, ", ")),
        Type::TypeParam { name } => name.clone(),
        Type::Array { element } => match **element {
            Type::Union { .. } | Type::Intersection { .. } => format!("({})[]", written(element)),
            _ => format!("{}[]", written(element)),
        },
        Type::Record { key, value } => format!("Record<{}, {}>", written(key), written(value)),
        Type::Tuple { elements } => format!("[{}]", all(elements, ", ")),
        Type::Union { types } => all(types, " | "),
        Type::Intersection { types } => all(types, " & "),
        Type::Object { fields } => {
            let names: Vec<&str> = fields.iter().map(|f| f.name.as_str()).collect();
            format!("{{ {} }}", names.join(", "))
        }
        Type::Literal { value } => value.to_string(),
        other => super::types::describe(other),
    }
}

/// Whether an object with fields is somewhere in `ty`.
fn has_object(ty: &Type, items: &BTreeMap<Key, (&str, &Item)>) -> bool {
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
                        Some((_, Item::Interface(i))) if !i.fields.is_empty() => return true,
                        Some((_, Item::TypeAlias(a))) => pending.push(&a.ty),
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `const Status = { .. } as const` next to `type Status = ..`: JSON can
    /// give the type, and what holds it, whichever of the two comes first.
    #[test]
    fn a_constant_does_not_hide_the_type_of_its_name() {
        let named = |name: &str| serde_json::json!({"kind": "named", "name": name, "file": "a.ts", "args": []});
        let snippet =
            serde_json::json!({"span": {"line": 1, "column": 1, "end_line": 1}, "source": ""});
        let constant = serde_json::json!({
            "item": "const", "name": "Status", "exported": false, "literal": null, "mutated": false,
            "ty": {"kind": "object", "fields": []}, "snippet": snippet
        });
        let alias = |ty: serde_json::Value| {
            serde_json::json!({
                "item": "type_alias", "name": "Status", "exported": false, "type_params": [],
                "ty": ty, "snippet": snippet
            })
        };
        let task = serde_json::json!({
            "item": "interface", "name": "Task", "exported": false, "type_params": [], "snippet": snippet,
            "fields": [{"name": "status", "ty": named("Status"), "optional": false, "readonly": false}]
        });
        let reads = |items: Vec<serde_json::Value>| {
            let program = serde_json::json!({
                "schema_version": 2, "lang": "typescript", "frontend": "typescript 6.0.3",
                "modules": [{"file": "a.ts", "imports": [], "items": items, "statements": []}],
                "unsupported": [],
                "json_reads": [{"file": "a.ts", "line": 1, "ty": named("Task")}]
            });
            let program = Program::from_json(&program.to_string()).unwrap();
            let types = JsonTypes::of(&program)?;
            assert!(types.refused.is_empty(), "{:?}", types.refused);
            Some(types.reads.whole.into_iter().collect::<Vec<_>>())
        };
        let open = alias(serde_json::json!({"kind": "literal", "value": "open"}));
        let task_is_read = Some(vec!["Task".to_string()]);
        assert_eq!(
            reads(vec![constant.clone(), open.clone(), task.clone()]),
            task_is_read
        );
        assert_eq!(
            reads(vec![open, constant.clone(), task.clone()]),
            task_is_read
        );
        // A type JSON cannot give is refused with a constant of its name too.
        let big = alias(serde_json::json!({"kind": "bigint"}));
        assert_eq!(reads(vec![constant, big, task]), None);
    }
}
