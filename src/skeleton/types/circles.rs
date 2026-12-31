//! Types that hold themselves (issue #154): trees, linked lists, and
//! aliases of themselves. In the source languages a value holds another by
//! reference, so `interface Tree { left: Tree | null }` is a type like any
//! other; in Rust a struct that holds itself by value has no size (E0072)
//! and an alias cannot name itself (E0391), and one such type failed the
//! whole crate.
//!
//! - A struct or an enum on a circle of types that hold each other by value
//!   gets a `Box` around every field that leads to a type of its own circle
//!   ([`Types::close_circles`]). Every such field, not the fewest that
//!   would do: which ones do depends on where the walk begins, so a type
//!   added elsewhere in the program would move the `Box` to another field.
//! - An alias on a circle of aliases becomes a struct around its type
//!   ([`aliases_of_themselves`]).
//!
//! `Vec`, maps, sets and `Rc` keep what they hold on the heap: a circle
//! through one has a size and stays as it is. Everything here is one or a
//! few walks over what the types name, and none goes down the stack per
//! type.

use std::collections::{BTreeMap, BTreeSet};

use super::{Decl, DeclBody, FieldCode, RTy, Types};
use crate::ir::{Item, Program, Type};

/// The aliases, by (file, name), that become a struct of their own: the
/// type of one names the alias again, itself or through other aliases,
/// with no struct or enum on the way (`type Nest = Nest[]`; `type A = { [k:
/// string]: B }` and `type B = A[]`). An object type and an intersection
/// are structs, so nothing inside them is on such a way. An alias that is
/// only another name for the next one (`type A = B`) stays an alias: the
/// circle has another one that becomes a struct, or it has no type at all
/// ([`super::Pass::alias_end`]).
pub(super) fn aliases_of_themselves(program: &Program) -> BTreeSet<(&str, &str)> {
    let mut aliases = Vec::new();
    let mut numbers = BTreeMap::new();
    for module in &program.modules {
        for item in &module.items {
            if let Item::TypeAlias(alias) = item {
                let key = (module.file.as_str(), alias.name.as_str());
                numbers.entry(key).or_insert(aliases.len());
                aliases.push((key, &alias.ty));
            }
        }
    }
    let edges: Vec<Vec<usize>> = aliases
        .iter()
        .map(|(_, ty)| {
            named_in(ty)
                .iter()
                .filter_map(|key| numbers.get(key).copied())
                .collect()
        })
        .collect();
    let circle = circles(&edges);
    aliases
        .iter()
        .enumerate()
        .filter(|(i, (_, ty))| {
            !matches!(ty, Type::Named { args, .. } if args.is_empty())
                && edges[*i].iter().any(|to| circle[*to] == circle[*i])
        })
        .map(|(_, (key, _))| *key)
        .collect()
}

/// The declared types that the Rust text of `ty` names, by (file, name).
fn named_in(ty: &Type) -> Vec<(&str, &str)> {
    let mut found = Vec::new();
    let mut open = vec![ty];
    while let Some(ty) = open.pop() {
        match ty {
            Type::Named { name, file, args } => {
                found.push((file.as_str(), name.as_str()));
                open.extend(args);
            }
            Type::Array { element } | Type::Set { element } | Type::Generator { element } => {
                open.push(element);
            }
            Type::Map { key, value }
            | Type::Record { key, value }
            | Type::Counter { key, value }
            | Type::DefaultDict { key, value } => open.extend([&**key, &**value]),
            Type::Tuple { elements: types } | Type::Union { types } => open.extend(types),
            Type::Function {
                params, returns, ..
            } => {
                open.push(returns);
                open.extend(params.iter().map(|p| &p.ty));
            }
            _ => {}
        }
    }
    found
}

