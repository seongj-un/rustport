//! The classes, records, enums and interfaces of the program: what each one
//! becomes in Rust, and which method overrides which.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

use crate::ir::{self, Function, Item, JvmKind, JvmType, Program, Type, TypeBound};

use super::source::{self, Kind, Token};

pub(super) type Id = usize;

/// The longest line of types above one. Each type is written with all below
/// it and made into all above it, so that the text grows with the cube of the
/// line: 0.5 MB for these, 139 MB for 200.
pub(super) const MOST_ABOVE: usize = 25;

/// What a type of the program becomes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Form {
    /// A class that is never made: a name for its static members.
    Names,
    /// A record: a struct whose copies are as good as the original.
    Value,
    /// A class: `Rc` of its fields.
    Handle,
    Enum,
    /// The class of an enum constant with a body: its methods belong to the
    /// enum, whose item is the first one here.
    Body(Id),
    /// A `Throwable` with a class of the program.
    Exception,
    /// Every class that can be behind the type is known: a Rust enum of
    /// them.
    Closed,
    /// A lambda, or a class that fixes a type argument, can be behind it: a
    /// trait object.
    Open,
}

/// A method of a [`Decl`].
pub(super) struct Meth<'p> {
    pub java: &'p str,
    /// `add(java.lang.String,int)`.
    pub signature: String,
    /// `None` for the accessor Java adds to a record.
    pub func: Option<&'p Function>,
    /// The record's field an accessor without code gives.
    pub field: Option<usize>,
    pub is_static: bool,
    pub private: bool,
    pub is_abstract: bool,
    /// Methods that are one to a caller: those it overrides, and so on.
    pub group: usize,
}

impl<'p> Meth<'p> {
    /// The methods the compiler says it overrides: `Main.Shape.area()`.
    pub fn overridden(&self) -> &'p [String] {
        let jvm = self.func.and_then(|f| f.jvm.as_ref());
        jvm.map_or(&[], |j| &j.overrides)
    }
}

pub(super) struct Decl<'p> {
    pub item: &'p Item,
    pub file: &'p str,
    pub name: &'p str,
    pub jvm: &'p JvmType,
    pub form: Form,
    /// The superclass, then the interfaces, those of the program only, with
    /// their type arguments.
    pub supers: Vec<(Id, &'p [Type])>,
    /// The types whose `supers` has this one.
    pub subs: Vec<Id>,
    pub methods: Vec<Meth<'p>>,
    /// The words of its source.
    pub tokens: Vec<Token<'p>>,
    /// The object is there before its constructor runs: a constructor of the
    /// class, or of one above or below it, uses the object it makes.
    pub late: bool,
    /// An object behind the type can have an `equals` of the program, or be a
    /// record that asks one about what it holds.
    pub asks: bool,
    /// [`Decl::statics`] by name, and the steps of the static initialiser
    /// that give one its value.
    static_fields: BTreeMap<&'p str, &'p ir::ClassField>,
    static_steps: BTreeMap<&'p str, &'p ir::InitStep>,
    /// `describe` of `super.describe()`, which the source has somewhere, with
    /// the last name before each `super`: `Shape` of `Shape.super.describe()`
    /// and nothing of the plain one.
    pub of_super: BTreeMap<&'p str, BTreeSet<&'p str>>,
    /// How many methods have a name.
    pub named: BTreeMap<&'p str, usize>,
}

impl<'p> Decl<'p> {
    pub fn type_params(&self) -> &'p [String] {
        match self.item {
            Item::Class(c) => &c.type_params,
            Item::Interface(i) => &i.type_params,
            _ => &[],
        }
    }

    pub fn class(&self) -> Option<&'p ir::Class> {
        match self.item {
            Item::Class(c) => Some(c),
            _ => None,
        }
    }

    /// The fields of an object of the class.
    pub fn fields(&self) -> Vec<&'p ir::ClassField> {
        let fields = self.class().map_or(&[][..], |c| &c.fields);
        fields.iter().filter(|f| !f.is_static).collect()
    }

    /// The static fields, and the constants of an interface.
    pub fn statics(&self) -> Vec<&'p ir::ClassField> {
        let own = self.class().map_or(&[][..], |c| &c.fields);
        let own = own.iter().filter(|f| f.is_static);
        own.chain(&self.jvm.fields).collect()
    }

    pub fn static_field(&self, name: &str) -> Option<&'p ir::ClassField> {
        self.static_fields.get(name).copied()
    }

    /// The step of the static initialiser that gives `field` its value.
    pub fn static_step(&self, field: &str) -> Option<&'p ir::InitStep> {
        self.static_steps.get(field).copied()
    }

    pub fn is_abstract(&self) -> bool {
        self.jvm.kind == JvmKind::Interface || has(&self.jvm.modifiers, "abstract")
    }

    pub fn line(&self) -> u32 {
        self.snippet().span.line
    }

    pub fn snippet(&self) -> &'p ir::Snippet {
        snippet(self.item)
    }

    /// Whether a method of its own calls `super.java(..)`. The body of a
    /// constant of an enum is a type with methods of its own.
    pub fn asks_super(&self, java: &str) -> bool {
        let code = self.methods.iter().filter_map(|m| m.func);
        code.map(|f| source::tokens(&f.snippet.source, 1))
            .any(|tokens| supers(&tokens).get(java).is_some_and(|n| n.contains("")))
    }

    /// The start of a line of its source, as long as the frontend shows one
    /// (`EXCERPT` in `frontends/java/Source.java`).
    pub fn excerpt(&self, line: u32) -> String {
        const CHARS: usize = 120;
        let at = line.saturating_sub(self.line()) as usize;
        let text = self.snippet().source.lines().nth(at).unwrap_or_default();
        let start: String = text.trim().chars().take(CHARS).collect();
        start.trim_end().to_string()
    }

    /// `Row` of `Main.Row`, `Longest` of `Main.1Longest`; `None` for an
    /// anonymous class.
    pub fn simple(&self) -> Option<&'p str> {
        let last = self.name.rsplit('.').next().unwrap_or(self.name);
        let plain = last.trim_start_matches(|c: char| c.is_ascii_digit());
        (!plain.is_empty()).then_some(plain)
    }
}

