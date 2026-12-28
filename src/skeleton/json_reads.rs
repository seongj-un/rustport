//! Which types of a TypeScript program a `JSON.parse` result can become
//! (issue #189). JavaScript keeps the parsed object as it was read, a
//! struct only the fields it declares. Where the program could show the
//! difference, the runtime's `json_as` stops when there is one; where it
//! only reads fields, `json_as_declared` lets undeclared keys go. For both
//! the types derive `serde::Deserialize`, only in a program that reads JSON
//! into an object type: every other skeleton stays as it was.

use std::collections::btree_map::Entry;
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
/// that hold a `Map`, a `Date`, a function, a union with an [`OtherTag`] or
/// another such type.
pub(super) struct JsonTypes<'p> {
    refused: BTreeMap<Key<'p>, Refused>,
    pub(super) reads: JsonReads,
}

/// Why JSON cannot give a type: the [`OtherTag`] in it, `None` for the rest.
type Refused = Option<String>;

/// The field that tells the members of a union apart when its values are
/// booleans or numbers (issue #162): the enum's JSON is written by hand, for
/// serde knows only a tag that is a string, and nothing reads it.
pub(super) type OtherTag<'a, 't> = &'a dyn Fn(&'t [Type]) -> Option<String>;

impl<'p> JsonTypes<'p> {
    /// `None` when no value of unknown type becomes an object type JSON can
    /// give (or a type parameter: the caller of a generic reader names it).
    /// Each read that is left out for an [`OtherTag`] goes to `notes`.
    pub(super) fn of(
        program: &'p Program,
        tag: OtherTag<'_, 'p>,
        notes: &mut Vec<String>,
    ) -> Option<JsonTypes<'p>> {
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
            let fits = match *item {
                // A trait object; its methods are not among the fields.
                Item::Interface(i) if i.objects.is_some() => Err(None),
                Item::Interface(i) => {
                    (i.fields.iter()).try_for_each(|f| parts(&f.ty, &mut named, tag))
                }
                Item::TypeAlias(a) => parts(&a.ty, &mut named, tag),
                _ => Err(None),
            };
            if let Err(why) = fits {
                pending.push((*key, why));
            } else if named.iter().any(|n| !items.contains_key(n)) {
                pending.push((*key, None));
            }
            for n in named {
                holders.entry(n).or_default().push(*key);
            }
        }
        let mut refused = BTreeMap::new();
        while let Some((key, why)) = pending.pop() {
            if let Entry::Vacant(new) = refused.entry(key) {
                let holders = holders.get(&key).into_iter().flatten();
                pending.extend(holders.map(|holder| (*holder, why.clone())));
                new.insert(why);
            }
        }
        let mut types = JsonTypes {
            refused,
            reads: JsonReads::default(),
        };
        let mut reads = JsonReads::default();
        for read in &program.json_reads {
            let ty = on_a_line(&written(&read.ty));
            match types.check(&read.ty, tag) {
                Ok(()) if has_object(&read.ty, &items) => {
                    let kind = if read.keys_unseen {
                        &mut reads.declared
                    } else {
                        &mut reads.whole
                    };
                    kind.insert(ty);
                }
                Err(Some(tag)) => notes.push(format!(
                    "{}:{}: JSON에서 읽는 타입 {ty}: 판별 필드 {tag}의 값이 문자열이 아닌 유니언이 있어 js::json_as로 만들 수 없음",
                    read.file, read.line
                )),
                _ => {}
            }
        }
        // Two types of one name in two files: the check that loses nothing.
        reads.declared.retain(|name| !reads.whole.contains(name));
        types.reads = reads;
        (types.reads != JsonReads::default()).then_some(types)
    }

    /// Whether JSON can give every part of `ty`.
    pub(super) fn holds<'t>(&self, ty: &'t Type, tag: OtherTag<'_, 't>) -> bool {
        self.check(ty, tag).is_ok()
    }

    fn check<'t>(&self, ty: &'t Type, tag: OtherTag<'_, 't>) -> Result<(), Refused> {
        let mut named = Vec::new();
        parts(ty, &mut named, tag)?;
        match named.iter().find_map(|n| self.refused.get(n)) {
            Some(why) => Err(why.clone()),
            None => Ok(()),
        }
    }
}

/// Whether JSON can give `ty`, apart from the declared types in it, which
/// go to `named`.
fn parts<'t>(ty: &'t Type, named: &mut Vec<Key<'t>>, tag: OtherTag<'_, 't>) -> Result<(), Refused> {
    match ty {
        Type::Number
        | Type::String
        | Type::Boolean
        | Type::Null
        | Type::Undefined
        | Type::Unknown
        | Type::Any
        | Type::Literal { .. }
        | Type::TypeParam { .. } => Ok(()),
        Type::Array { element } => parts(element, named, tag),
        // The rules have no Rust type for a record with number keys.
        Type::Record { key, .. } if matches!(**key, Type::Number) => Err(None),
        Type::Record { key, value } => {
            parts(key, named, tag)?;
            parts(value, named, tag)
        }
        Type::Tuple { elements: types } | Type::Union { types } | Type::Intersection { types } => {
            if let Type::Union { types } = ty
                && let Some(tag) = tag(types)
            {
                return Err(Some(tag));
            }
            types.iter().try_for_each(|t| parts(t, named, tag))
        }
        Type::Object { fields } => (fields.iter()).try_for_each(|f| parts(&f.ty, named, tag)),
        Type::Named { name, file, args } => {
            named.push((file, name));
            args.iter().try_for_each(|a| parts(a, named, tag))
        }
        _ => Err(None),
    }
}

/// The text of a type for the line of the prompt that names it between
/// backticks: a text type of the program may hold a backtick, or characters
/// that end or turn the line.
fn on_a_line(text: &str) -> String {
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