/// The circle of every node of a graph, as a number two nodes share when
/// each leads to the other (Tarjan's strongly connected components, with a
/// list for the stack).
fn circles(edges: &[Vec<usize>]) -> Vec<usize> {
    const NOT_YET: usize = usize::MAX;
    let mut reached = vec![NOT_YET; edges.len()];
    let mut earliest = vec![NOT_YET; edges.len()];
    let mut circle = vec![NOT_YET; edges.len()];
    let mut open = Vec::new();
    let (mut time, mut count) = (0, 0);
    for start in 0..edges.len() {
        if reached[start] != NOT_YET {
            continue;
        }
        let mut way = vec![(start, 0)];
        while let Some((node, edge)) = way.last_mut() {
            let node = *node;
            if reached[node] == NOT_YET {
                (reached[node], earliest[node]) = (time, time);
                time += 1;
                open.push(node);
            }
            if let Some(&to) = edges[node].get(*edge) {
                *edge += 1;
                if reached[to] == NOT_YET {
                    way.push((to, 0));
                } else if circle[to] == NOT_YET {
                    earliest[node] = earliest[node].min(reached[to]);
                }
                continue;
            }
            way.pop();
            if let Some((before, _)) = way.last() {
                earliest[*before] = earliest[*before].min(earliest[node]);
            }
            if earliest[node] == reached[node] {
                while let Some(member) = open.pop() {
                    circle[member] = count;
                    if member == node {
                        break;
                    }
                }
                count += 1;
            }
        }
    }
    circle
}

impl Decl {
    /// The types it holds, in the order [`Decl::held_mut`] gives them.
    pub(super) fn held(&self) -> Vec<&RTy> {
        match &self.body {
            DeclBody::Text(_) => Vec::new(),
            DeclBody::Alias(ty) | DeclBody::Wrapper { ty, .. } => vec![ty],
            DeclBody::Struct { fields, .. } => fields.iter().map(|f| &f.ty).collect(),
            DeclBody::Tagged { variants, .. } => variants
                .iter()
                .flat_map(|v| v.fields.iter().map(|f| &f.ty))
                .collect(),
        }
    }

    /// The fields that can take a `Box`, each with its name in the source
    /// (`left` of `Node`, and of each variant of the union `Expr`); `None`
    /// for the type of an alias (`type Pair = [number, Pair | null]`),
    /// which has no field. An alias that stays one has none: every circle
    /// has a struct or an enum too.
    ///
    /// The name a note shows ([`field_shown`]) is not made here: with the
    /// name of the type in front of every field, a type with a name of 60
    /// KB and 2000 fields held 120 MB of names for a note that shows six
    /// (issue #200).
    fn held_mut(&mut self) -> Vec<(Option<&str>, &mut RTy)> {
        fn named(fields: &mut [FieldCode]) -> Vec<(Option<&str>, &mut RTy)> {
            fields
                .iter_mut()
                .map(|f| (Some(f.ts_name.as_str()), &mut f.ty))
                .collect()
        }
        match &mut self.body {
            DeclBody::Text(_) | DeclBody::Alias(_) => Vec::new(),
            DeclBody::Wrapper { ty, .. } => vec![(None, ty)],
            DeclBody::Struct { fields, .. } => named(fields),
            DeclBody::Tagged { variants, .. } => variants
                .iter_mut()
                .flat_map(|v| named(&mut v.fields))
                .collect(),
        }
    }
}

/// `T` as `Box<T>`, `Option<T>` as `Option<Box<T>>`: an `Option` stays the
/// outermost, as the field's JSON and its default ask for.
fn boxed(ty: &mut RTy) {
    if let RTy::Option(inner, _) = ty {
        return boxed(inner);
    }
    let held = std::mem::replace(ty, RTy::Unit);
    *ty = RTy::Boxed(Box::new(held));
}

/// Every declaration of the program with a number, and what they hold.
/// `Exception` (`src/thrown.rs`), which holds every error class, is the
/// number after the last.
struct Held<'d> {
    decls: Vec<(&'d str, &'d Decl)>,
    /// By (Rust module, Rust name).
    numbers: BTreeMap<(&'d str, &'d str), usize>,
    /// Per declaration, whether a value of it holds one of each type
    /// parameter by value: `struct Pair<A, B> { a: A, b: Vec<B> }` is
    /// `[true, false]`.
    by_value: Vec<Vec<bool>>,
}