pub(super) fn snippet(item: &Item) -> &ir::Snippet {
    match item {
        Item::Class(c) => &c.snippet,
        Item::Interface(i) => &i.snippet,
        _ => unreachable!("Java has classes and interfaces"),
    }
}

/// [`Decl::of_super`] of a piece of the source.
fn supers<'s>(tokens: &[Token<'s>]) -> BTreeMap<&'s str, BTreeSet<&'s str>> {
    let mut found: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for (i, w) in tokens.windows(3).enumerate() {
        if w[0].is("super") && w[1].is(".") {
            let before = tokens[..i].last_chunk::<2>();
            let named = before.filter(|b| b[1].is(".")).map_or("", |b| b[0].text);
            found.entry(w[2].text).or_default().insert(named);
        }
    }
    found
}

/// Whether the types of the method name a type parameter.
fn names_param(f: &Function) -> bool {
    let mut found = false;
    let mut look = |ty: &Type| found |= matches!(ty, Type::TypeParam { .. });
    f.params
        .iter()
        .map(|p| &p.ty)
        .chain([&f.returns])
        .for_each(|ty| ir::walk_type(ty, &mut look));
    found
}

pub(super) fn has(modifiers: &[String], word: &str) -> bool {
    modifiers.iter().any(|m| m == word)
}

/// A class that can be behind a type: `itself` when it has subclasses, so
/// that its own name stands for them too.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Leaf {
    pub id: Id,
    pub itself: bool,
}

pub(super) struct Decls<'p> {
    pub all: Vec<Decl<'p>>,
    by_name: BTreeMap<(&'p str, &'p str), Id>,
    /// Why a type cannot be converted, for the ones that cannot.
    pub refused: Vec<(Id, String)>,
    /// The first type with more than [`MOST_ABOVE`] in a line above it.
    pub too_long: Option<Id>,
    /// What [`Decls::overridden`] found: each class below asks again.
    overridden: RefCell<BTreeMap<(Id, usize), bool>>,
}

impl<'p> std::ops::Index<Id> for Decls<'p> {
    type Output = Decl<'p>;

    fn index(&self, id: Id) -> &Decl<'p> {
        &self.all[id]
    }
}

impl<'p> Decls<'p> {
    pub fn new(program: &'p Program) -> Decls<'p> {
        let mut decls = Decls {
            all: Vec::new(),
            by_name: BTreeMap::new(),
            refused: Vec::new(),
            too_long: None,
            overridden: RefCell::default(),
        };
        for module in &program.modules {
            for item in &module.items {
                let Some(jvm) = item.jvm() else { continue };
                let (file, name) = (module.file.as_str(), item.name());
                decls.by_name.insert((file, name), decls.all.len());
                let source = snippet(item);
                let tokens = source::tokens(&source.source, source.span.line);
                let of_super = supers(&tokens);
                let steps = jvm.static_init.iter();
                let mut decl = Decl {
                    item,
                    file,
                    name,
                    jvm,
                    form: Form::Handle,
                    supers: Vec::new(),
                    subs: Vec::new(),
                    methods: Vec::new(),
                    of_super,
                    named: BTreeMap::new(),
                    tokens,
                    late: false,
                    asks: false,
                    static_fields: BTreeMap::new(),
                    static_steps: steps
                        .filter_map(|s| Some((s.field.as_deref()?, s)))
                        .collect(),
                };
                let statics = decl.statics().into_iter();
                decl.static_fields = statics.map(|f| (f.name.as_str(), f)).collect();
                decls.all.push(decl);
            }
        }
        decls.link();
        decls.too_long = decls.below_more_than(MOST_ABOVE);
        if decls.too_long.is_some() {
            // The conversion stops: nobody is to follow the line.
            for decl in &mut decls.all {
                decl.supers.clear();
                decl.subs.clear();
            }
        }
        decls.methods();
        decls.forms(program);
        decls
    }

    pub fn ids(&self) -> std::ops::Range<Id> {
        0..self.all.len()
    }

    pub fn find(&self, file: &str, name: &str) -> Option<Id> {
        self.by_name.get(&(file, name)).copied()
    }

    /// The type of the program a type names, with its arguments.
    pub fn named<'t>(&self, ty: &'t Type) -> Option<(Id, &'t [Type])> {
        match ty {
            Type::Named { name, file, args } => Some((self.find(file, name)?, args)),
            _ => None,
        }
    }

    fn link(&mut self) {
        for id in self.ids() {
            let decl = &self.all[id];
            let extends = decl.class().and_then(|c| c.extends.as_ref());
            let supers: Vec<_> = extends
                .into_iter()
                .chain(&decl.jvm.implements)
                .filter_map(|ty| self.named(ty))
                .collect();
            for (above, _) in &supers {
                self.all[*above].subs.push(id);
            }
            self.all[id].supers = supers;
        }
    }

    /// Every type above `id`, nearest first and the superclass before the
    /// interfaces, each once.
    pub fn above(&self, id: Id) -> Vec<Id> {
        self.reach(id, |decl| decl.supers.iter().map(|(s, _)| *s).collect())
    }

