//! Types with others below them: the Rust enum or trait object of the
//! classes that can be behind one, and which code a call reaches.
//!
//! The code of a method is written once, for the type that declares it. A
//! method that a type below overrides has two functions there: the one that
//! callers use, which goes by the object, and its own code under a name with
//! the type before it (`shape_describe`). A type below that does not
//! override it hands the call on.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use crate::ir::{ClassField, Function, JvmKind, Type};
use crate::skeleton::names;

use super::decls::{Form, Id, Leaf, has, substitute};
use super::items::{indented, matching};
use super::types::{Sig, Types, angle};
use super::{Gen, Put, naming};

/// A class behind a [`Form::Closed`] type.
pub(super) struct Variant {
    pub leaf: Leaf,
    /// `Shape::Circle`.
    pub path: String,
    pub name: String,
    /// The type it holds, with its arguments as the enum's: `Full<T>`.
    pub holds: String,
}

/// One method as a type sees it: its signature there, and what it gives.
pub(super) struct Seen {
    pub name: String,
    pub sig: Sig,
    pub returns: Type,
}

impl<'p> Gen<'p> {
    pub(super) fn variants(&self, id: Id) -> Result<Vec<Variant>, String> {
        let types = self.at(id);
        let params = self.decls[id].type_params();
        let mut given = names::Given::default();
        let mut found = Vec::new();
        for leaf in self.decls.leaves(id) {
            let name = given.give(self.names.types[leaf.id].clone(), |_| vec![]);
            let suffix = if leaf.itself { "Object" } else { "" };
            let mut holds = self.names.path(&self.decls, types.module, leaf.id, suffix);
            // `leaf` hands its parameters on, each to one of the enum's.
            let args = self.decls.args_above(leaf.id, id).unwrap_or_default();
            let own = self.decls[leaf.id].type_params().iter().map(|p| {
                let at = args
                    .iter()
                    .position(|a| matches!(a, Type::TypeParam { name } if name == p));
                super::types::type_param(at.and_then(|at| params.get(at)).unwrap_or(p))
            });
            let own: Vec<String> = own.collect();
            if !own.is_empty() {
                let _ = write!(holds, "<{}>", own.join(", "));
            }
            found.push(Variant {
                leaf,
                path: format!("{}::{name}", self.names.types[id]),
                name,
                holds,
            });
        }
        Ok(found)
    }

    pub(super) fn closed(&mut self, id: Id) -> Result<(), String> {
        let name = self.names.types[id].clone();
        let (bounds, plain) = self.own_generics(id, "")?;
        let variants = self.variants(id)?;
        let mut text = format!(
            "{}#[derive(Clone)]\npub enum {name}{bounds} {{\n",
            self.doc(id, ": every class that can be behind it.")
        );
        for v in &variants {
            let _ = writeln!(text, "    {}({}),", v.name, v.holds);
        }
        text.push_str("}\n");
        let arms = |value: &dyn Fn(&Variant) -> String| -> String {
            let all: Vec<_> = variants
                .iter()
                .map(|v| (format!("{}(x)", v.path), value(v)))
                .collect();
            matching("self", &all)
        };
        if self.decls[id].class().is_some() {
            // Each variant leads to the fields of its own class, and those to these.
            let to_fields = arms(&|_| "x".into());
            let _ = write!(
                text,
                "\nimpl{bounds} std::ops::Deref for {name}{plain} {{\n    type Target = {name}Fields{plain};\n\n    fn deref(&self) -> &Self::Target {{\n        {}\n    }}\n}}\n",
                indented(&to_fields, 8)
            );
        }
        let equals = match self.special(id, "equals(java.lang.Object)") {
            Some(at) => self.closed_call(id, at, &self.other(id, "", at)),
            None => "self.to_v().equals(&other.to_v())".into(),
        };
        let _ = write!(
            text,
            "\nimpl{bounds} jvm::Object for {name}{plain} {{\n    fn class_name(&self) -> &str {{\n        {}\n    }}\n\n    fn equals(&self, other: &Self) -> bool {{\n        {equals}\n    }}\n\n    fn hash_code(&self) -> i32 {{\n        self.to_v().hash_code()\n    }}\n\n    fn to_jstring(&self) -> jvm::JString {{\n        self.to_v().to_jstring()\n    }}\n\n    fn same(&self, other: &Self) -> bool {{\n        self.to_v().same(&other.to_v())\n    }}\n\n    fn to_v(&self) -> jvm::V {{\n        {}\n    }}\n",
            indented(&arms(&|_| "x.class_name()".into()), 8),
            indented(&arms(&|_| "x.to_v()".into()), 8),
        );
        if let Some(at) = self.comparison(id) {
            let call = self.closed_call(id, at, &self.other(id, "", at));
            let _ = write!(
                text,
                "\n    fn compare_to(&self, other: &Self) -> Option<i32> {{\n        Some({call})\n    }}\n"
            );
        } else if variants.iter().any(|v| {
            self.comparison(v.leaf.id).is_some() || self.decls[v.leaf.id].form == Form::Enum
        }) {
            text.push_str("\n    fn compare_to(&self, other: &Self) -> Option<i32> {\n        self.to_v().compare_to(&other.to_v())\n    }\n");
        }
        if self.decls[id].asks {
            text.push_str("\n    fn asks(&self) -> bool {\n        self.to_v().asks()\n    }\n");
        }
        text.push_str("}\n");
        self.header(id).push_str(&text);
        self.closed_conversions(id, &variants)?;
        self.narrowing(id)
    }

    fn closed_call(&self, id: Id, at: (Id, usize), args: &str) -> String {
        let name = &self.names.methods[at.0][at.1];
        let call = format!("{}::{name}(self, {args})", self.names.types[id]);
        let raises = self.decls[at.0].methods[at.1]
            .func
            .is_some_and(|f| !f.raises.is_empty());
        if raises {
            format!("{call}.or_throw()")
        } else {
            call
        }
    }

