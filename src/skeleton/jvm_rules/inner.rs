//! Classes that use the type parameters around them: an inner class of a
//! generic class, and a class in a generic method.
//!
//! Java lets them (`class Chain<T> { class Node { T value; } }`), and the IR
//! says it as it is written. A Rust type has only parameters of its own, so
//! here each such class gets those it uses, and every type that names it the
//! arguments: the rules see `class Node<T>` and `Node<T> next`.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};

use crate::ir::{self, Function, Item, JvmKind, Program, Type, TypeBound};

use super::decls::has;
use super::source;

/// A type by its file and name.
type Name = (String, String);

/// Why a type that names an inner class cannot be written, with where.
pub(super) type Refused = Vec<(Name, String)>;

/// What a class takes from around it.
#[derive(Default, Clone)]
struct Around {
    /// The type parameters it can name, nearest first, with their bounds.
    visible: Vec<TypeBound>,
    /// Those it needs.
    used: BTreeSet<String>,
}

/// The program with every such class as a generic class of its own.
pub(super) fn generic(program: &Program) -> (Cow<'_, Program>, Refused) {
    let mut around: BTreeMap<Name, Around> = BTreeMap::new();
    let mut words: BTreeMap<Name, BTreeSet<&str>> = BTreeMap::new();
    for (file, item) in items(program) {
        let name = (file.to_string(), item.name().to_string());
        let visible = visible(program, item);
        if !visible.is_empty() {
            let snippet = match item {
                Item::Class(c) => &c.snippet.source,
                _ => continue,
            };
            let tokens = source::tokens(snippet, 1);
            words.insert(name.clone(), tokens.into_iter().map(|t| t.text).collect());
            around.insert(
                name,
                Around {
                    visible,
                    used: BTreeSet::new(),
                },
            );
        }
    }
    if around.is_empty() {
        return (Cow::Borrowed(program), Vec::new());
    }
    // A class also needs what the classes it names need, until nothing is
    // added.
    loop {
        let mut more: Vec<(Name, String)> = Vec::new();
        for (file, item) in items(program) {
            let name = (file.to_string(), item.name().to_string());
            let Some(own) = around.get(&name) else {
                continue;
            };
            let mut needs: BTreeSet<String> = words[&name].iter().map(|w| w.to_string()).collect();
            ir::each_type(item, &mut |ty| {
                if let Type::TypeParam { name } = ty {
                    needs.insert(name.clone());
                }
                if let Type::Named { name, file, .. } = ty
                    && let Some(other) = around.get(&(file.clone(), name.clone()))
                {
                    needs.extend(other.used.iter().cloned());
                }
            });
            for ((_, other), theirs) in &around {
                let simple = other.rsplit('.').next().unwrap_or(other);
                if words[&name].contains(simple.trim_start_matches(|c: char| c.is_ascii_digit())) {
                    needs.extend(theirs.used.iter().cloned());
                }
            }
            let jvm = item.jvm().filter(|j| j.holds_outer);
            let all = jvm.and_then(|j| j.outer.as_ref()).map(|o| {
                let own = find(program, &o.file, &o.name).map_or(&[][..], params);
                let theirs = around.get(&(o.file.clone(), o.name.clone()));
                (own, theirs.map(|t| t.used.clone()).unwrap_or_default())
            });
            for p in &own.visible {
                let of_outer = all
                    .as_ref()
                    .is_some_and(|(o, more)| o.contains(&p.name) || more.contains(&p.name));
                if (needs.contains(&p.name) || of_outer) && !own.used.contains(&p.name) {
                    more.push((name.clone(), p.name.clone()));
                }
            }
        }
        if more.is_empty() {
            break;
        }
        for (name, param) in more {
            around
                .get_mut(&name)
                .expect("one of them")
                .used
                .insert(param);
        }
    }
    let mut spelled = program.clone();
    let mut refused = Vec::new();
    for module in &mut spelled.modules {
        for item in &mut module.items {
            let name = (module.file.clone(), item.name().to_string());
            write(item, &name, &around, &mut refused);
        }
    }
    (Cow::Owned(spelled), refused)
}

fn items(program: &Program) -> impl Iterator<Item = (&str, &Item)> {
    let all = program.modules.iter();
    all.flat_map(|m| m.items.iter().map(|i| (m.file.as_str(), i)))
}

fn find<'p>(program: &'p Program, file: &str, name: &str) -> Option<&'p Item> {
    items(program)
        .find(|(f, i)| *f == file && i.name() == name)
        .map(|(_, i)| i)
}

fn params(item: &Item) -> &[String] {
    match item {
        Item::Class(c) => &c.type_params,
        Item::Interface(i) => &i.type_params,
        _ => &[],
    }
}

