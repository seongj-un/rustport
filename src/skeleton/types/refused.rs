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

use super::traits::TraitName;
use super::{Decl, DeclBody, DeclKind, Types, on_the_way};
use crate::ir::Item;

/// How many times the declarations of a program are made again without the
/// refused ones. Once is enough for all we know: whatever names a refused
/// type is refused with it. But if a rule ever judges a type by what was
/// declared before it, a program can have one more refused each time, and
/// takes the square of its size (issue #227: 6 s for 50 KB).
pub(super) const ROUNDS: usize = 8;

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
        enum Place<'d> {
            Field(&'d str),
            Alias,
            /// The interface of this name, whose trait the type is a class of.
            Trait(&'d str),
            /// In what the trait of an interface asks for.
            Member(&'d TraitName),
        }
        type User<'d> = ((&'d str, &'d str), Place<'d>);
        let texts: Vec<(&str, &Decl, Vec<Text>)> = (self.decls.iter())
            .flat_map(|(module, all)| all.iter().map(move |d| (module.as_str(), d, d.texts())))
            .collect();
        let mut users: BTreeMap<(&str, &str), Vec<User>> = BTreeMap::new();
        for (module, decl, texts) in &texts {
            for (field, code) in texts {
                for held in named_in(code, module) {
                    let param = held.0 == *module && decl.type_params.iter().any(|p| p == held.1);
                    if !param {
                        let place = field.map_or(Place::Alias, Place::Field);
                        let user = ((*module, decl.name.as_str()), place);
                        users.entry(held).or_default().push(user);
                    }
                }
            }
        }
        // A trait needs each of its classes and each type in its members:
        // the rules refuse one without ([`Types::close_traits`]), but only
        // the next time around, and of classes that hold an object of each
        // other's interface, or interfaces with methods that take one of the
        // next, that was one more round each (issue #227, review of PR #399).
        for named in &self.trait_names {
            for held in named_in(&named.text, &named.module) {
                let user = (named.of.0.as_str(), named.of.1.as_str());
                let user = (user, Place::Member(named));
                users.entry(held).or_default().push(user);
            }
        }
        for (key, declared) in &self.declared {
            let Some((_, Item::Interface(i))) = self.items.get(&(key.0.as_str(), key.1.as_str()))
            else {
                continue;
            };
            for class in i.objects.iter().flat_map(|objects| &objects.classes) {
                let class = (class.file.clone(), class.name.clone());
                if let Some(class) = self.declared.get(&class) {
                    let user = (
                        (declared.module.as_str(), declared.name.as_str()),
                        Place::Trait(&i.name),
                    );
                    users
                        .entry((class.module.as_str(), class.name.as_str()))
                        .or_default()
                        .push(user);
                }
            }
        }
        // An error class is without the field of a class above it whose type
        // is refused, not refused with it (issue #388): the next time around.
        let above = |user: &(&str, &str), field: &str| {
            let fields = self.class_fields.get(&(user.0.into(), user.1.into()));
            let mut fields = fields.into_iter().flatten();
            fields.any(|f| f.above && f.ts_name == field)
        };
        let mut again = self.left_behind;
        while let Some(held) = open.pop_front() {
            for (user, place) in users.remove(&held).unwrap_or_default() {
                if reasons.contains_key(&user) {
                    continue;
                }
                if let Place::Field(field) = place
                    && above(&user, field)
                {
                    again = true;
                    continue;
                }
                let reason = &reasons[&held];
                let reason = match (place, items.get(&user)) {
                    (Place::Field(field), _) => on_the_way(&format!("필드 {field}"), reason),
                    (Place::Trait(name), _) => {
                        let class = items.get(&held).map_or("", |((_, class), _)| class);
                        on_the_way(&format!("interface {name}: 클래스 {class}"), reason)
                    }
                    (Place::Member(named), _) => named.reason(reason),
                    (Place::Alias, Some(((_, alias), _))) => {
                        on_the_way(&format!("타입 {alias}"), reason)
                    }
                    (Place::Alias, None) => unreachable!("an alias is an item"),
                };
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

    /// Refuses every item that is not refused yet, after the declarations
    /// were made again `rounds` times ([`Types::declare_within`]).
    pub(super) fn refuse_the_rest(&self, refused: &mut Refused, rounds: usize) {
        for (key, declared) in &self.declared {
            refused.entry(key.clone()).or_insert_with(|| {
                let reason =
                    format!("거절한 타입을 빼고 다시 선언한 횟수가 너무 많습니다({rounds}번까지)");
                (declared.kind.clone(), reason)
            });
        }
    }

    /// Forgets every declaration; `refused` have theirs already. Each time
    /// around refuses an item that was not refused before (what is refused
    /// from the start leaves nothing behind), so this ends.
    pub(super) fn start_over(&mut self, mut refused: Refused) {
        self.decls.clear();
        self.anon.clear();
        self.unnamed_bytes = 0;
        self.unnamed_text = 0;
        self.unnamed_full = None;
        self.trait_names.clear();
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