    /// `From` every type below, so that `.into()` is Java's silent widening.
    fn closed_conversions(&mut self, id: Id, variants: &[Variant]) -> Result<(), String> {
        let name = self.names.types[id].clone();
        let find = |leaf: Leaf| variants.iter().find(|v| v.leaf == leaf);
        let mut text = String::new();
        let itself = Leaf { id, itself: true };
        if let Some(v) = find(itself) {
            let (bounds, plain) = self.own_generics(id, "Object")?;
            let _ = write!(
                text,
                "\nimpl{bounds} From<{}> for {name}{plain} {{\n    fn from(x: {}) -> Self {{\n        {}(x)\n    }}\n}}\n",
                v.holds, v.holds, v.path
            );
        }
        for below in self.decls.below(id) {
            let Some((bounds, from, to)) = self.widening(id, below)? else {
                continue;
            };
            let value = match self.decls[below].form {
                Form::Closed => {
                    let mut arms = Vec::new();
                    for v in self.variants(below)? {
                        let target = find(v.leaf).ok_or("a class that is below one type only")?;
                        let from = self.names.path(&self.decls, &self.module(id), below, "");
                        arms.push((
                            format!("{from}::{}(x)", v.name),
                            format!("{}(x)", target.path),
                        ));
                    }
                    if arms.is_empty() {
                        "match x {}".into()
                    } else {
                        matching("x", &arms)
                    }
                }
                Form::Exception => {
                    // The nearest exception that is a variant holds it.
                    let mut at = below;
                    while find(Leaf {
                        id: at,
                        itself: false,
                    })
                    .is_none()
                    {
                        at = self
                            .decls
                            .superclass(at)
                            .ok_or("an exception without its class")?;
                    }
                    let v = find(Leaf {
                        id: at,
                        itself: false,
                    })
                    .expect("just found");
                    if at == below {
                        format!("{}(x)", v.path)
                    } else {
                        format!("{}(x.into())", v.path)
                    }
                }
                _ => {
                    let v = find(Leaf {
                        id: below,
                        itself: false,
                    })
                    .ok_or("a class without a variant")?;
                    format!("{}(x)", v.path)
                }
            };
            let _ = write!(
                text,
                "\nimpl{bounds} From<{from}> for {to} {{\n    fn from(x: {from}) -> Self {{\n        {}\n    }}\n}}\n",
                indented(&value, 8)
            );
            // An object of exactly that class, which has others below it.
            if let Some(v) = find(Leaf {
                id: below,
                itself: true,
            }) {
                let from = self
                    .names
                    .path(&self.decls, &self.module(id), below, "Object");
                let from = format!("{from}{}", angle(&self.at(id).generics(below)?, false));
                let _ = write!(
                    text,
                    "\nimpl{bounds} From<{from}> for {to} {{\n    fn from(x: {from}) -> Self {{\n        {}(x)\n    }}\n}}\n",
                    v.path
                );
            }
        }
        self.header(id).push_str(&text);
        Ok(())
    }

    /// The type parameters, the source and the target of a `From` a type
    /// below. `None` for one that is no type of its own.
    fn widening(&self, id: Id, below: Id) -> Result<Option<(String, String, String)>, String> {
        if matches!(self.decls[below].form, Form::Body(_) | Form::Names) {
            return Ok(None);
        }
        let types = self.at(id);
        let generics = types.generics(below)?;
        let from = format!(
            "{}{}",
            self.names.path(&self.decls, types.module, below, ""),
            angle(&generics, false)
        );
        let args = self.decls.args_above(below, id).unwrap_or_default();
        let args: Vec<String> = args
            .iter()
            .map(|a| types.owned(a))
            .collect::<Result<_, _>>()?;
        let mut to = self.names.types[id].clone();
        if !args.is_empty() {
            let _ = write!(to, "<{}>", args.join(", "));
        }
        Ok(Some((angle(&generics, true), from, to)))
    }

    /// `as_circle()` for `instanceof` and casts to a type below, and
    /// `from_v` for one from `java.lang.Object`.
    fn narrowing(&mut self, id: Id) -> Result<(), String> {
        let name = self.names.types[id].clone();
        let (_, plain) = self.own_generics(id, "")?;
        let variants = self.variants(id)?;
        let taken: Vec<String> = self
            .names
            .of_type(&self.decls, id)
            .iter()
            .map(|n| n.to_string())
            .collect();
        let mut given = names::Given::default();
        taken.iter().for_each(|n| given.reserve(n.clone()));
        let mut puts = Vec::new();
        for below in self.decls.below(id) {
            if !matches!(
                self.decls[below].form,
                Form::Value | Form::Handle | Form::Enum | Form::Closed | Form::Exception
            ) {
                continue;
            }
            let leaves = self.decls.leaves(below);
            let inside: Vec<&Variant> = variants
                .iter()
                .filter(|v| leaves.contains(&v.leaf))
                .collect();
            if self.decls[below].form == Form::Exception && inside.is_empty() {
                continue;
            }
            let mut arms: Vec<(String, String)> = inside
                .iter()
                .map(|v| {
                    let closed = self.decls[below].form == Form::Closed;
                    let value = if closed {
                        "Some(x.clone().into())"
                    } else {
                        "Some(x.clone())"
                    };
                    (format!("{}(x)", v.path), value.to_string())
                })
                .collect();
            if inside.len() < variants.len() {
                arms.push(("_".into(), "None".into()));
            }
            // The arguments of the type below, as the enum has them.
            let mut holds = self.names.path(&self.decls, &self.module(id), below, "");
            let args = self.decls.args_above(below, id).unwrap_or_default();
            let params = self.decls[id].type_params();
            let own: Vec<String> = self.decls[below]
                .type_params()
                .iter()
                .map(|p| {
                    let at = args
                        .iter()
                        .position(|a| matches!(a, Type::TypeParam { name } if name == p));
                    super::types::type_param(at.and_then(|at| params.get(at)).unwrap_or(p))
                })
                .collect();
            if !own.is_empty() {
                let _ = write!(holds, "<{}>", own.join(", "));
            }
            let function = given.give(
                format!("as_{}", names::snake_plain(&self.names.types[below])),
                |_| vec![],
            );
            let signature = format!("pub fn {function}(&self) -> Option<{holds}>");
            puts.push((function, signature, matching("self", &arms)));
        }
        if plain.is_empty() {
            let one = |v: &Variant| match v.leaf.itself {
                true => format!("v.downcast::<{}>().map({name}::from)", v.holds),
                false => format!(
                    "{}.map({name}::from)",
                    self.downcast(id, v.leaf.id, &v.holds)
                ),
            };
            let tries: Vec<String> = variants.iter().map(one).collect();
            let body = match tries.split_first() {
                None => "None".to_string(),
                Some((first, rest)) => {
                    let rest = rest.iter().map(|t| format!("\n    .or_else(|| {t})"));
                    format!("{first}{}", rest.collect::<String>())
                }
            };
            puts.push((
                "from_v".into(),
                format!("pub fn from_v(v: &jvm::V) -> Option<{name}>"),
                body,
            ));
        }
        let java = self.decls[id].name.to_string();
        for (function, signature, body) in puts {
            self.put(id, Put::rule(&name, &function, &java, signature, &body));
        }
        Ok(())
    }