    /// Every type below `id`, each once.
    pub fn below(&self, id: Id) -> Vec<Id> {
        self.reach(id, |decl| decl.subs.clone())
    }

    /// The first type with a line of more than `most` others above it.
    fn below_more_than(&self, most: usize) -> Option<Id> {
        let mut layer: BTreeSet<Id> = self.ids().collect();
        for _ in 0..=most {
            let below = layer.iter().flat_map(|id| &self.all[*id].subs);
            layer = below.copied().collect();
        }
        layer.first().copied()
    }

    fn reach(&self, id: Id, next: impl Fn(&Decl) -> Vec<Id>) -> Vec<Id> {
        let mut found = Vec::new();
        let mut waiting = next(&self.all[id]);
        while !waiting.is_empty() {
            let mut further = Vec::new();
            for id in waiting {
                if !found.contains(&id) {
                    found.push(id);
                    further.extend(next(&self.all[id]));
                }
            }
            waiting = further;
        }
        found
    }

    pub fn superclass(&self, id: Id) -> Option<Id> {
        let above = self.all[id].supers.first()?.0;
        (self.all[above].jvm.kind != JvmKind::Interface).then_some(above)
    }

    /// The interface that `Loud` in `Loud.super.name()` is in the class `id`:
    /// one that the class names itself. Another name is that of a class around,
    /// whose `super` is meant.
    pub fn super_interface(&self, id: Id, name: &str) -> Result<Option<Id>, String> {
        let named = self.all[id].supers.iter().map(|(above, _)| *above);
        let mut named = named.filter(|above| {
            let above = &self.all[*above];
            above.jvm.kind == JvmKind::Interface && above.simple() == Some(name)
        });
        match (named.next(), named.next()) {
            (Some(_), Some(_)) => Err(format!(
                "{name}.super, where {} has two interfaces of that name",
                self.all[id].name
            )),
            (found, _) => Ok(found),
        }
    }

    /// The group of the method with this signature that the interface `id`
    /// has: not that of the one of a class which knows nothing of `id`.
    pub fn group_in(&self, id: Id, signature: &str) -> Option<usize> {
        let all = std::iter::once(id).chain(self.above(id));
        let mut methods = all.flat_map(|of| &self.all[of].methods);
        let found = methods.find(|m| m.signature == signature && !m.is_static && !m.private);
        found.map(|m| m.group)
    }

    /// The type arguments `above` has where `id` stands for it: for `class
    /// Eval implements Visitor<Double>` those of `Visitor` are `[Double]`.
    pub fn args_above(&self, id: Id, above: Id) -> Option<Vec<Type>> {
        self.args_past(id, above, &mut BTreeSet::new())
    }

    /// The same, but not by way of the types in `seen`, which do not lead
    /// there: interfaces meet again further up, twice as often at each step.
    fn args_past(&self, id: Id, above: Id, seen: &mut BTreeSet<Id>) -> Option<Vec<Type>> {
        if id == above {
            let own = |name: &String| Type::TypeParam { name: name.clone() };
            return Some(self.all[id].type_params().iter().map(own).collect());
        }
        if !seen.insert(id) {
            return None;
        }
        self.all[id].supers.iter().find_map(|(next, args)| {
            let found = self.args_past(*next, above, seen)?;
            let params = self.all[*next].type_params();
            let with = |ty: &Type| substitute(ty, params, args);
            Some(found.iter().map(with).collect())
        })
    }

    fn methods(&mut self) {
        let mut groups = 0;
        for decl in &mut self.all {
            let methods = match decl.item {
                Item::Class(c) => &c.methods[..],
                Item::Interface(i) => &i.methods,
                _ => &[],
            };
            for m in methods {
                let Some(jvm) = &m.function.jvm else { continue };
                decl.methods.push(Meth {
                    java: &m.function.name,
                    signature: jvm.signature.clone(),
                    func: Some(&m.function),
                    field: None,
                    is_static: m.is_static,
                    private: m.private,
                    is_abstract: has(&jvm.modifiers, "abstract"),
                    group: groups,
                });
                groups += 1;
            }
            if decl.jvm.kind != JvmKind::Record {
                continue;
            }
            for (at, field) in decl.fields().into_iter().enumerate() {
                let signature = format!("{}()", field.name);
                if decl.methods.iter().any(|m| m.signature == signature) {
                    continue;
                }
                decl.methods.push(Meth {
                    java: &field.name,
                    signature,
                    func: None,
                    field: Some(at),
                    is_static: false,
                    private: false,
                    is_abstract: false,
                    group: groups,
                });
                groups += 1;
            }
        }
        let same = self.answered_below(&mut groups);
        let mut of: Vec<usize> = (0..groups).collect();
        fn root(of: &[usize], mut at: usize) -> usize {
            while of[at] != at {
                at = of[at];
            }
            at
        }
        for id in self.ids() {
            for m in &self.all[id].methods {
                for above in self.above(id) {
                    for other in &self.all[above].methods {
                        if self.overrides(m, above, other) {
                            let (a, b) = (root(&of, m.group), root(&of, other.group));
                            of[a.max(b)] = a.min(b);
                        }
                    }
                }
            }
        }
        for (a, b) in same {
            let (a, b) = (root(&of, a), root(&of, b));
            of[a.max(b)] = a.min(b);
        }
        for decl in &mut self.all {
            for m in &mut decl.methods {
                m.group = root(&of, m.group);
                *decl.named.entry(m.java).or_default() += 1;
            }
        }
    }

