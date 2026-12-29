//! Type parameters nothing in the type uses (`class Event(Generic[T]):
//! name: str`, `class Parser<T> { source: string; parse(): T }`). The
//! source languages do not mind; rustc refuses a struct or an enum with one
//! (E0392) and an alias (E0091), and one such type failed the whole crate.
//!
//! A struct gets a field of `PhantomData` for them: it takes no room and is
//! not in the JSON. (Leaving the parameter out would do for the struct, not
//! for its methods: `impl<T> Parser` is E0207.) An enum and an alias have no
//! place for a field and are refused with the reason.

use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use super::refused::named_in;
use super::{Decl, DeclBody, FieldCode, RTy, Types, names, params_shown};

/// The field's name, numbered when the type has one of the name.
const FIELD: &str = "unused_params";

/// A type parameter: the number of its declaration, and its position there.
type Param = (usize, usize);

/// The generic declarations of the program, and which of their type
/// parameters they use, as rustc sees it: one handed to another type is
/// used when that type uses its own, so `interface Chain<T> { next:
/// Chain<T> | null }` does not use `T`.
struct Uses<'d> {
    /// Each with its module and its place in the module's list.
    decls: Vec<(&'d str, usize, &'d Decl)>,
    used: Vec<Vec<bool>>,
    /// How many parameters of other declarations must be used before a
    /// parameter is, once per place it is in, and which places wait for a
    /// parameter. Each place is looked at once, so types that name each
    /// other in both directions take one pass, not one per type.
    places: Vec<(usize, Param)>,
    waiting: BTreeMap<Param, Vec<usize>>,
}