    /// The method `at` of a type at or above `from`, with the type arguments
    /// it has there.
    pub(super) fn seen(&self, from: Id, at: (Id, usize)) -> Result<Seen, String> {
        let decl = &self.decls[at.0];
        let m = &decl.methods[at.1];
        let types = self.at(from);
        let args = self.decls.args_above(from, at.0).unwrap_or_default();
        let with = |ty: &Type| substitute(ty, decl.type_params(), &args);
        let name = self.names.methods[at.0][at.1].clone();
        let Some(f) = m.func else {
            let field: &ClassField = decl.fields()[m.field.unwrap_or_default()];
            let returns = with(&field.ty);
            let sig = Sig {
                generics: String::new(),
                params: Vec::new(),
                returns: types.owned(&returns)?,
                raises: false,
            };
            return Ok(Seen { name, sig, returns });
        };
        let (sig, returns) = with_types(&types, f, &with)?;
        Ok(Seen { name, sig, returns })
    }

    /// The name of the function with the method's own code: a longer one
    /// when the short one goes by the object.
    pub(super) fn code_name(&self, at: (Id, usize)) -> String {
        let name = &self.names.methods[at.0][at.1];
        let m = &self.decls[at.0].methods[at.1];
        if m.is_static || m.private || !self.decls.overridden(at.0, m.group) {
            return name.clone();
        }
        let long = naming::apart(format!(
            "{}_{}",
            names::snake_plain(&self.names.types[at.0]),
            names::bare(name)
        ));
        let of_type = self.names.of_type(&self.decls, at.0);
        names::unique(long, |n| of_type.contains(n))
    }

    /// A call of `to` in the body of `from`, on the object `of`, with the
    /// parameters of `from`.
    pub(super) fn hand_on(
        &self,
        id: Id,
        of: &str,
        name: &str,
        from: &Seen,
        to: &Seen,
    ) -> Result<String, String> {
        let mut args = Vec::new();
        for ((name, have), (_, want)) in from.sig.params.iter().zip(&to.sig.params) {
            args.push(argument(name, have, want)?);
        }
        let call = format!("{of}.{name}({})", args.join(", "));
        self.at(id).answer(
            &call,
            (&to.returns, to.sig.raises),
            (&from.returns, from.sig.raises),
        )
    }

    /// The function that callers of a method of a [`Form::Closed`] type use,
    /// when a class behind it has code of its own: `at` is the method where
    /// it is declared, here or above.
    pub(super) fn dispatch(&self, id: Id, at: (Id, usize)) -> Result<String, String> {
        let m = &self.decls[at.0].methods[at.1];
        let seen = self.seen(id, at)?;
        let x = seen.sig.free("x");
        let mut arms = Vec::new();
        for v in self.variants(id)? {
            let value = if v.leaf.id == id {
                self.own_code(id, m.group, &seen)?
            } else {
                let target = self.reached(v.leaf.id, m.group).ok_or_else(|| {
                    format!(
                        "{} without the method {}",
                        self.decls[v.leaf.id].name, m.java
                    )
                })?;
                let to = self.seen_by(id, v.leaf.id, target)?;
                let of = match v.leaf.itself {
                    true => format!(
                        "{}::from({x}.clone())",
                        self.names
                            .path(&self.decls, &self.module(id), v.leaf.id, "")
                    ),
                    false => x.clone(),
                };
                self.hand_on(id, &of, &to.name, &seen, &to)?
            };
            arms.push((format!("{}({x})", v.path), indented(&value, 4)));
        }
        Ok(matching("self", &arms))
    }

    /// The code that an object of exactly the class `id` has for `group`,
    /// called on `self` in the function `seen`.
    pub(super) fn own_code(&self, id: Id, group: usize, seen: &Seen) -> Result<String, String> {
        let Some(code) = self.decls.implementation(id, group) else {
            return self.jdk_code(id, group, seen);
        };
        let to = self.seen(id, code)?;
        let of = match code.0 == id {
            true => "self".to_string(),
            false => {
                let up = self.names.path(&self.decls, &self.module(id), code.0, "");
                format!("{up}::from(self.clone())")
            }
        };
        self.hand_on(id, &of, &self.code_name(code), seen, &to)
    }