impl<'d> Held<'d> {
    fn new(decls: &'d BTreeMap<String, Vec<Decl>>) -> Held<'d> {
        let decls: Vec<(&str, &Decl)> = decls
            .iter()
            .flat_map(|(module, all)| all.iter().map(|decl| (module.as_str(), decl)))
            .collect();
        let numbers = decls
            .iter()
            .enumerate()
            .filter(|(_, (_, decl))| !decl.name.is_empty())
            .map(|(i, (module, decl))| ((*module, decl.name.as_str()), i))
            .collect();
        let by_value = decls
            .iter()
            .map(|(_, decl)| vec![false; decl.type_params.len()])
            .collect();
        let mut held = Held {
            decls,
            numbers,
            by_value,
        };
        held.find_by_value();
        held
    }

    /// Fills [`Held::by_value`]. What a declaration says about its own
    /// parameter depends on the types it hands it to: in `struct Way<T> {
    /// next: Option<Link<T>> }` a value holds a `T` once `Link` is known to
    /// hold its own. Each such step waits for the parameters it depends on
    /// and is taken once, when the last of them is found.
    fn find_by_value(&mut self) {
        type Param = (usize, usize);
        let mut steps: Vec<(usize, Param)> = Vec::new();
        let mut waiting: BTreeMap<Param, Vec<usize>> = BTreeMap::new();
        let mut found: Vec<Param> = Vec::new();
        for (i, (module, decl)) in self.decls.iter().enumerate() {
            if decl.type_params.is_empty() {
                continue;
            }
            let positions: BTreeMap<&str, usize> = (decl.type_params.iter())
                .enumerate()
                .map(|(position, param)| (param.as_str(), position))
                .collect();
            let mut ways = BTreeSet::new();
            for ty in decl.held() {
                self.ways_to_params(ty, module, &mut Vec::new(), &mut ways);
            }
            for (param, way) in ways {
                let Some(&position) = positions.get(param) else {
                    continue;
                };
                if way.is_empty() {
                    found.push((i, position));
                }
                for through in &way {
                    waiting.entry(*through).or_default().push(steps.len());
                }
                steps.push((way.len(), (i, position)));
            }
        }
        while let Some((decl, position)) = found.pop() {
            if std::mem::replace(&mut self.by_value[decl][position], true) {
                continue;
            }
            for step in waiting.remove(&(decl, position)).unwrap_or_default() {
                let (left, param) = &mut steps[step];
                *left -= 1;
                if *left == 0 {
                    found.push(*param);
                }
            }
        }
    }

    /// Every type parameter in `ty` that a value of it may hold by value,
    /// with the parameters of other declarations it is handed to on the
    /// way: `T` in `One<Pair<T, f64>>` with `One`'s first and `Pair`'s
    /// first. Each way once: `One<[T, T, .. ]>` held it per `T` (issue
    /// #200).
    fn ways_to_params<'t>(
        &self,
        ty: &'t RTy,
        module: &str,
        way: &mut Vec<(usize, usize)>,
        ways: &mut BTreeSet<(&'t str, Vec<(usize, usize)>)>,
    ) {
        match ty {
            RTy::Option(t, _) => self.ways_to_params(t, module, way, ways),
            RTy::Tuple(ts) => {
                for t in ts {
                    self.ways_to_params(t, module, way, ways);
                }
            }
            RTy::Param(name) => {
                ways.insert((name, way.clone()));
            }
            RTy::Named { path, args, .. } => {
                if let Some(number) = self.number(path, module) {
                    let params = self.by_value[number].len();
                    for (position, arg) in args.iter().enumerate().take(params) {
                        way.push((number, position));
                        self.ways_to_params(arg, module, way, ways);
                        way.pop();
                    }
                }
            }
            _ => {}
        }
    }

    /// The number of the type `path` names in the code of `module`.
    fn number(&self, path: &str, module: &str) -> Option<usize> {
        let name = path.split('<').next().unwrap_or(path);
        let key = match name
            .strip_prefix("crate::")
            .and_then(|n| n.split_once("::"))
        {
            Some((module, name)) => (module, name),
            None => (module, name),
        };
        self.numbers.get(&key).copied()
    }

    /// The declarations a value of `ty`, in the code of `module`, holds by
    /// value.
    fn inside(&self, ty: &RTy, module: &str, types: &mut Vec<usize>) {
        match ty {
            RTy::Option(t, _) => self.inside(t, module, types),
            RTy::Tuple(ts) => {
                for t in ts {
                    self.inside(t, module, types);
                }
            }
            RTy::Exception => types.push(self.decls.len()),
            RTy::Named { path, args, .. } => {
                if let Some(number) = self.number(path, module) {
                    types.push(number);
                    for (arg, by_value) in args.iter().zip(&self.by_value[number]) {
                        if *by_value {
                            self.inside(arg, module, types);
                        }
                    }
                }
            }
            _ => {}
        }
    }

    /// The declarations `ty` names, wherever it holds them.
    fn anywhere(&self, ty: &RTy, module: &str, types: &mut Vec<usize>) {
        match ty {
            RTy::Vec(t) | RTy::Set(t) | RTy::Option(t, _) => self.anywhere(t, module, types),
            RTy::Map(k, v) | RTy::Counter(k, v) | RTy::DefaultDict(k, v) => {
                self.anywhere(k, module, types);
                self.anywhere(v, module, types);
            }
            RTy::Tuple(ts) => {
                for t in ts {
                    self.anywhere(t, module, types);
                }
            }
            RTy::Named { path, args, .. } => {
                types.extend(self.number(path, module));
                for arg in args {
                    self.anywhere(arg, module, types);
                }
            }
            _ => {}
        }
    }

    /// Per declaration, the ones it holds, by value or in an array, a map
    /// or a set.
    fn holds(&self) -> Vec<Vec<usize>> {
        (self.decls.iter())
            .map(|(module, decl)| {
                let mut types = Vec::new();
                for ty in decl.held() {
                    self.anywhere(ty, module, &mut types);
                }
                types
            })
            .collect()
    }

    /// How deep rustc may have to go to know what dropping a value drops:
    /// the most types inside each other, each struct and enum and what is
    /// around it in the field (`Option`, `Vec`, a tuple, a map). A circle
    /// counts with all of its types. `holds`: see [`Held::holds`].
    fn depth(&self, holds: &[Vec<usize>]) -> usize {
        fn layers(ty: &RTy) -> usize {
            let most = |types: &[RTy]| types.iter().map(layers).max().unwrap_or(0);
            match ty {
                RTy::Option(t, _) | RTy::Vec(t) | RTy::Set(t) => 1 + layers(t),
                RTy::Map(k, v) | RTy::Counter(k, v) | RTy::DefaultDict(k, v) => {
                    1 + layers(k).max(layers(v))
                }
                RTy::Tuple(ts) => 1 + most(ts),
                // The generic type and what it may put around its `T`.
                RTy::Named { args, .. } if !args.is_empty() => 2 + most(args),
                _ => 0,
            }
        }
        let circle = circles(holds);
        let count = circle.iter().max().map_or(0, |most| most + 1);
        let (mut own, mut below) = (vec![0; count], vec![0; count]);
        for ((_, decl), circle) in self.decls.iter().zip(&circle) {
            own[*circle] += 1 + decl.held().into_iter().map(layers).max().unwrap_or(0);
        }
        // `circles` numbers a circle after the ones it leads to.
        let mut order: Vec<usize> = (0..holds.len()).collect();
        order.sort_by_key(|i| circle[*i]);
        for i in order {
            for to in holds[i].iter().map(|to| circle[*to]) {
                if to != circle[i] {
                    below[circle[i]] = below[circle[i]].max(below[to] + own[to]);
                }
            }
        }
        (own.iter().zip(&below))
            .map(|(own, below)| own + below)
            .max()
            .unwrap_or(0)
    }

    /// The declarations that said they can derive `Debug`, `PartialEq` and
    /// `Serialize` and cannot: they hold one that cannot, which was still
    /// being declared when they asked it. `holds`: see [`Held::holds`].
    fn not_plain(&self, holds: &[Vec<usize>]) -> Vec<usize> {
        let mut users = vec![Vec::new(); self.decls.len()];
        for (i, types) in holds.iter().enumerate() {
            for held in types {
                users[*held].push(i);
            }
        }
        let mut plain: Vec<bool> = self.decls.iter().map(|(_, d)| d.plain).collect();
        let mut open: Vec<usize> = (0..plain.len()).filter(|i| !plain[*i]).collect();
        let mut found = Vec::new();
        while let Some(held) = open.pop() {
            for &user in &users[held] {
                if std::mem::replace(&mut plain[user], false) {
                    found.push(user);
                    open.push(user);
                }
            }
        }
        found
    }

    /// Per declaration with a field to put in a `Box`: its number, its
    /// circle and, for each of its [`Decl::held`] types, whether it is
    /// one. `errors`: the numbers of the error classes, which `Exception`
    /// holds.
    fn to_box(&self, errors: Vec<usize>) -> BTreeMap<usize, (usize, Vec<bool>)> {
        let held: Vec<Vec<Vec<usize>>> = self
            .decls
            .iter()
            .map(|(module, decl)| {
                (decl.held().into_iter())
                    .map(|ty| {
                        let mut types = Vec::new();
                        self.inside(ty, module, &mut types);
                        types
                    })
                    .collect()
            })
            .collect();
        let mut edges: Vec<Vec<usize>> = held.iter().map(|fields| fields.concat()).collect();
        edges.push(errors);
        let circle = circles(&edges);
        held.iter()
            .enumerate()
            .map(|(i, fields)| {
                let own = (fields.iter())
                    .map(|types| types.iter().any(|t| circle[*t] == circle[i]))
                    .collect::<Vec<bool>>();
                (i, (circle[i], own))
            })
            .filter(|(_, (_, own))| own.contains(&true))
            .collect()
    }
}

impl Types<'_> {
    /// What only shows once every type is declared: puts a `Box` around
    /// the fields that lead back to their own type by value, and takes the
    /// derives from the types that hold one without them on a circle.
    pub(super) fn close_circles(&mut self) {
        let mut decls = std::mem::take(&mut self.decls);
        let held = Held::new(&decls);
        let errors = self
            .error_classes
            .iter()
            .filter_map(|(module, name)| held.number(name, module))
            .collect();
        let mut to_box = held.to_box(errors);
        let holds = held.holds();
        self.depth = held.depth(&holds);
        let not_plain: BTreeSet<usize> = held.not_plain(&holds).into_iter().collect();
        if to_box.is_empty() && not_plain.is_empty() {
            self.decls = decls;
            return;
        }

        let mut plain_lost = BTreeSet::new();
        for i in &not_plain {
            let (module, decl) = held.decls[*i];
            plain_lost.insert((module.to_string(), decl.name.clone()));
        }
        // The source's names; a type without one has the name of its struct.
        let sources: BTreeMap<(&str, &str), &str> = (self.declared.iter())
            .map(|((_, source), d)| ((d.module.as_str(), d.name.as_str()), source.as_str()))
            .collect();
        // Per circle, in the order of its first declaration: the file, the
        // name of that declaration, the first fields ([`FIELDS_SHOWN`] of
        // them), how many fields there are and how many types have one.
        let mut notes: Vec<(String, String, Vec<String>, usize, usize)> = Vec::new();
        let mut note_of = BTreeMap::new();
        let files: BTreeMap<&str, &str> = (self.modules.iter())
            .map(|(file, module)| (module.as_str(), file.as_str()))
            .collect();
        let all = decls
            .iter_mut()
            .flat_map(|(module, all)| all.iter_mut().map(move |decl| (module, decl)));
        for (i, (module, decl)) in all.enumerate() {
            decl.plain &= !not_plain.contains(&i);
            let Some((circle, fields)) = to_box.remove(&i) else {
                continue;
            };
            let source = sources.get(&(module.as_str(), decl.name.as_str()));
            let source = source.map_or_else(|| decl.name.clone(), |s| s.to_string());
            let note = *note_of.entry(circle).or_insert_with(|| {
                let file = files.get(module.as_str()).copied().unwrap_or(module);
                notes.push((file.to_string(), source.clone(), Vec::new(), 0, 0));
                notes.len() - 1
            });
            // The constructors the rules write take the fields' types.
            let class = (module.clone(), decl.name.clone());
            if let Some(class) = self.class_fields.get_mut(&class) {
                for (field, own) in class.iter_mut().zip(&fields) {
                    if *own {
                        boxed(&mut field.ty);
                    }
                }
            }
            let mut shown = BTreeSet::new();
            let (_, _, first, count, types) = &mut notes[note];
            for ((name, ty), own) in decl.held_mut().into_iter().zip(fields) {
                if own {
                    boxed(ty);
                    if shown.insert(name) {
                        *count += 1;
                        if first.len() < FIELDS_SHOWN {
                            first.push(field_shown(&source, name));
                        }
                    }
                }
            }
            // An alias on the circle has no field.
            *types += usize::from(!shown.is_empty());
        }
        self.decls = decls;
        for (file, name, first, count, types) in &notes {
            self.boxed
                .push(circle_note(file, name, first, *count, *types));
        }
        if !notes.is_empty() {
            self.boxed.push(OWNED_NOTE.to_string());
        }

        let lost = |module: &str, ty: &mut RTy| {
            if let RTy::Named { path, plain, .. } = ty {
                let name = path.split('<').next().unwrap_or(path);
                *plain &= !plain_lost.contains(&(module.to_string(), name.to_string()));
            }
        };
        for declared in self.declared.values_mut() {
            if let Some(Ok(ty)) = &mut declared.result {
                lost(&declared.module, ty);
            }
        }
        for ((module, _), (ty, _)) in &mut self.anon {
            lost(module, ty);
        }
    }
}

