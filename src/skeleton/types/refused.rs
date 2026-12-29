//! What a refused declaration leaves behind (issue #150).
//!
//! The fields of a declaration are read one by one, and what they need is
//! written on the way: the struct of an unnamed type, with its name, and
//! any other declaration that is named. A later field the rules cannot
//! move refuses the declaration, and until then two things were kept:
//!
//! - its unnamed structs and their names: `interface Bad { q: { k: number
//!   }; b: bigint }` left `struct BadQ`, a later declaration whose unnamed
//!   type got that name took it, and one with another type got `BadQ2`;
//! - whatever named it while it was still being read: `interface Team {
//!   players: Player[]; extra: bigint }` declares `Player { team: Team |
//!   null }` before it is refused, and `struct Player` named a `Team` that
//!   is nowhere (E0425).
//!
//! So the declarations are made again without it: the refused ones, and
//! those whose code names one of them, straight or through others, are
//! refused from the start, each with its reason, and write nothing.

use std::collections::{BTreeMap, VecDeque};

use super::{Decl, DeclBody, DeclKind, Types, on_the_way};

/// The refused items by (file, name), with their reasons.
type Refused = BTreeMap<(String, String), (Option<DeclKind>, String)>;

/// The Rust text of a type a declaration holds, with the name of its field
/// in the program (`None` for an alias, which has no fields).
type Text<'d> = (Option<&'d str>, String);

/// The names of declared types in the Rust text of a type in the code of
/// `module`, each as (module, name). Read from the text, which holds every
/// one, those of a function type too.
///
/// What stands between two names is ASCII, so any other character is part
/// of one: `İTeam` is `I`, U+0307 and `Team` in Rust, and that mark is no
/// letter (issue #227).
pub(super) fn named_in<'t>(
    code: &'t str,
    module: &'t str,
) -> impl Iterator<Item = (&'t str, &'t str)> {
    code.split(|c: char| c.is_ascii() && !(c.is_ascii_alphanumeric() || c == '_' || c == ':'))
        .filter_map(move |path| match path.strip_prefix("crate::") {
            Some(path) => path.split_once("::"),
            None if path.is_empty() || path.contains(':') => None,
            None => Some((module, path)),
        })
}

impl Decl {
    /// The types it holds.
    fn texts(&self) -> Vec<Text<'_>> {
        match &self.body {
            DeclBody::Text(_) => Vec::new(),
            DeclBody::Alias(ty) | DeclBody::Wrapper { ty, .. } => vec![(None, ty.owned())],
            DeclBody::Struct { fields, .. } => (fields.iter())
                .map(|f| (Some(f.ts_name.as_str()), f.ty.owned()))
                .collect(),
            DeclBody::Tagged { variants, .. } => (variants.iter())
                .flat_map(|variant| &variant.fields)
                .map(|f| (Some(f.ts_name.as_str()), f.ty.owned()))
                .collect(),
        }
    }
}

impl Types<'_> {
    /// The refused items and those whose code names one of them, when a
    /// refused one left something behind; `None` when the declarations can
    /// stay as they are. `written`: items to refuse that are written, by
    /// (Rust module, Rust name), with the reasons.
    pub(super) fn refused_to_take_back(
        &self,
        written: Vec<((String, String), String)>,
    ) -> Option<Refused> {
        // By (Rust module, Rust name): the item, and why it is refused.
        let mut items = BTreeMap::new();
        let mut reasons: BTreeMap<(&str, &str), String> = BTreeMap::new();
        let mut open = VecDeque::new();
        for (key, declared) in &self.declared {
            let name = (declared.module.as_str(), declared.name.as_str());
            items.insert(name, (key, &declared.kind));
            if let Some(Err(reason)) = &declared.result {
                reasons.insert(name, reason.clone());
                open.push_back(name);
            }
        }
        let refused = reasons.len();
        for ((module, name), reason) in &written {
            let name = (module.as_str(), name.as_str());
            reasons.insert(name, reason.clone());
            open.push_back(name);
        }
        if reasons.is_empty() {
            return None;
        }

        // Who names a type, and in which field first.
        type User<'d> = ((&'d str, &'d str), Option<&'d str>);
        let texts: Vec<(&str, &Decl, Vec<Text>)> = (self.decls.iter())
            .flat_map(|(module, all)| all.iter().map(move |d| (module.as_str(), d, d.texts())))
            .collect();
        let mut users: BTreeMap<(&str, &str), Vec<User>> = BTreeMap::new();
        for (module, decl, texts) in &texts {
            for (field, code) in texts {
                for held in named_in(code, module) {
                    let param = held.0 == *module && decl.type_params.iter().any(|p| p == held.1);
                    if !param {
                        let user = ((*module, decl.name.as_str()), *field);
                        users.entry(held).or_default().push(user);
                    }
                }
            }
        }
        // An error class is without the field of a class above it whose type
        // is refused, not refused with it (issue #388): the next time around.
        let above = |user: &(&str, &str), field: Option<&str>| {
            let fields = self.class_fields.get(&(user.0.into(), user.1.into()));
            let mut fields = fields.into_iter().flatten();
            fields.any(|f| f.above && Some(f.ts_name.as_str()) == field)
        };
        let mut again = self.left_behind;
        while let Some(held) = open.pop_front() {
            for (user, field) in users.remove(&held).unwrap_or_default() {
                if reasons.contains_key(&user) {
                    continue;
                }
                if above(&user, field) {
                    again = true;
                    continue;
                }
                let step = match (field, items.get(&user)) {
                    (Some(field), _) => format!("필드 {field}"),
                    (None, Some(((_, alias), _))) => format!("타입 {alias}"),
                    (None, None) => unreachable!("an alias is an item"),
                };
                let reason = on_the_way(&step, &reasons[&held]);
                reasons.insert(user, reason);
                open.push_back(user);
            }
        }
        if reasons.len() == refused && !again {
            return None;
        }

        let of_item = |(name, reason)| {
            let ((file, item), kind) = items.get(&name)?;
            Some(((file.clone(), item.clone()), ((*kind).clone(), reason)))
        };
        Some(reasons.into_iter().filter_map(of_item).collect())
    }

    /// Forgets every declaration; `refused` have theirs already. Each time
    /// around refuses an item that was not refused before (what is refused
    /// from the start leaves nothing behind), so this ends.
    pub(super) fn start_over(&mut self, mut refused: Refused) {
        self.decls.clear();
        self.anon.clear();
        self.unnamed_bytes = 0;
        self.error_classes.clear();
        self.class_fields.clear();
        self.runtime_bases.clear();
        self.inherited_bytes = 0;
        self.left_out.clear();
        self.phantoms.clear();
        self.left_behind = false;
        self.taken.clear();
        self.numbers = Default::default();
        for (key, declared) in &mut self.declared {
            (self.taken).insert((declared.module.clone(), declared.name.clone()));
            (declared.kind, declared.result) = match refused.remove(key) {
                Some((kind, reason)) => (kind, Some(Err(reason))),
                None => (None, None),
            };
        }
        // The parameters' names are taken again.
        self.name_params();
    }
}