    /// What `id` has for a method that an interface declares and no class of
    /// the program has code for: `java.lang.Object` and `java.lang.Enum` may
    /// have it (`interface Named { String name(); }` of an enum).
    fn jdk_code(&self, id: Id, group: usize, seen: &Seen) -> Result<String, String> {
        let decl = &self.decls[id];
        let signature = self.decls.signature(group).unwrap_or_default();
        let is_enum = decl.form == Form::Enum;
        let is_exception = decl.form == Form::Exception;
        let int = Type::JvmInt { bits: 32 };
        let (call, gives) = match signature {
            "getMessage()" if is_exception => (
                "self.throwable.as_ref().get_message()",
                Type::JvmNullable {
                    target: Box::new(Type::String),
                },
            ),
            "toString()" if is_exception => (
                "jvm::Object::to_jstring(self.throwable.as_ref())",
                Type::String,
            ),
            "hashCode()" if is_exception => {
                ("jvm::Object::hash_code(self.throwable.as_ref())", int)
            }
            "name()" if is_enum => ("jvm::JString::from(jvm::Enum::name(self))", Type::String),
            "ordinal()" if is_enum => ("jvm::Enum::ordinal(self)", int),
            "toString()" => ("jvm::Object::to_jstring(self)", Type::String),
            "hashCode()" => ("jvm::Object::hash_code(self)", int),
            // Every constant of the enum has a body with the method, or no
            // object is of exactly this class.
            _ if is_enum || decl.jvm.kind == JvmKind::Interface => {
                return Ok("unreachable!(\"no object is of this class alone\")".into());
            }
            _ if has(&decl.jvm.modifiers, "abstract") => {
                return Ok("unreachable!(\"no object is of this class alone\")".into());
            }
            _ => {
                return Err(format!(
                    "the method {signature} of an interface, which {} has from the JDK",
                    decl.name
                ));
            }
        };
        let to = (&seen.returns, seen.sig.raises);
        self.at(id).answer(call, (&gives, false), to)
    }

    /// The function that callers of a method of an enum use, when the body
    /// of a constant overrides it.
    pub(super) fn enum_dispatch(&self, id: Id, at: (Id, usize)) -> Result<String, String> {
        let group = self.decls[at.0].methods[at.1].group;
        let seen = self.seen(id, at)?;
        let variants = self.variants_of(id);
        let mut arms = Vec::new();
        for (constant, variant) in self.decls[id].jvm.constants.iter().zip(&variants) {
            let body = constant
                .body
                .as_ref()
                .and_then(|b| self.decls.find(self.decls[id].file, b));
            let own = body.and_then(|b| {
                let found = self.decls[b]
                    .methods
                    .iter()
                    .position(|m| m.group == group && !m.is_abstract)?;
                Some((b, found))
            });
            let Some((body, own)) = own else { continue };
            let to = self.seen_by(id, body, (body, own))?;
            let name = &self.body_names(id, body)[own];
            let value = self.hand_on(id, "self", name, &seen, &to)?;
            arms.push((
                format!("{}::{variant}", self.names.types[id]),
                indented(&value, 4),
            ));
        }
        if arms.len() < variants.len() {
            arms.push(("_".into(), indented(&self.own_code(id, group, &seen)?, 4)));
        }
        Ok(matching("self", &arms))
    }

    /// The names of the methods in the body of an enum constant: those of
    /// the enum hold them all.
    pub(super) fn body_names(&self, id: Id, body: Id) -> Vec<String> {
        let mut given = names::Given::default();
        self.names
            .of_type(&self.decls, id)
            .iter()
            .for_each(|n| given.reserve(n.to_string()));
        let constants = self.decls[id]
            .jvm
            .constants
            .iter()
            .zip(self.variants_of(id));
        let mut found = Vec::new();
        for (constant, variant) in constants {
            let Some(at) = constant
                .body
                .as_ref()
                .and_then(|b| self.decls.find(self.decls[id].file, b))
            else {
                continue;
            };
            let names = self.names.methods[at].iter().map(|m| {
                let long = format!("{}_{}", names::snake_plain(&variant), names::bare(m));
                given.give(naming::apart(long), |_| vec![])
            });
            let names: Vec<String> = names.collect();
            if at == body {
                found = names;
            }
        }
        found
    }

    /// The method of `group` that an object of the class `id` answers to:
    /// where it is declared, nearest first. That of a superclass and that of
    /// an interface it knows nothing of can be one function of `id`, by their
    /// name: then it has the parameters of the nearest.
    fn reached(&self, id: Id, group: usize) -> Option<(Id, usize)> {
        let mut ids = vec![id];
        ids.extend(self.decls.above(id));
        let nearest = |is: &dyn Fn(Id, usize) -> bool| {
            ids.iter().find_map(|d| {
                let mut all = 0..self.decls[*d].methods.len();
                Some((*d, all.find(|at| is(*d, *at))?))
            })
        };
        let found = nearest(&|d, at| self.decls[d].methods[at].group == group)?;
        if self.decls.superclass(id).is_none() {
            return Some(found);
        }
        let name = &self.names.methods[found.0][found.1];
        nearest(&|d, at| {
            let m = &self.decls[d].methods[at];
            !m.is_static && !m.private && self.names.methods[d][at] == *name
        })
    }

    /// [`Gen::seen`] of a method of `leaf`, in the module of `id` and with
    /// the type parameters of `id`.
    fn seen_by(&self, id: Id, leaf: Id, at: (Id, usize)) -> Result<Seen, String> {
        let mut seen = self.seen(leaf, at)?;
        // The texts are only compared, so they have to be those of one
        // module; the parameters of the two types may differ by name.
        let params = self.decls[leaf].type_params();
        let args = self.decls.args_above(leaf, id).unwrap_or_default();
        let own = self.decls[id].type_params();
        let there: Vec<Type> = params
            .iter()
            .map(|p| {
                let at = args
                    .iter()
                    .position(|a| matches!(a, Type::TypeParam { name } if name == p));
                let name = at.and_then(|at| own.get(at)).unwrap_or(p);
                Type::TypeParam { name: name.clone() }
            })
            .collect();
        let with = |ty: &Type| substitute(ty, params, &there);
        let types = self.at(id);
        let m = &self.decls[at.0].methods[at.1];
        let above = self.decls.args_above(leaf, at.0).unwrap_or_default();
        if let Some(f) = m.func {
            let params = self.decls[at.0].type_params();
            let with = |ty: &Type| with(&substitute(ty, params, &above));
            (seen.sig, seen.returns) = with_types(&types, f, &with)?;
        } else {
            seen.returns = with(&seen.returns);
            seen.sig.returns = types.owned(&seen.returns)?;
        }
        Ok(seen)
    }