    /// `enum Op implements IntBinaryOperator { ADD { .. } }`: only the types
    /// below have the code for a method of a JDK interface, and the source
    /// says nothing where the interface is named. That type gets the method
    /// without code, so that a call by it finds the one of the object. Gives
    /// the groups that are one.
    fn answered_below(&mut self, groups: &mut usize) -> Vec<(usize, usize)> {
        let mut found = Vec::new();
        for id in self.ids() {
            let decl = &self.all[id];
            let open = decl.is_abstract() || decl.jvm.kind == JvmKind::Enum;
            if !open || !decl.type_params().is_empty() {
                continue;
            }
            let below = self.below(id);
            let known: BTreeSet<&String> = std::iter::once(id)
                .chain(self.above(id))
                .flat_map(|of| &self.all[of].methods)
                .flat_map(|m| m.overridden())
                .collect();
            for ty in &decl.jvm.implements {
                let Type::Runtime { name, .. } = ty else {
                    continue;
                };
                let of_it = |o: &&'p String| {
                    let rest = o.strip_prefix(name.as_str());
                    let rest = rest.and_then(|r| r.strip_prefix('.')?.split('(').next());
                    rest.is_some_and(|java| !java.contains('.'))
                };
                let asked: BTreeSet<&'p String> = below
                    .iter()
                    .flat_map(|b| &self.all[*b].methods)
                    .flat_map(|m| m.overridden())
                    .filter(|o| of_it(o) && !known.contains(o))
                    .collect();
                for one in asked {
                    if let Some((method, others)) = self.asked(&below, one) {
                        found.push((id, method, others));
                    }
                }
            }
        }
        let mut same = Vec::new();
        for (id, mut method, others) in found {
            method.group = *groups;
            *groups += 1;
            same.extend(others.into_iter().map(|other| (method.group, other)));
            self.all[id].methods.push(method);
        }
        same
    }

    /// The method the types `below` answer for `one`, a method of a JDK
    /// interface, with the groups of theirs. `None` when an object among
    /// them has no code for it, or when they do not agree on its types.
    fn asked(&self, below: &[Id], one: &String) -> Option<(Meth<'p>, Vec<usize>)> {
        let answers = |id: Id| {
            let methods = self.all[id].methods.iter();
            methods.filter(|m| m.overridden().contains(one))
        };
        let all: Vec<&Meth> = below.iter().flat_map(|b| answers(*b)).collect();
        for id in below {
            let mut class = Some(*id);
            while let Some(at) = class.filter(|_| !self.all[*id].is_abstract()) {
                if answers(at).any(|m| !m.is_abstract) {
                    break;
                }
                class = Some(self.superclass(at)?);
            }
        }
        // One that takes and gives null where any of them does.
        let holds = |a: &Type, b: &Type| {
            a == b || matches!(a, Type::JvmNullable { target } if **target == *b)
        };
        let wide = |a: &Function, b: &Function| {
            let params = a.params.iter().zip(&b.params);
            a.params.len() == b.params.len()
                && holds(&a.returns, &b.returns)
                && params.into_iter().all(|(a, b)| holds(&a.ty, &b.ty))
                && (b.raises.is_empty() || !a.raises.is_empty())
        };
        let first = all.iter().find(|m| {
            let others = all.iter().filter_map(|o| o.func);
            m.func.is_some_and(|f| {
                f.type_params.is_empty()
                    && !names_param(f)
                    && others.into_iter().all(|o| wide(f, o))
            })
        })?;
        let method = Meth {
            java: first.java,
            signature: first.signature.clone(),
            func: first.func,
            field: None,
            is_static: false,
            private: false,
            is_abstract: true,
            group: 0,
        };
        Some((method, all.iter().map(|m| m.group).collect()))
    }

    fn overrides(&self, m: &Meth, above: Id, other: &Meth) -> bool {
        if m.is_static || m.private || other.is_static || other.private || m.java != other.java {
            return false;
        }
        match m.func.and_then(|f| f.jvm.as_ref()) {
            Some(jvm) => {
                let full = format!("{}.{}", self.all[above].name, other.signature);
                jvm.overrides.contains(&full)
            }
            None => m.signature == other.signature,
        }
    }

    /// The classes behind a type, in the order of the program.
    pub fn leaves(&self, id: Id) -> Vec<Leaf> {
        let mut ids = self.below(id);
        ids.push(id);
        ids.sort_unstable();
        let below = ids.clone();
        ids.into_iter()
            .filter_map(|one| {
                let decl = &self.all[one];
                match decl.form {
                    Form::Exception => {
                        // The type of an exception stands for those below.
                        let first = self.superclass(one).is_none_or(|s| !below.contains(&s));
                        first.then_some(Leaf {
                            id: one,
                            itself: false,
                        })
                    }
                    Form::Body(_) | Form::Names => None,
                    _ if decl.is_abstract() && decl.form != Form::Enum => None,
                    _ => Some(Leaf {
                        id: one,
                        itself: decl.form == Form::Closed,
                    }),
                }
            })
            .collect()
    }

    /// Where the code of the method that callers of `group` reach in an
    /// object of the class `id` is: its own, that of the nearest superclass,
    /// else of an interface.
    pub fn implementation(&self, id: Id, group: usize) -> Option<(Id, usize)> {
        let own = |id: Id| {
            let methods = &self.all[id].methods;
            let at = methods
                .iter()
                .position(|m| m.group == group && !m.is_abstract && !m.is_static)?;
            Some((id, at))
        };
        let mut classes = vec![id];
        while let Some(above) = self.superclass(*classes.last()?) {
            classes.push(above);
        }
        if let Some(found) = classes.iter().find_map(|c| own(*c)) {
            return Some(found);
        }
        // `class A { void run() }`, `class B extends A implements Runs`:
        // nothing in `A` says that its method answers for `Runs`.
        let above = self.above(id);
        let asked: Vec<(Id, usize)> = std::iter::once(&id)
            .chain(&above)
            .filter_map(|of| {
                let mut methods = self.all[*of].methods.iter();
                Some((*of, methods.position(|m| m.group == group)?))
            })
            .collect();
        let same = classes[1..].iter().find_map(|c| {
            let methods = &self.all[*c].methods;
            let mut code = (0..methods.len()).filter(|at| {
                let m = &methods[*at];
                !m.is_abstract && !m.is_static && !m.private
            });
            let at = code.find(|at| asked.iter().any(|one| self.same_in(id, (*c, *at), *one)))?;
            Some((*c, at))
        });
        same.or_else(|| {
            // The most specific default: one that no other in reach overrides.
            above.iter().find_map(|a| {
                let found = own(*a)?;
                let hidden = above
                    .iter()
                    .any(|b| b != a && own(*b).is_some() && self.above(*b).contains(a));
                (!hidden).then_some(found)
            })
        })
    }

    /// Whether `a`, a method of a superclass of `id`, answers there for `b`,
    /// that of an interface: the JVM sees one method in the two, by their
    /// erased types and what they give, or the compiler makes them one by the
    /// parameters that they have there. `who(T)` of `Named<T>` is
    /// `who(String)` in a class that implements `Named<String>`.
    fn same_in(&self, id: Id, a: (Id, usize), b: (Id, usize)) -> bool {
        let [one, other] = [a, b].map(|(of, at)| &self.all[of].methods[at]);
        one.signature == other.signature && self.gives(a) == self.gives(b)
            || self.overrides(one, b.0, other) && self.params_in(id, a) == self.params_in(id, b)
    }

    /// The method of a superclass and that of an interface, among these two,
    /// that have one signature and still are two in the class `id`: `String
    /// who(Object)` and `Object who(T)` in a class that implements
    /// `Named<String>`. A call by the interface is one of the second. An
    /// abstract one never runs.
    pub fn apart(&self, id: Id, a: (Id, usize), b: (Id, usize)) -> Option<[(Id, usize); 2]> {
        let is_class = |at: (Id, usize)| self.all[at.0].jvm.kind != JvmKind::Interface;
        let (own, asked) = match (is_class(a), is_class(b)) {
            (true, false) => (a, b),
            (false, true) => (b, a),
            _ => return None,
        };
        let [one, other] = [own, asked].map(|(of, at)| &self.all[of].methods[at]);
        let alike = one.signature == other.signature && !one.is_abstract;
        let apart = alike && !self.same_in(id, own, asked);
        apart.then_some([own, asked])
    }

    /// The class of what a method gives, as its own type declares it.
    fn gives(&self, (of, at): (Id, usize)) -> Option<Type> {
        let f = self.all[of].methods[at].func?;
        let own = f.jvm.as_ref().map_or(&[][..], |jvm| &jvm.type_bounds);
        let bound = |name: &str| {
            let mut all = own.iter().chain(&self.all[of].jvm.type_bounds);
            let first = all.find(|b| b.name == name).and_then(|b| b.bounds.first());
            first.cloned().unwrap_or_else(|| Type::Runtime {
                name: "java.lang.Object".into(),
                args: Vec::new(),
            })
        };
        Some(class_of(&f.returns, &bound))
    }

    /// The parameters of a method above `id` as `id` has them, by their
    /// classes: two methods of a class that differ only in type arguments do
    /// not compile.
    fn params_in(&self, id: Id, (of, at): (Id, usize)) -> Vec<Type> {
        let Some(f) = self.all[of].methods[at].func else {
            return Vec::new();
        };
        let object = || Type::Runtime {
            name: "java.lang.Object".into(),
            args: Vec::new(),
        };
        let bound = |of: &[TypeBound], name: &str| {
            let bound = of.iter().find(|b| b.name == name);
            bound.and_then(|b| b.bounds.first()).cloned()
        };
        let here = |name: &str| {
            let bound = bound(&self.all[id].jvm.type_bounds, name);
            bound.unwrap_or_else(object)
        };
        let args = self.args_above(id, of).unwrap_or_default();
        let params = self.all[of].type_params();
        let there = |name: &str| {
            if f.type_params.iter().any(|p| p == name) {
                let bounds = f.jvm.as_ref().map(|jvm| &jvm.type_bounds[..]);
                return bound(bounds.unwrap_or_default(), name).unwrap_or_else(object);
            }
            let at = params.iter().position(|p| p == name);
            let arg = at.and_then(|at| args.get(at)).cloned();
            arg.map_or_else(|| here(name), |arg| class_of(&arg, &here))
        };
        f.params.iter().map(|p| class_of(&p.ty, &there)).collect()
    }

    /// The signature a group was first declared with.
    pub fn signature(&self, group: usize) -> Option<&str> {
        let mut all = self.all.iter().flat_map(|d| &d.methods);
        all.find(|m| m.group == group).map(|m| m.signature.as_str())
    }

    /// The instance methods a type has from the ones above it and does not
    /// declare itself, each with where it is declared: `(type, index)`.
    pub fn inherited(&self, id: Id) -> Vec<(Id, usize)> {
        let mut seen: BTreeSet<usize> = self.all[id].methods.iter().map(|m| m.group).collect();
        let mut found = Vec::new();
        for above in self.above(id) {
            for (at, m) in self.all[above].methods.iter().enumerate() {
                if !m.is_static && !m.private && seen.insert(m.group) {
                    found.push((above, at));
                }
            }
        }
        found
    }

    /// Whether an object below `id`, which declares a method of `group`, has
    /// other code for it: that of a type below `id`, or that of a class which
    /// knows nothing of the interface `id`. In `class B extends A implements
    /// I` the method of `A` comes before the default one of `I`.
    pub fn overridden(&self, id: Id, group: usize) -> bool {
        if let Some(found) = self.overridden.borrow().get(&(id, group)) {
            return *found;
        }
        let of = |d: &Decl| d.methods.iter().any(|m| m.group == group && !m.is_abstract);
        let below = self.below(id);
        let other = |b: &Id| {
            let above = self.superclass(*b).filter(|s| !below.contains(s));
            let code = above.and_then(|_| self.implementation(*b, group));
            code.is_some_and(|(at, _)| at != id)
        };
        let found = below.iter().any(|b| of(&self.all[*b]))
            || self.all[id].jvm.kind == JvmKind::Interface && below.iter().any(other);
        self.overridden.borrow_mut().insert((id, group), found);
        found
    }

    /// The one method a lambda for the interface would be, when it is a
    /// functional interface.
    pub fn functional(&self, id: Id) -> Option<(Id, usize)> {
        let decl = &self.all[id];
        if decl.jvm.kind != JvmKind::Interface || has(&decl.jvm.modifiers, "sealed") {
            return None;
        }
        let own = decl.methods.iter().enumerate().map(|(at, _)| (id, at));
        let mut open = own.chain(self.inherited(id)).filter(|(d, at)| {
            let m = &self.all[*d].methods[*at];
            m.is_abstract && !is_of_object(&m.signature)
        });
        let one = open.next()?;
        open.next().is_none().then_some(one)
    }

    fn forms(&mut self, program: &Program) {
        for id in self.ids() {
            let decl = &self.all[id];
            if decl.jvm.kind == JvmKind::Enum {
                self.all[id].form = Form::Enum;
                for below in self.all[id].subs.clone() {
                    self.all[below].form = Form::Body(id);
                }
            } else if decl.class().is_some_and(|c| !c.error_chain.is_empty()) {
                self.all[id].form = Form::Exception;
            }
        }
        let used = used_types(program);
        let made = self.made();
        for id in self.ids() {
            let decl = &self.all[id];
            let form = match decl.jvm.kind {
                _ if decl.form != Form::Handle => continue,
                JvmKind::Enum => continue,
                JvmKind::Interface => Form::Closed,
                JvmKind::Record => Form::Value,
                JvmKind::Class if !decl.subs.is_empty() => Form::Closed,
                JvmKind::Class if self.is_names(id, &used, &made) => Form::Names,
                JvmKind::Class => Form::Handle,
                JvmKind::Data => Form::Handle,
            };
            self.all[id].form = form;
        }
        self.open();
        self.asking();
        self.values();
        self.late();
    }

    /// Finds the classes whose object has to be there before their
    /// constructor runs. One without a class below it makes the object in the
    /// middle of its constructor instead.
    fn late(&mut self) {
        for id in self.ids() {
            let decl = &self.all[id];
            if decl.form != Form::Closed || !decl.jvm.constructors.iter().any(leaks_this) {
                continue;
            }
            let mut family = vec![id];
            while let Some(above) = self.superclass(family[0]) {
                family.insert(0, above);
            }
            family.extend(self.below(family[0]));
            // What Java hands to such a class without a word comes from the
            // constructor below it, which has not run.
            let hidden = |id: &Id| {
                let decl = &self.all[*id];
                !decl.subs.is_empty() && (decl.jvm.holds_outer || !decl.jvm.captures.is_empty())
            };
            if !family.iter().any(hidden) {
                family.into_iter().for_each(|id| self.all[id].late = true);
            }
        }
    }

    /// Every name between `new` and its arguments, and the one before `::new`:
    /// each of `Outer<String>.Inner`. That a type argument is one of them does
    /// no harm.
    fn made(&self) -> BTreeSet<&'p str> {
        let mut made = BTreeSet::new();
        for d in &self.all {
            for (at, _) in d.tokens.iter().enumerate().filter(|(_, t)| t.is("new")) {
                let rest = &d.tokens[at + 1..];
                let names = rest.iter().enumerate().take_while(|(i, t)| match t.text {
                    "(" | ")" | "{" | ";" => false,
                    // `Outer<int[]>`, not `new int[2]`.
                    "[" => rest.get(i + 1).is_some_and(|t| t.is("]")),
                    _ => true,
                });
                let words = names.filter(|(_, t)| t.kind == Kind::Word);
                made.extend(words.map(|(_, t)| t.text));
            }
            let news = d.tokens.windows(2).enumerate();
            for (at, _) in news.filter(|(_, w)| w[0].is("::") && w[1].is("new")) {
                let mut depth = 0;
                let of = d.tokens[..at].iter().rev().find(|t| {
                    match t.text {
                        ">" => depth += 1,
                        "<" => depth -= 1,
                        _ => return depth == 0,
                    }
                    false
                });
                made.extend(of.map(|t| t.text));
            }
        }
        made
    }

    /// Whether nothing makes an object of the class.
    fn is_names(&self, id: Id, used: &BTreeSet<(String, String)>, made: &BTreeSet<&str>) -> bool {
        let decl = &self.all[id];
        let Some(simple) = decl.simple() else {
            return false;
        };
        let object = !decl.fields().is_empty()
            || decl.methods.iter().any(|m| !m.is_static)
            || used.contains(&(decl.file.to_string(), decl.name.to_string()));
        !object && !made.contains(simple)
    }

    /// Finds the interfaces whose objects are not all known, or not of one
    /// type here.
    fn open(&mut self) {
        let mut open = BTreeSet::new();
        for id in self.ids() {
            let decl = &self.all[id];
            if decl.form != Form::Closed {
                continue;
            }
            let fixed = self
                .leaves(id)
                .into_iter()
                .find(|leaf| !self.passes(leaf.id, id));
            if decl.jvm.kind != JvmKind::Interface {
                if let Some(leaf) = fixed {
                    let reason = format!(
                        "the class {} has type arguments of its own for {}, which has subclasses",
                        self.all[leaf.id].name, decl.name
                    );
                    self.refused.push((id, reason));
                }
                continue;
            }
            if fixed.is_some() || decl.jvm.lambda {
                open.insert(id);
                open.extend(self.above(id));
            }
        }
        for id in open {
            if self.all[id].jvm.kind != JvmKind::Interface {
                continue;
            }
            self.all[id].form = Form::Open;
            let generic = self.all[id]
                .methods
                .iter()
                .find(|m| !m.is_static && m.func.is_some_and(|f| !f.type_params.is_empty()));
            if let Some(m) = generic {
                let reason = format!(
                    "the interface {} has the generic method {}, and a lambda or a class that fixes its type arguments stands for it",
                    self.all[id].name, m.java
                );
                self.refused.push((id, reason));
            }
        }
    }

    /// Whether `leaf` hands its type parameters on to `above` as they are,
    /// all of them: `class Full<T> implements Box<T>`.
    fn passes(&self, leaf: Id, above: Id) -> bool {
        let params = self.all[leaf].type_params();
        let args = self.args_above(leaf, above).unwrap_or_default();
        let mut given = BTreeSet::new();
        args.iter().all(|a| match a {
            Type::TypeParam { name } => given.insert(name.clone()),
            _ => false,
        }) && params.iter().all(|p| given.contains(p))
    }

    /// Finds the types that [`Decl::asks`] is about: the classes with an
    /// `equals` of the program, the records that hold an object of such a
    /// type, and the types above one of these.
    fn asking(&mut self) {
        let writes = |id: &Id| {
            let mut methods = self.all[*id].methods.iter();
            methods.any(|m| m.signature == "equals(java.lang.Object)" && !m.is_static)
        };
        let mut own = BTreeSet::new();
        let mut found: Vec<Id> = self.ids().filter(writes).collect();
        while let Some(id) = found.pop() {
            if own.insert(id) {
                let subs = self.all[id].subs.iter().copied();
                found.extend(subs.filter(|sub| self.superclass(*sub) == Some(id)));
            }
        }
        if own.is_empty() {
            return;
        }
        let mut held: BTreeMap<Id, Vec<Id>> = BTreeMap::new();
        for id in self.ids().filter(|id| !own.contains(id)) {
            let decl = &self.all[id];
            let fields = match decl.jvm.kind {
                JvmKind::Record => decl.fields(),
                _ => continue,
            };
            for field in fields {
                let (any, named) = self.asked_in(&field.ty);
                found.extend(any.then_some(id));
                for holds in named {
                    held.entry(holds).or_default().push(id);
                }
            }
        }
        found.extend(own);
        while let Some(id) = found.pop() {
            if !std::mem::replace(&mut self.all[id].asks, true) {
                found.extend(self.all[id].supers.iter().map(|(above, _)| *above));
                found.extend(held.remove(&id).unwrap_or_default());
            }
        }
    }

    /// The types of the program whose `equals` that of a `ty` can come to,
    /// and whether it can be any type. An array looks at nothing in it.
    fn asked_in(&self, ty: &Type) -> (bool, Vec<Id>) {
        let (mut any, mut named) = (false, Vec::new());
        if !matches!(bare(ty), Type::JvmArray { .. }) {
            ir::walk_type(ty, &mut |ty| {
                any |= is_any(ty);
                named.extend(self.named(ty).map(|(id, _)| id));
            });
        }
        (any, named)
    }

    /// Whether a field of this type can ask an `equals` of the program:
    /// `None` where only the object in it tells.
    pub fn field_asks(&self, ty: &Type) -> Option<bool> {
        let (any, named) = self.asked_in(ty);
        let known = any && !is_any(bare(ty)) || named.into_iter().any(|id| self.all[id].asks);
        (known || !any).then_some(known)
    }

    /// A record whose copies would not be as good as the original, or that
    /// holds itself, is a handle. So is one that asks an `equals` of the
    /// program: the JDK does not ask an object about itself.
    fn values(&mut self) {
        let records = self.ids().filter(|id| self.all[*id].form == Form::Value);
        let mut handles = self.in_themselves();
        handles.extend(records.filter(|id| {
            let decl = &self.all[*id];
            decl.jvm.identity || decl.asks
        }));
        for id in handles {
            self.all[id].form = Form::Handle;
        }
    }

    /// The records that have an object of their own type in them, not behind
    /// a handle: those of each circle of [`holds`](Self::holds), which one
    /// walk over all of them finds (Tarjan).
    fn in_themselves(&self) -> Vec<Id> {
        const NEW: usize = usize::MAX;
        let holds: Vec<Vec<Id>> = self.ids().map(|id| self.holds(id)).collect();
        // The number of each type in the order of the walk, and the lowest
        // one that it leads back to.
        let mut number = vec![NEW; holds.len()];
        let mut lowest = vec![NEW; holds.len()];
        let mut is_open = vec![false; holds.len()];
        let mut open: Vec<Id> = Vec::new();
        let mut walked = 0;
        let mut found = Vec::new();
        for start in self.ids().filter(|id| !holds[*id].is_empty()) {
            // A type and the next of those in it to go to: no calls, since a
            // line of records can be long.
            let mut way = match number[start] {
                NEW => vec![(start, 0)],
                _ => continue,
            };
            while let Some((id, at)) = way.last_mut() {
                let id = *id;
                if *at == 0 && number[id] == NEW {
                    (number[id], lowest[id], is_open[id]) = (walked, walked, true);
                    walked += 1;
                    open.push(id);
                }
                if let Some(next) = holds[id].get(*at).copied() {
                    *at += 1;
                    if number[next] == NEW {
                        way.push((next, 0));
                    } else if is_open[next] {
                        lowest[id] = lowest[id].min(number[next]);
                    }
                    continue;
                }
                way.pop();
                if let Some((from, _)) = way.last() {
                    lowest[*from] = lowest[*from].min(lowest[id]);
                }
                if lowest[id] == number[id] {
                    let first = open.iter().rposition(|o| *o == id).expect("it is open");
                    let circle = open.split_off(first);
                    circle.iter().for_each(|o| is_open[*o] = false);
                    if circle.len() > 1 || holds[id].contains(&id) {
                        found.extend(circle);
                    }
                }
            }
        }
        found.retain(|id| self.all[*id].form == Form::Value);
        found
    }

    /// The types of what a value of `id` has in it, not behind a handle.
    fn holds(&self, id: Id) -> Vec<Id> {
        match self.all[id].form {
            Form::Value => {
                let fields = self.all[id].fields();
                let inside = |ty: &Type| {
                    let ty = match ty {
                        Type::JvmNullable { target } => target,
                        other => other,
                    };
                    self.named(ty).map(|(id, _)| id)
                };
                fields.iter().filter_map(|f| inside(&f.ty)).collect()
            }
            Form::Closed => self
                .leaves(id)
                .into_iter()
                .map(|l| l.id)
                .filter(|l| *l != id)
                .collect(),
            _ => Vec::new(),
        }
    }
}