/// The type parameters that a class can name without declaring them.
fn visible(program: &Program, item: &Item) -> Vec<TypeBound> {
    let mut found: Vec<TypeBound> = Vec::new();
    let mut hidden: BTreeSet<String> = params(item).iter().cloned().collect();
    let mut item = item;
    while let Some(jvm) = item.jvm() {
        // A nested enum, record or interface, and a class with the word, is
        // static: it sees nothing around it.
        if jvm.kind != JvmKind::Class || has(&jvm.modifiers, "static") {
            break;
        }
        let Some(outer) = &jvm.outer else { break };
        let Some(above) = find(program, &outer.file, &outer.name) else {
            break;
        };
        let Some(theirs) = above.jvm() else { break };
        let mut add = |params: &[String], bounds: &[TypeBound]| {
            for p in params {
                if hidden.insert(p.clone()) {
                    let bounds = bounds
                        .iter()
                        .filter(|b| b.name == *p)
                        .flat_map(|b| b.bounds.clone());
                    found.push(TypeBound {
                        name: p.clone(),
                        bounds: bounds.collect(),
                    });
                }
            }
        };
        let methods = match above {
            Item::Class(c) => &c.methods[..],
            Item::Interface(i) => &i.methods,
            _ => &[],
        };
        let functions = methods
            .iter()
            .map(|m| &m.function)
            .chain(&theirs.constructors);
        let method = jvm.local.as_ref().and_then(|local| {
            functions
                .into_iter()
                .find(|f| f.jvm.as_ref().is_some_and(|j| j.signature == *local))
        });
        let mut of_a_static = false;
        if let Some(method) = method {
            let own = method.jvm.as_ref();
            add(&method.type_params, own.map_or(&[], |j| &j.type_bounds));
            of_a_static = own.is_some_and(|j| has(&j.modifiers, "static"));
        }
        if of_a_static {
            break;
        }
        add(params(above), &theirs.type_bounds);
        item = above;
    }
    found
}

/// Gives the class its parameters, and the types in it their arguments.
fn write(item: &mut Item, name: &Name, around: &BTreeMap<Name, Around>, refused: &mut Refused) {
    let mut scope: Vec<String> = params(item).to_vec();
    if let (Some(own), Item::Class(c)) = (around.get(name), &mut *item) {
        let used = own.visible.iter().filter(|p| own.used.contains(&p.name));
        for p in used {
            scope.push(p.name.clone());
            c.type_params.push(p.name.clone());
            if let Some(jvm) = c.jvm.as_mut().filter(|_| !p.bounds.is_empty()) {
                jvm.type_bounds.push(p.clone());
            }
        }
    }
    let mut outside = |ty: &mut Type, scope: &[String]| {
        let mut lost = None;
        change(ty, &mut |ty| {
            let Type::Named { name, file, args } = ty else {
                return;
            };
            let Some(theirs) = around.get(&(file.clone(), name.clone())) else {
                return;
            };
            for p in theirs
                .visible
                .iter()
                .filter(|p| theirs.used.contains(&p.name))
            {
                if !scope.contains(&p.name) {
                    lost = Some(name.clone());
                }
                args.push(Type::TypeParam {
                    name: p.name.clone(),
                });
            }
        });
        if let Some(lost) = lost {
            let reason = format!("the inner class {lost} named outside of its generic class");
            refused.push((name.clone(), reason));
        }
    };
    let (methods, jvm) = match item {
        Item::Class(c) => {
            c.extends.iter_mut().for_each(|ty| outside(ty, &scope));
            c.fields.iter_mut().for_each(|f| outside(&mut f.ty, &scope));
            (&mut c.methods, c.jvm.as_mut())
        }
        Item::Interface(i) => (&mut i.methods, i.jvm.as_mut()),
        _ => return,
    };
    let function = |f: &mut Function, outside: &mut dyn FnMut(&mut Type, &[String])| {
        let mut scope = scope.clone();
        scope.extend(f.type_params.iter().cloned());
        f.params.iter_mut().for_each(|p| outside(&mut p.ty, &scope));
        outside(&mut f.returns, &scope);
        let bounds = f.jvm.iter_mut().flat_map(|j| &mut j.type_bounds);
        bounds
            .flat_map(|b| &mut b.bounds)
            .for_each(|ty| outside(ty, &scope));
    };
    methods
        .iter_mut()
        .for_each(|m| function(&mut m.function, &mut outside));
    if let Some(jvm) = jvm {
        jvm.constructors
            .iter_mut()
            .for_each(|f| function(f, &mut outside));
        let types = jvm
            .implements
            .iter_mut()
            .chain(jvm.captures.iter_mut().map(|c| &mut c.ty));
        let types = types.chain(jvm.fields.iter_mut().map(|f| &mut f.ty));
        let bounds = jvm.type_bounds.iter_mut().flat_map(|b| &mut b.bounds);
        types.chain(bounds).for_each(|ty| outside(ty, &scope));
    }
}

/// Calls `f` on `ty` and every type inside it, the inner ones first.
fn change(ty: &mut Type, f: &mut dyn FnMut(&mut Type)) {
    match ty {
        Type::Named { args, .. } | Type::Runtime { args, .. } => {
            args.iter_mut().for_each(|t| change(t, f))
        }
        Type::JvmBoxed { of: inner }
        | Type::JvmArray { element: inner }
        | Type::JvmNullable { target: inner } => {
            change(inner, f);
        }
        Type::JvmWildcard {
            target: Some(inner),
            ..
        } => change(inner, f),
        _ => {}
    }
    f(ty);
}