    /// The methods a type has from those above it, each of which goes to the
    /// code that the object has for it.
    pub(super) fn inherited(&mut self, id: Id) -> Result<(), String> {
        let ty = self.names.types[id].clone();
        if let Some(two) = self.apart(id) {
            let [one, other] = two.map(|(of, at)| &self.decls[of].methods[at]);
            let what = match one.signature == other.signature {
                true => "give",
                false => "take",
            };
            let [of, by] = two.map(|(of, _)| &self.decls[of].name);
            return Err(format!(
                "the class {} with the method {} of {of} and that of {by}, which differ in what they {what}",
                self.decls[id].name, one.java
            ));
        }
        let mut given: BTreeSet<String> = self.names.methods[id].iter().cloned().collect();
        let form = self.decls[id].form;
        for at in self.decls.inherited(id) {
            let m = &self.decls[at.0].methods[at.1];
            let (group, java) = (m.group, format!("{}.{}", self.decls[at.0].name, m.java));
            let seen = self.seen(id, at)?;
            if !given.insert(seen.name.clone()) {
                continue;
            }
            let body = match form {
                Form::Closed => self.dispatch(id, at)?,
                Form::Open if self.is_open_method(id, at) => {
                    format!("self.0.{}({})", seen.name, seen.sig.arguments())
                }
                Form::Enum if self.decls.overridden(id, group) => self.enum_dispatch(id, at)?,
                Form::Exception if self.decls[at.0].form != Form::Exception => {
                    match self.decls.overridden(id, group) {
                        true => self.exception_dispatch(id, at)?,
                        false => self.own_code(id, group, &seen)?,
                    }
                }
                // A class below may have code of its own: the one above asks.
                Form::Exception => {
                    let up = self.names.path(&self.decls, &self.module(id), at.0, "");
                    let of = format!("{up}::from(self.clone())");
                    self.hand_on(id, &of, &seen.name, &seen, &self.seen(id, at)?)?
                }
                _ => self.own_code(id, group, &seen)?,
            };
            let signature = seen.sig.text(true, &seen.name, true);
            self.put(id, Put::rule(&ty, &seen.name, &java, signature, &body));
            self.super_calls(id, at)?;
        }
        Ok(())
    }

    /// Two methods for which the class `id` has one function, as they have one
    /// name, though the JVM runs other code for each: the nearest one of a
    /// class, its own or one above it, and another one or that of an
    /// interface. In a `Named<String>` its `Object who(T)` is not the `String
    /// who(Object)` of a superclass, also where the class next to it is a
    /// `Named<Object>` and overrides the two together.
    fn apart(&self, id: Id) -> Option<[(Id, usize); 2]> {
        let decls = &self.decls;
        let classes: Vec<Id> =
            std::iter::successors(Some(id), |class| decls.superclass(*class)).collect();
        if classes.len() == 1 {
            return None;
        }
        let name = |(of, at): (Id, usize)| &self.names.methods[of][at];
        let method = |(of, at): (Id, usize)| &decls[of].methods[at];
        let methods = |of: Id| {
            let all = (0..decls[of].methods.len()).map(move |at| (of, at));
            all.filter(|at| !method(*at).is_static && !method(*at).private)
        };
        let own: Vec<(Id, usize)> = classes.into_iter().flat_map(methods).collect();
        let mut nearest = BTreeMap::new();
        for at in &own {
            nearest.entry(name(*at)).or_insert(*at);
        }
        let is_interface = |of: &Id| decls[*of].jvm.kind == JvmKind::Interface;
        let asked = decls.above(id).into_iter().filter(is_interface);
        let mut all = own.iter().copied().chain(asked.flat_map(methods));
        all.find_map(|other| {
            let taken = *nearest.get(name(other))?;
            let runs = |at: &(Id, usize)| {
                *at == taken || decls.overrides(method(taken), at.0, method(*at))
            };
            let one = if method(taken).is_abstract {
                // It never runs: a class below has the code.
                true
            } else if is_interface(&other.0) {
                let mut answers = own.iter().filter(|at| decls.same_in(id, **at, other));
                answers.any(runs)
            } else {
                // One of the same signature that is not overridden is of
                // another package: its class calls it whatever the object is.
                let hidden = method(other).signature == method(taken).signature;
                hidden || method(other).is_abstract || runs(&other)
            };
            (!one).then_some([taken, other])
        })
    }

    /// `super.describe()` in the class `id`: `super_describe`. The method is
    /// its own or, at `at`, that of a class above: then a class below can have
    /// another one, which `self.describe()` is. `Shape.super.describe()` has
    /// that name too, unless the class also calls the method of another one
    /// above it: then it is `shape_super_describe`.
    ///
    /// The plain `super` in a method of an enum is `java.lang.Enum`, of which
    /// it can override `toString()` alone: that gives the name of the
    /// constant. In the body of a constant `super` is the enum. With both
    /// there are `enum_super_to_string` and `shape_super_to_string`.
    pub(super) fn super_calls(&mut self, id: Id, at: (Id, usize)) -> Result<(), String> {
        let m = &self.decls[at.0].methods[at.1];
        let (own, java, signature) = (m.group, m.java, &m.signature);
        let named = self.decls[id].of_super.get(java);
        let Some(named) = named.filter(|_| !m.is_static) else {
            return Ok(());
        };
        let is_enum = self.decls[id].jvm.kind == JvmKind::Enum;
        let constants = &self.decls[id].subs;
        let of_enum = is_enum && constants.iter().any(|c| self.decls[*c].asks_super(java));
        let of_java = is_enum
            && signature == "toString()"
            && (self.decls[id].asks_super(java) || named.iter().any(|n| !n.is_empty()));
        // Whose `super` it is, and where the code of its method is.
        let mut calls: BTreeMap<Option<Id>, (Id, usize)> = BTreeMap::new();
        for name in named {
            let interface = self.decls.super_interface(id, name)?;
            let there = interface.and_then(|i| self.decls.group_in(i, signature));
            let group = there.unwrap_or(own);
            // The plain `super` is the superclass and never an interface.
            let class = match is_enum {
                true => (of_enum && name.is_empty()).then_some(id),
                false => self.decls.superclass(id),
            };
            let above = interface.or(class);
            let code = above.and_then(|a| self.decls.implementation(a, group));
            calls.extend(code.map(|code| (interface, code)));
        }
        // One without code here is the `super` of another overload.
        let all = calls.len() == named.len();
        let one = all && calls.values().collect::<BTreeSet<_>>().len() == 1;
        for (interface, code) in calls {
            let interface = interface.filter(|_| !one);
            let whose = interface.or(of_java.then_some(id));
            self.super_call(id, at, whose, code)?;
            if one {
                break;
            }
        }
        if of_java {
            let sig = self.seen(id, at)?.sig;
            let sig = Sig {
                returns: "jvm::JString".into(),
                raises: false,
                ..sig
            };
            let whose = of_enum.then_some("Enum");
            self.put_super(id, at, whose, &sig, "jvm::Enum::name(self).into()");
        }
        Ok(())
    }