/// What a `Box` changes, once after the notes on the circles: in the
/// source languages two holders can share one node.
pub(in crate::skeleton) const OWNED_NOTE: &str = "원본에서 한 노드를 두 곳이 가리키면(부모를 가리키는 필드, 이중 연결 리스트) Rust에서는 저마다의 사본이 되어 한쪽을 바꿔도 다른 쪽에 보이지 않습니다. 위 필드에 그런 노드가 있으면 결과가 달라질 수 있으니 확인하세요";

/// How many of the fields with a `Box` the note on a circle names.
const FIELDS_SHOWN: usize = 6;

/// A field with a `Box` as a note shows it: the name in the source after
/// `owner`, the source's name of its type (`Node.left`; `Expr.left` for each
/// variant of a union), and `owner` alone for the type of an alias (`Pair`).
fn field_shown(owner: &str, field: Option<&str>) -> String {
    match field {
        Some(field) => format!("{owner}.{field}"),
        None => owner.to_string(),
    }
}

/// The note on a circle of types: the fields that got a `Box`, the `first`
/// of `count` by name. With one per type a value is a list, and dropping or
/// copying a long one takes more stack than a program has (measured in
/// docs/convert.md).
fn circle_note(file: &str, name: &str, first: &[String], count: usize, types: usize) -> String {
    let mut shown = first.join(", ");
    if count > first.len() {
        shown.push_str(&format!(" 외 {}개", count - first.len()));
    }
    if count == types {
        shown.push_str(
            ". 1만 개 넘게 이으면 버리거나 복사할 때 스택이 모자라 프로그램이 멈출 수 있습니다",
        );
    }
    format!(
        "{file}: {name}: 자기 자신을 담는 타입이라 Box(값을 힙에 따로 두는 Rust 타입)에 담은 필드: {shown}"
    )
}