/// The methods of `java.lang.Object`, which an interface may name again.
fn is_of_object(signature: &str) -> bool {
    matches!(
        signature,
        "equals(java.lang.Object)" | "hashCode()" | "toString()"
    )
}

/// The types some declaration names, other than as the class around it.
fn used_types(program: &Program) -> BTreeSet<(String, String)> {
    let mut used = BTreeSet::new();
    for item in program.modules.iter().flat_map(|m| &m.items) {
        ir::each_type(item, &mut |ty| {
            if let Type::Named { name, file, .. } = ty {
                used.insert((file.clone(), name.clone()));
            }
        });
    }
    used
}

/// The type of what is there when it is not `null`.
fn bare(ty: &Type) -> &Type {
    match ty {
        Type::JvmNullable { target } => target,
        other => other,
    }
}

/// Whether an object of any type of the program can be a `ty`.
fn is_any(ty: &Type) -> bool {
    match ty {
        Type::TypeParam { .. } | Type::JvmWildcard { target: None, .. } => true,
        Type::Runtime { name, .. } => name == "java.lang.Object" || name == "java.lang.Comparable",
        _ => false,
    }
}

/// Whether the program has a lambda or a method reference anywhere. The `->`
/// of a `case` is none.
/// Whether other code can have the object before its constructor is done.
pub(super) fn leaks_this(f: &Function) -> bool {
    f.jvm.as_ref().is_some_and(|jvm| jvm.leaks_this)
}