    /// One of the functions of [`Gen::super_calls`], which runs `code`; it has
    /// the name of the type `whose` when that is there.
    fn super_call(
        &mut self,
        id: Id,
        at: (Id, usize),
        whose: Option<Id>,
        code: (Id, usize),
    ) -> Result<(), String> {
        let seen = self.seen(id, at)?;
        let to = self.seen(id, code)?;
        let up = self.names.path(&self.decls, &self.module(id), code.0, "");
        let of = format!("{up}::from(self.clone())");
        // The one above gives what it says, not what this class makes of it.
        let from = Seen {
            name: String::new(),
            sig: Sig {
                returns: to.sig.returns.clone(),
                raises: to.sig.raises,
                ..seen.sig.clone()
            },
            returns: to.returns.clone(),
        };
        let body = self.hand_on(id, &of, &self.code_name(code), &from, &to)?;
        let whose = whose.and_then(|i| self.decls[i].simple());
        self.put_super(id, at, whose, &from.sig, &body);
        Ok(())
    }

    /// `super_describe` in `id`, or `shape_super_describe` when it says
    /// `whose` it is.
    fn put_super(&mut self, id: Id, at: (Id, usize), whose: Option<&str>, sig: &Sig, body: &str) {
        let java = self.decls[at.0].methods[at.1].java;
        let named = &self.names.methods[at.0][at.1];
        let of_type = self.names.of_type(&self.decls, id);
        let (before, java) = match whose {
            Some(whose) => (
                format!("{}_", names::snake_plain(whose)),
                format!("{}: {whose}.super.{java}", self.decls[id].name),
            ),
            None => (
                String::new(),
                format!("{}.super.{java}", self.decls[id].name),
            ),
        };
        let name = format!("{before}super_{}", names::bare(named));
        let name = names::unique(name, |n| of_type.contains(n));
        let ty = self.names.types[id].clone();
        self.put(
            id,
            Put::rule(&ty, &name, &java, sig.text(true, &name, true), body),
        );
    }

    /// A type that a lambda can be, or a class with type arguments of its
    /// own: a trait of its methods, and a handle of any object that has
    /// them.
    pub(super) fn open(&mut self, id: Id) -> Result<(), String> {
        let name = self.names.types[id].clone();
        let (bounds, plain) = self.own_generics(id, "")?;
        let doc = self.doc(id, ": any object that has its methods.");
        let methods = self.open_methods(id);
        let functional = self.decls.functional(id);
        let mut text = format!(
            "{doc}#[derive(Clone)]\npub struct {name}{bounds}(Rc<dyn {name}Methods{plain}>, jvm::V);\n\n/// What an object of [`{name}`] does by its class.\npub trait {name}Methods{bounds} {{\n"
        );
        for at in &methods {
            let seen = self.seen(id, *at)?;
            let _ = writeln!(text, "    {};", seen.sig.text(false, &seen.name, true));
        }
        text.push_str("}\n");
        let _ = write!(
            text,
            "\nimpl{bounds} jvm::Object for {name}{plain} {{\n    fn class_name(&self) -> &str {{\n        self.1.class_name()\n    }}\n\n    fn equals(&self, other: &Self) -> bool {{\n        self.1.equals(&other.1)\n    }}\n\n    fn hash_code(&self) -> i32 {{\n        self.1.hash_code()\n    }}\n\n    fn to_jstring(&self) -> jvm::JString {{\n        self.1.to_jstring()\n    }}\n\n    fn compare_to(&self, other: &Self) -> Option<i32> {{\n        self.1.compare_to(&other.1)\n    }}\n\n    fn same(&self, other: &Self) -> bool {{\n        self.1.same(&other.1)\n    }}\n\n    fn to_v(&self) -> jvm::V {{\n        self.1.clone()\n    }}\n{}}}\n",
            match self.decls[id].asks {
                true => "\n    fn asks(&self) -> bool {\n        self.1.asks()\n    }\n",
                false => "",
            }
        );
        self.header(id).push_str(&text);
        for below in self.decls.below(id) {
            self.open_member(id, below, &methods)?;
        }
        if let Some(one) = functional {
            self.lambda(id, one, &methods)?;
        }
        let java = self.decls[id].name.to_string();
        if plain.is_empty() {
            let (mut tries, mut generic) = (Vec::new(), Vec::new());
            for below in self.decls.below(id) {
                let up = self.names.path(&self.decls, &self.module(id), below, "");
                if !self.decls[below].type_params().is_empty() {
                    generic.push(format!("{:?}", self.decls[below].jvm.binary_name));
                    continue;
                }
                if !matches!(self.decls[below].form, Form::Body(_) | Form::Names) {
                    tries.push(format!(
                        "{}.map({name}::from)",
                        self.downcast(id, below, &up)
                    ));
                }
            }
            if functional.is_some() {
                tries.push(format!("v.downcast::<{name}Lambda>().map({name}::from)"));
            }
            let mut body = tries.first().cloned().unwrap_or("None".into());
            for t in tries.iter().skip(1) {
                let _ = write!(body, "\n    .or_else(|| {t})");
            }
            if !generic.is_empty() {
                // Java knows a `Box` whatever is in it, and Rust each one
                // with what is in it.
                body = format!(
                    "if [{}].contains(&jvm::Object::class_name(v)) {{\n    jvm::unsupported(\"an object of a class with type parameters as {}\");\n}}\n{body}",
                    generic.join(", "),
                    self.decls[id].jvm.binary_name
                );
            }
            let signature = format!("pub fn from_v(v: &jvm::V) -> Option<{name}>");
            self.put(id, Put::rule(&name, "from_v", &java, signature, &body));
        }
        Ok(())
    }