#[cfg(test)]
mod tests {
    use super::circles;

    /// The nodes of `edges` that share a circle, each circle once.
    fn groups(edges: &[&[usize]]) -> Vec<Vec<usize>> {
        let edges: Vec<Vec<usize>> = edges.iter().map(|e| e.to_vec()).collect();
        let circle = circles(&edges);
        let mut groups = vec![Vec::new(); circle.iter().max().map_or(0, |most| most + 1)];
        for (node, circle) in circle.into_iter().enumerate() {
            groups[circle].push(node);
        }
        groups.sort();
        groups
    }

    #[test]
    fn nodes_that_lead_to_each_other_share_a_circle() {
        assert_eq!(groups(&[]), Vec::<Vec<usize>>::new());
        assert_eq!(groups(&[&[0]]), [[0]]);
        // One way only, and past a node that is done already.
        assert_eq!(groups(&[&[1, 2], &[2], &[]]), [[0], [1], [2]]);
        // Two circles joined one way, one of them of two ways round.
        assert_eq!(
            groups(&[&[1], &[2, 0], &[0, 3], &[4], &[3], &[0]]),
            [vec![0, 1, 2], vec![3, 4], vec![5]]
        );
    }

    /// A chain that closes at its far end, longer than a stack of calls:
    /// this test's thread has 2 MiB.
    #[test]
    fn a_long_circle_stays_off_the_stack() {
        let n = 200_000;
        let mut edges: Vec<Vec<usize>> = (1..n).map(|i| vec![i]).collect();
        edges.push(vec![1]);
        let circle = circles(&edges);
        assert!(circle[1..].iter().all(|c| *c == circle[1]));
        assert_ne!(circle[0], circle[1]);
    }
}