/// The class of `ty`, which is all that the JVM sees of it: `param` is the
/// type that stands for a type parameter.
fn class_of(ty: &Type, param: &dyn Fn(&str) -> Type) -> Type {
    match ty {
        Type::TypeParam { name } => class_of(&param(name), param),
        Type::Named { name, file, .. } => Type::Named {
            name: name.clone(),
            file: file.clone(),
            args: Vec::new(),
        },
        Type::Runtime { name, .. } => Type::Runtime {
            name: name.clone(),
            args: Vec::new(),
        },
        Type::JvmArray { element } => Type::JvmArray {
            element: Box::new(class_of(element, param)),
        },
        Type::JvmNullable { target } => class_of(target, param),
        _ => ty.clone(),
    }
}

/// `ty` with `args` for the type parameters `params`; a raw type's are any
/// object.
pub(super) fn substitute(ty: &Type, params: &[String], args: &[Type]) -> Type {
    let one = |t: &Type| substitute(t, params, args);
    let boxed = |t: &Type| Box::new(one(t));
    let all = |types: &[Type]| types.iter().map(one).collect();
    match ty {
        Type::TypeParam { name } => match params.iter().position(|p| p == name) {
            Some(at) => args.get(at).cloned().unwrap_or(Type::Runtime {
                name: "java.lang.Object".into(),
                args: Vec::new(),
            }),
            None => ty.clone(),
        },
        Type::Named { name, file, args } => Type::Named {
            name: name.clone(),
            file: file.clone(),
            args: all(args),
        },
        Type::Runtime { name, args } => Type::Runtime {
            name: name.clone(),
            args: all(args),
        },
        Type::JvmBoxed { of } => Type::JvmBoxed { of: boxed(of) },
        Type::JvmArray { element } => Type::JvmArray {
            element: boxed(element),
        },
        Type::JvmNullable { target } => Type::JvmNullable {
            target: boxed(target),
        },
        Type::JvmWildcard { bound, target } => Type::JvmWildcard {
            bound: *bound,
            target: target.as_ref().map(|t| boxed(t)),
        },
        _ => ty.clone(),
    }
}