    /// The methods an object of an open type answers by its class: those
    /// without code, and those that some type overrides.
    fn open_methods(&self, id: Id) -> Vec<(Id, usize)> {
        let own = (0..self.decls[id].methods.len()).map(|at| (id, at));
        own.chain(self.decls.inherited(id))
            .filter(|(d, at)| {
                let m = &self.decls[*d].methods[*at];
                !m.is_static && !m.private && (m.is_abstract || self.decls.overridden(*d, m.group))
            })
            .collect()
    }

    pub(super) fn is_open_method(&self, id: Id, at: (Id, usize)) -> bool {
        self.open_methods(id).contains(&at)
    }

    /// The method `at` of `below`, a type below `id`, as `id` sees it.
    pub(super) fn seen_below(&self, id: Id, below: Id, at: usize) -> Result<Seen, String> {
        self.seen_by(id, below, (below, at))
    }

    /// `v`, any object, as a type of the program: an `Option`.
    pub(super) fn downcast(&self, id: Id, of: Id, path: &str) -> String {
        match self.decls[of].form {
            Form::Closed | Form::Open => format!(
                "{}::from_v(v)",
                self.names.path(&self.decls, &self.module(id), of, "")
            ),
            Form::Exception => {
                format!("v.downcast::<jvm::Throwable>().and_then(|e| {path}::catch(&e))")
            }
            _ => format!("v.downcast::<{path}>()"),
        }
    }

    /// The methods of the open type `id` for a class, enum or interface
    /// below it, and the way from one to the other.
    fn open_member(&mut self, id: Id, below: Id, methods: &[(Id, usize)]) -> Result<(), String> {
        let Some((bounds, from, to)) = self.widening(id, below)? else {
            return Ok(());
        };
        let args = to
            .split_once('<')
            .map_or(String::new(), |(_, a)| format!("<{a}"));
        let name = self.names.types[id].clone();
        let there = self.decls.args_above(below, id).unwrap_or_default();
        let mut text = format!("\nimpl{bounds} {name}Methods{args} for {from} {{\n");
        for (i, at) in methods.iter().enumerate() {
            let group = self.decls[at.0].methods[at.1].group;
            let wanted = self.seen_with(id, *at, &there)?;
            let target = self
                .reached(below, group)
                .ok_or("an object without a method of its interface")?;
            let mut to = self.seen_by(below, below, target)?;
            // Both texts as the module of the interface writes them.
            let there = self.decls.args_above(below, target.0).unwrap_or_default();
            to.sig = self.seen_in(id, target, &there)?.sig;
            let of = self.names.path(&self.decls, &self.module(id), below, "");
            let mut given = Vec::new();
            for ((name, have), (_, want)) in wanted.sig.params.iter().zip(&to.sig.params) {
                given.push(argument(name, have, want)?);
            }
            let comma = if given.is_empty() { "" } else { ", " };
            let call = format!("{of}::{}(self{comma}{})", to.name, given.join(", "));
            let body = self.at(id).answer(
                &call,
                (&to.returns, to.sig.raises),
                (&wanted.returns, wanted.sig.raises),
            )?;
            let _ = write!(
                text,
                "{}    {} {{\n        {}\n    }}\n",
                if i > 0 { "\n" } else { "" },
                wanted.sig.text(false, &wanted.name, true),
                indented(&body, 8)
            );
        }
        let _ = write!(
            text,
            "}}\n\nimpl{bounds} From<{from}> for {to} {{\n    fn from(x: {from}) -> Self {{\n        let object = jvm::v(&x);\n        {name}(Rc::new(x), object)\n    }}\n}}\n"
        );
        self.header(id).push_str(&text);
        Ok(())
    }

    /// The method `at` with `args` for the type parameters of `id`.
    fn seen_with(&self, id: Id, at: (Id, usize), args: &[Type]) -> Result<Seen, String> {
        let up = self.decls.args_above(id, at.0).unwrap_or_default();
        let params = self.decls[id].type_params();
        let there: Vec<Type> = up.iter().map(|ty| substitute(ty, params, args)).collect();
        self.seen_in(id, at, &there)
    }

    /// The method `at` with `args` for the type parameters of the type that
    /// declares it, as the module of `id` writes it.
    fn seen_in(&self, id: Id, at: (Id, usize), args: &[Type]) -> Result<Seen, String> {
        let decl = &self.decls[at.0];
        let types = self.at(id);
        let with = |ty: &Type| substitute(ty, decl.type_params(), args);
        let name = self.names.methods[at.0][at.1].clone();
        let m = &decl.methods[at.1];
        let Some(f) = m.func else {
            let returns = with(&decl.fields()[m.field.unwrap_or_default()].ty);
            let sig = Sig {
                generics: String::new(),
                params: Vec::new(),
                returns: types.owned(&returns)?,
                raises: false,
            };
            return Ok(Seen { name, sig, returns });
        };
        let (sig, returns) = with_types(&types, f, &with)?;
        Ok(Seen { name, sig, returns })
    }