impl<'d> Uses<'d> {
    fn new(decls: &'d BTreeMap<String, Vec<Decl>>) -> Uses<'d> {
        let decls: Vec<(&str, usize, &Decl)> = (decls.iter())
            .flat_map(|(module, all)| all.iter().enumerate().map(move |(i, d)| (module, i, d)))
            .filter(|(_, _, decl)| !decl.type_params.is_empty())
            .map(|(module, i, decl)| (module.as_str(), i, decl))
            .collect();
        let numbers: BTreeMap<(&str, &str), usize> = (decls.iter().enumerate())
            .map(|(number, (module, _, decl))| ((*module, decl.name.as_str()), number))
            .collect();
        let used = (decls.iter())
            .map(|(_, _, decl)| vec![false; decl.type_params.len()])
            .collect();
        let mut uses = Uses {
            decls,
            used,
            places: Vec::new(),
            waiting: BTreeMap::new(),
        };
        let mut found = Vec::new();
        for number in 0..uses.decls.len() {
            uses.read(number, &numbers, &mut found);
        }
        uses.follow(found);
        uses
    }

    /// Notes every place a parameter of the declaration `number` is in;
    /// one that hands it to no other declaration goes to `found`.
    fn read(
        &mut self,
        number: usize,
        numbers: &BTreeMap<(&str, &str), usize>,
        found: &mut Vec<Param>,
    ) {
        let (module, _, decl) = self.decls[number];
        let positions: BTreeMap<&str, usize> = (decl.type_params.iter().enumerate())
            .map(|(position, param)| (param.as_str(), position))
            .collect();
        // The types left to read, with the parameters each is handed to:
        // the ones of a tuple share those of the tuple (issue #200).
        let mut open: Vec<(&RTy, Rc<[Param]>)> = (decl.held().into_iter())
            .map(|ty| (ty, Rc::default()))
            .collect();
        let mut seen = BTreeSet::new();
        while let Some((ty, way)) = open.pop() {
            let names: Vec<&str> = match ty {
                RTy::Param(name) => vec![name],
                // Text already: every name in it.
                RTy::Fn(args, ret) => (args.iter().chain([ret]))
                    .flat_map(|text| named_in(text, module).map(|(_, name)| name))
                    .collect(),
                RTy::Vec(t) | RTy::Set(t) | RTy::Option(t, _) | RTy::Boxed(t) => {
                    open.push((t, way));
                    continue;
                }
                RTy::Map(k, v) | RTy::Counter(k, v) | RTy::DefaultDict(k, v) => {
                    open.extend([(&**k, way.clone()), (&**v, way)]);
                    continue;
                }
                RTy::Tuple(ts) => {
                    open.extend(ts.iter().map(|t| (t, way.clone())));
                    continue;
                }
                RTy::Named { path, args, .. } => {
                    let of = named_in(path, module).next();
                    let of = of.and_then(|name| numbers.get(&name)).copied();
                    for (position, arg) in args.iter().enumerate() {
                        let to = of.filter(|of| position < self.used[*of].len());
                        let way = match to {
                            Some(of) => way.iter().copied().chain([(of, position)]).collect(),
                            None => way.clone(),
                        };
                        open.push((arg, way));
                    }
                    continue;
                }
                _ => continue,
            };
            for position in names.iter().filter_map(|name| positions.get(name)) {
                let param = (number, *position);
                if !seen.insert((*position, way.clone())) {
                    continue;
                }
                if way.is_empty() {
                    found.push(param);
                }
                for through in way.iter() {
                    let waiting = self.waiting.entry(*through).or_default();
                    waiting.push(self.places.len());
                }
                self.places.push((way.len(), param));
            }
        }
    }

    /// Marks the parameters `found` as used, and those that waited for them.
    fn follow(&mut self, mut found: Vec<Param>) {
        while let Some((number, position)) = found.pop() {
            if std::mem::replace(&mut self.used[number][position], true) {
                continue;
            }
            for place in (self.waiting.remove(&(number, position))).unwrap_or_default() {
                let (left, param) = &mut self.places[place];
                *left -= 1;
                if *left == 0 {
                    found.push(*param);
                }
            }
        }
    }

    /// The parameters nothing uses in the declarations `of` picks.
    fn unused(&self, of: impl Fn(&DeclBody) -> bool) -> Vec<Param> {
        (self.decls.iter().zip(&self.used).enumerate())
            .filter(|(_, ((_, _, decl), _))| of(&decl.body))
            .flat_map(|(number, (_, used))| {
                let unused = used.iter().enumerate().filter(|(_, used)| !**used);
                unused.map(move |(position, _)| (number, position))
            })
            .collect()
    }
}

/// By module and place in its list, the names of the unused parameters.
type Unused = BTreeMap<(String, usize), Vec<String>>;

impl Types<'_> {
    /// The parameters nothing uses: of the structs, and of the enums and
    /// aliases once every struct uses its own, by its new field if by
    /// nothing else (`type Again<T> = Event<T>` is fine then).
    fn unused_params(&self) -> (Unused, Unused) {
        let mut uses = Uses::new(&self.decls);
        let is_struct = |body: &DeclBody| matches!(body, DeclBody::Struct { .. });
        let by_place = |uses: &Uses, params: &[Param]| {
            let mut places = Unused::new();
            for (number, position) in params {
                let (module, i, decl) = uses.decls[*number];
                let names = places.entry((module.to_string(), i)).or_default();
                names.push(decl.type_params[*position].clone());
            }
            places
        };
        let of_structs = uses.unused(is_struct);
        let structs = by_place(&uses, &of_structs);
        uses.follow(of_structs);
        let others = by_place(&uses, &uses.unused(|body| !is_struct(body)));
        (structs, others)
    }

    /// Gives every struct with parameters it does not use its field, and
    /// returns the enums and aliases with some, each as (Rust module, Rust
    /// name) and the reason to refuse it.
    pub(super) fn close_unused_params(&mut self) -> Vec<((String, String), String)> {
        let (structs, others) = self.unused_params();
        for ((module, i), unused) in structs {
            let decl = &mut self.decls.get_mut(&module).expect("present")[i];
            let DeclBody::Struct { fields, .. } = &mut decl.body else {
                unreachable!("only structs are among them")
            };
            let shown = unused.join(", ");
            let params = if unused.len() == 1 {
                shown
            } else {
                format!("({shown})")
            };
            let rust_name =
                names::unique(FIELD.into(), |n| fields.iter().any(|f| f.rust_name == n));
            fields.push(FieldCode {
                ts_name: "(unused type parameters)".into(),
                rust_name: rust_name.clone(),
                ty: RTy::Runtime {
                    path: format!("std::marker::PhantomData<{params}>"),
                    copy: true,
                    plain: true,
                    hashable: true,
                    stateful: false,
                },
                skip_none: false,
                skip: true,
            });
            (self.phantoms).insert((module, decl.name.clone()), rust_name);
        }
        (others.into_iter())
            .map(|((module, i), unused)| {
                let name = self.decls[&module][i].name.clone();
                let reason = format!("쓰지 않는 타입 매개변수 {}", params_shown(&unused));
                ((module, name), reason)
            })
            .collect()
    }
}