    /// The handle of a lambda for the functional interface `id`, whose one
    /// method without code is `one`: `Rule::from_fn(|name| ..)`.
    fn lambda(&mut self, id: Id, one: (Id, usize), methods: &[(Id, usize)]) -> Result<(), String> {
        let name = self.names.types[id].clone();
        let (bounds, plain) = self.own_generics(id, "Lambda")?;
        let seen = self.seen(id, one)?;
        let params: Vec<&str> = seen.sig.params.iter().map(|(_, ty)| ty.as_str()).collect();
        let gives = match (seen.sig.raises, seen.sig.returns.as_str()) {
            (true, ty) => format!(" -> Result<{ty}, jvm::Throwable>"),
            (false, "()") => String::new(),
            (false, ty) => format!(" -> {ty}"),
        };
        let call = format!("Fn({}){gives}", params.join(", "));
        let mut text = format!(
            "\n/// A lambda or method reference as a [`{name}`].\n#[derive(Clone)]\npub struct {name}Lambda{bounds}(Rc<dyn {call}>);\n\nimpl{bounds} jvm::Object for {name}Lambda{plain} {{\n    fn class_name(&self) -> &str {{\n        \"a lambda\"\n    }}\n\n    fn equals(&self, other: &Self) -> bool {{\n        Rc::ptr_eq(&self.0, &other.0)\n    }}\n\n    fn hash_code(&self) -> i32 {{\n        jvm::hash::identity(&self.0)\n    }}\n\n    fn to_jstring(&self) -> jvm::JString {{\n        jvm::identity_text(self.class_name())\n    }}\n}}\n\nimpl{bounds} {name}Methods{plain} for {name}Lambda{plain} {{\n"
        );
        for (i, at) in methods.iter().enumerate() {
            let own = self.seen(id, *at)?;
            let body = if *at == one {
                format!("(self.0)({})", own.sig.arguments())
            } else {
                let group = self.decls[at.0].methods[at.1].group;
                let code = self
                    .decls
                    .implementation(id, group)
                    .ok_or("a lambda without a method of its interface")?;
                let to = self.seen(id, code)?;
                let of = match code.0 == id {
                    true => format!("{name}::from(self.clone())"),
                    false => format!(
                        "{}::from({name}::from(self.clone()))",
                        self.names.path(&self.decls, &self.module(id), code.0, "")
                    ),
                };
                self.hand_on(id, &of, &self.code_name(code), &own, &to)?
            };
            let _ = write!(
                text,
                "{}    {} {{\n        {}\n    }}\n",
                if i > 0 { "\n" } else { "" },
                own.sig.text(false, &own.name, true),
                indented(&body, 8)
            );
        }
        let _ = write!(
            text,
            "}}\n\nimpl{bounds} From<{name}Lambda{plain}> for {name}{plain} {{\n    fn from(x: {name}Lambda{plain}) -> Self {{\n        let object = jvm::v(&x);\n        {name}(Rc::new(x), object)\n    }}\n}}\n"
        );
        self.header(id).push_str(&text);
        let java = self.decls[id].name.to_string();
        let signature = format!("pub fn from_fn(f: impl {call} + 'static) -> {name}{plain}");
        let body = format!("{name}Lambda(Rc::new(f)).into()");
        self.put(id, Put::rule(&name, "from_fn", &java, signature, &body));
        Ok(())
    }
}

/// The signature of `f`, and what it gives, where `with` says what its types
/// are there. A parameter of the type `T` is a `&T` where the method is
/// declared, so it is a `&i32` for an `Integer`.
fn with_types(
    types: &Types,
    f: &Function,
    with: &dyn Fn(&Type) -> Type,
) -> Result<(Sig, Type), String> {
    let is_param = |ty: &Type| match ty {
        Type::JvmNullable { target } => matches!(**target, Type::TypeParam { .. }),
        ty => matches!(ty, Type::TypeParam { .. }),
    };
    let looked_at: Vec<bool> = f.params.iter().map(|p| is_param(&p.ty)).collect();
    let mut f = f.clone();
    for p in &mut f.params {
        p.ty = with(&p.ty);
    }
    f.returns = with(&f.returns);
    let mut sig = types.signature(&f, false, None, Vec::new())?;
    for ((_, text), looked_at) in sig.params.iter_mut().zip(looked_at) {
        if looked_at && !text.starts_with('&') {
            text.insert(0, '&');
        }
    }
    Ok((sig, f.returns))
}

/// The parameter `name`, whose type is written `have`, for one written
/// `want`.
pub(super) fn argument(name: &str, have: &str, want: &str) -> Result<String, String> {
    if have == want {
        return Ok(name.into());
    }
    let optional = |ty: &str| {
        ty.strip_prefix("Option<")
            .and_then(|t| t.strip_suffix('>'))
            .map(str::to_string)
    };
    // One type, or two names of one type parameter.
    let is_param = |ty: &str| ty.len() <= 2 && ty.chars().all(char::is_alphanumeric);
    let same = |have: &str, want: &str| have == want || is_param(have) && is_param(want);
    match (have.strip_prefix('&'), want.strip_prefix('&')) {
        (Some(have), Some(want)) => match (optional(have), optional(want)) {
            (Some(have), Some(want)) if same(&have, &want) => Ok(name.into()),
            (None, None) if same(have, want) => Ok(name.into()),
            (None, Some(inner)) if same(have, &inner) => Ok(format!("&Some({name}.clone())")),
            (Some(inner), None) if same(&inner, want) || want == "jvm::V" => Err(format!(
                "a method whose parameter {name} may be null for one whose may not"
            )),
            // Anything is an `Object`.
            (_, None) if want == "jvm::V" => Ok(format!("&jvm::v({name})")),
            (Some(_), Some(inner)) if inner == "jvm::V" => {
                Ok(format!("&{name}.as_ref().map(jvm::v)"))
            }
            (None, Some(inner)) if inner == "jvm::V" => Ok(format!("&Some(jvm::v({name}))")),
            _ if super::types::differ_in_null(have, want) => Err(format!(
                "a method whose parameter {name} is a {have} for one whose is a {want}"
            )),
            // A wider type.
            _ => Ok(format!("&{name}.clone().into()")),
        },
        (None, None) => match optional(want) {
            Some(inner) if inner == have => Ok(format!("Some({name})")),
            _ => Err(format!(
                "a method whose parameter {} is a {have} for one whose is a {want}",
                name.trim_start_matches('*')
            )),
        },
        // A number is one itself but where it stands for a type parameter.
        (Some(have), None) => argument(&format!("*{name}"), have, want),
        (None, Some(want)) => Ok(format!("&{}", argument(name, have, want)?)),
    }
}
