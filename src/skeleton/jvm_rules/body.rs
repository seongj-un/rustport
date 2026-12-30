//! The methods of each type, and what the prompt says about their code.

use std::fmt::Write as _;

use crate::ir::{Function, JvmKind, Type};
use crate::skeleton::{SlotKind, names};

use super::decls::{Form, Id, Meth};
use super::family::{Seen, argument};
use super::items::indented;
use super::{Gen, Put, library, naming, source, statics};

impl<'p> Gen<'p> {
    pub(super) fn methods(&mut self, id: Id) {
        for at in 0..self.decls[id].methods.len() {
            if let Err(reason) = self.method(id, at) {
                let f = self.decls[id].methods[at].func;
                let line = f.map_or(self.decls[id].line(), |f| f.snippet.span.line);
                self.stop(id, line, reason);
            }
        }
        if self.decls[id].form != Form::Names {
            self.attempt(id, |g| g.inherited(id));
        }
        if self.decls[id].form == Form::Enum {
            self.attempt(id, |g| g.constant_bodies(id));
        }
    }

    fn method(&mut self, id: Id, at: usize) -> Result<(), String> {
        let decl = &self.decls[id];
        let form = decl.form;
        let m = &decl.methods[at];
        let (is_static, is_abstract, group) = (m.is_static, m.is_abstract, m.group);
        let side = naming::static_side(&self.decls, &self.names, id);
        let owner = if is_static {
            side
        } else {
            self.names.types[id].clone()
        };
        let name = self.names.methods[id][at].clone();
        let seen = self.seen(id, (id, at))?;
        let Some(f) = m.func else {
            let fields = self.field_names(id, &mut names::Given::default());
            let (member, field) = &fields[m.field.unwrap_or_default()];
            let java = format!("{}.{}", decl.name, m.java);
            let copied = self.at(id).is_copy(&field.ty);
            let body = if copied {
                format!("self.{member}")
            } else {
                format!("self.{member}.clone()")
            };
            self.put(
                id,
                Put::rule(
                    &owner,
                    &name,
                    &java,
                    seen.sig.text(true, &name, true),
                    &body,
                ),
            );
            return Ok(());
        };
        if f.jvm
            .as_ref()
            .is_some_and(|j| statics::is_native(&j.modifiers))
        {
            return Err(format!("the native method {}.{}", decl.name, m.java));
        }
        let java = self.shown(id, f);
        let overridden = !is_static && !m.private && self.decls.overridden(id, group);
        let asks = is_abstract || overridden;
        if asks {
            let body = match form {
                Form::Closed => self.dispatch(id, (id, at))?,
                Form::Open => format!("self.0.{name}({})", seen.sig.arguments()),
                Form::Enum => self.enum_dispatch(id, (id, at))?,
                Form::Exception => self.exception_dispatch(id, (id, at))?,
                Form::Names | Form::Value | Form::Handle | Form::Body(_) => {
                    return Err(format!("the method {}.{} without code", decl.name, m.java));
                }
            };
            self.put(
                id,
                Put::rule(
                    &owner,
                    &name,
                    &java,
                    seen.sig.text(true, &name, true),
                    &body,
                ),
            );
        }
        if is_abstract {
            return self.super_calls(id, (id, at));
        }
        let guarded = is_static && self.guards(id);
        let code = match (asks, guarded) {
            (true, _) => self.code_name((id, at)),
            (_, true) => self.body_name(id, &name),
            _ => name.clone(),
        };
        let public = !guarded;
        let put = Put {
            owner: &owner,
            name: &code,
            java: java.clone(),
            kind: SlotKind::Method,
            signature: seen.sig.text(public, &code, !is_static),
            source: f.snippet.source.clone(),
            body: None,
            file_modes: f.file_modes.clone(),
            hints: facts(f, self.decls[id].type_params()),
        };
        self.put(id, put);
        if guarded {
            let body = format!(
                "{owner}::class_init();\n{owner}::{code}({})",
                seen.sig.arguments()
            );
            self.put(
                id,
                Put::rule(
                    &owner,
                    &name,
                    &java,
                    seen.sig.text(true, &name, false),
                    &body,
                ),
            );
        }
        self.super_calls(id, (id, at))
    }

    /// A name for the code of the function `name`, which another one of that
    /// name runs after the static initialiser.
    pub(super) fn body_name(&mut self, id: Id, name: &str) -> String {
        let name = format!("{}_body", names::bare(name));
        self.functions(id).give(name, |_| Vec::new())
    }

    /// The names that the functions of a type have.
    pub(super) fn functions(&mut self, id: Id) -> &mut names::Given {
        let (decls, names) = (&self.decls, &self.names);
        self.functions.entry(id).or_insert_with(|| {
            let mut given = names::Given::default();
            let methods = names.of_type(decls, id);
            methods.iter().for_each(|n| given.reserve(n.to_string()));
            let late = names.late[id].iter().filter(|_| decls[id].late);
            let constructors = names.constructors[id].iter().chain(late);
            constructors.for_each(|n| given.reserve(n.clone()));
            given
        })
    }

    /// `Main.add`, with the parameter types of one of several.
    fn shown(&self, id: Id, f: &Function) -> String {
        let decl = &self.decls[id];
        let many = decl.named.get(f.name.as_str()).is_some_and(|n| *n > 1);
        match f.jvm.as_ref().filter(|_| many) {
            Some(jvm) => format!("{}.{}", decl.name, jvm.signature),
            None => format!("{}.{}", decl.name, f.name),
        }
    }

    /// The methods in the bodies of an enum's constants (`PLUS { .. }`):
    /// functions of the enum.
    fn constant_bodies(&mut self, id: Id) -> Result<(), String> {
        let owner = self.names.types[id].clone();
        let bodies: Vec<Id> = self.decls[id].subs.clone();
        for body in bodies {
            let decl = &self.decls[body];
            let more = !decl.fields().is_empty()
                || !decl.jvm.instance_init.is_empty()
                || !decl.jvm.captures.is_empty();
            if more || !decl.statics().is_empty() {
                let line = decl.line();
                self.stop(
                    id,
                    line,
                    format!(
                        "a constant of the enum {} with fields of its own",
                        self.decls[id].name
                    ),
                );
                continue;
            }
            let names = self.body_names(id, body);
            for (at, name) in names.iter().enumerate() {
                let Some(f) = self.decls[body].methods[at].func else {
                    continue;
                };
                let seen: Seen = self.seen_below(id, body, at)?;
                let is_static = self.decls[body].methods[at].is_static;
                let put = Put {
                    owner: &owner,
                    name,
                    java: self.shown(body, f),
                    kind: SlotKind::Method,
                    signature: seen.sig.text(false, name, !is_static),
                    source: f.snippet.source.clone(),
                    body: None,
                    file_modes: f.file_modes.clone(),
                    hints: facts(f, self.decls[id].type_params()),
                };
                self.put(id, put);
            }
        }
        Ok(())
    }

    /// The interfaces of the JDK a class says it implements.
    pub(super) fn jdk_interfaces(&mut self, id: Id) -> Result<(), String> {
        let decl = &self.decls[id];
        let interfaces: Vec<(&'p String, &'p Vec<Type>)> = decl
            .jvm
            .implements
            .iter()
            .filter_map(|ty| match ty {
                Type::Runtime { name, args } => Some((name, args)),
                _ => None,
            })
            .collect();
        if let Some(Type::Runtime { name, .. }) = decl.class().and_then(|c| c.extends.as_ref())
            && decl.form != Form::Exception
            && !matches!(
                name.as_str(),
                "java.lang.Object" | "java.lang.Record" | "java.lang.Enum"
            )
        {
            return Err(format!("the class {}, which extends {name}", decl.name));
        }
        for (name, args) in interfaces {
            match name.as_str() {
                "java.lang.Comparable" => self.comparable(id, args)?,
                "java.lang.AutoCloseable" | "java.io.Closeable" | "java.io.Serializable" => {}
                _ if self.decls[id].jvm.kind == JvmKind::Interface => {
                    return Err(format!(
                        "the interface {}, which extends {name}",
                        self.decls[id].name
                    ));
                }
                "java.util.Iterator" | "java.lang.Iterable" => self.iterates(id, name, args)?,
                _ => self.function_object(id, name, args)?,
            }
        }
        Ok(())
    }

    /// `compareTo` answers for objects of the class itself: a class that
    /// compares itself with something else has no place in a sorted
    /// collection here.
    fn comparable(&self, id: Id, args: &[Type]) -> Result<(), String> {
        let own = match args {
            // `Comparable<Pair?>`: null comes in, as from an array that is
            // sorted, and it is still its own type.
            [Type::JvmNullable { target: ty }] => self.decls.named(ty),
            [ty] => self.decls.named(ty),
            _ => None,
        };
        let own = own.is_some_and(|(of, _)| of == id || self.decls.above(id).contains(&of));
        match own {
            true => Ok(()),
            false => Err(format!(
                "the class {}, which is Comparable to another type",
                self.decls[id].name
            )),
        }
    }

    /// The class's own code for a method of a JDK interface, by its Java
    /// name. A method the interface has code for is not one the runtime
    /// would ask the class for.
    fn answers(&self, id: Id, interface: &str, known: &[&str]) -> Result<Answers, String> {
        let prefix = format!("{interface}.");
        let of_it = |m: &Meth| {
            m.overridden().iter().any(|o| {
                let rest = o
                    .strip_prefix(&prefix)
                    .and_then(|rest| rest.split('(').next());
                rest.is_some_and(|n| !n.contains('.'))
            })
        };
        let mut found: Answers = Vec::new();
        let mut ids = vec![id];
        ids.extend(self.decls.above(id));
        for of in ids {
            for (at, m) in self.decls[of].methods.iter().enumerate() {
                if !of_it(m) {
                    continue;
                }
                if !known.contains(&m.java) {
                    return Err(format!(
                        "the class {}, which overrides {interface}.{}",
                        self.decls[id].name, m.java
                    ));
                }
                if !found.iter().any(|(java, _)| java == m.java) {
                    found.push((m.java.to_string(), (of, at)));
                }
            }
        }
        // What only a class below has would go unheard here.
        let below = self.decls.below(id);
        let more = below
            .iter()
            .flat_map(|of| &self.decls[*of].methods)
            .find(|m| of_it(m) && !found.iter().any(|(java, _)| java == m.java));
        match more {
            Some(m) => Err(format!(
                "the class {}, which has {interface}.{} only from a class below it",
                self.decls[id].name, m.java
            )),
            None => Ok(found),
        }
    }

    /// `impl jvm::Iterate` or `jvm::Iterable`, so that a `for` loop and the
    /// runtime can go through the elements.
    fn iterates(&mut self, id: Id, interface: &str, args: &[Type]) -> Result<(), String> {
        let iterator = interface == "java.util.Iterator";
        let known: &[&str] = if iterator {
            &["hasNext", "next", "remove"]
        } else {
            &["iterator"]
        };
        let answers = self.answers(id, interface, known)?;
        let types = self.at(id);
        let element = args
            .first()
            .ok_or_else(|| format!("the raw type {interface}"))?;
        let of = types.owned(element)?;
        let generics = types.generics(id)?;
        let (bounds, plain) = (
            super::types::angle(&generics, true),
            super::types::angle(&generics, false),
        );
        let ty = format!("{}{plain}", self.names.types[id]);
        let name = &self.names.types[id];
        let mut text = match iterator {
            true => format!("\nimpl{bounds} jvm::Iterate<{of}> for {ty} {{\n"),
            false => format!("\nimpl{bounds} jvm::Iterable<{of}> for {ty} {{\n"),
        };
        let mut first = true;
        for (java, at) in &answers {
            let seen = self.seen(id, *at)?;
            let call = format!("{name}::{}(self)", seen.name);
            let target = Type::Runtime {
                name: "java.util.Iterator".into(),
                args: args.to_vec(),
            };
            let (function, wanted, raises) = match java.as_str() {
                "hasNext" => ("has_next", Type::Boolean, false),
                "next" => ("next", element.clone(), true),
                "remove" => ("remove", Type::Void, true),
                _ => ("iterator", target, false),
            };
            let body = types.answer(&call, (&seen.returns, seen.sig.raises), (&wanted, raises))?;
            let gives = types.owned(&wanted)?;
            let gives = if raises {
                format!("Result<{gives}, jvm::Throwable>")
            } else {
                gives
            };
            let _ = write!(
                text,
                "{}    fn {function}(&self) -> {gives} {{\n        {}\n    }}\n",
                if first { "" } else { "\n" },
                indented(&body, 8)
            );
            first = false;
        }
        text.push_str("}\n");
        if iterator {
            let _ = write!(
                text,
                "\nimpl{bounds} From<{ty}> for jvm::Iterator<{of}> {{\n    fn from(x: {ty}) -> Self {{\n        jvm::Iterator::new(x)\n    }}\n}}\n"
            );
        }
        self.header(id).push_str(&text);
        Ok(())
    }

    /// A class that is a function to the JDK: `Comparator`, `Runnable` and
    /// the interfaces of `java.util.function`.
    fn function_object(&mut self, id: Id, interface: &str, args: &[Type]) -> Result<(), String> {
        const NAMES: &[&str] = &[
            "accept",
            "apply",
            "applyAsDouble",
            "applyAsInt",
            "applyAsLong",
            "compare",
            "get",
            "getAsBoolean",
            "getAsDouble",
            "getAsInt",
            "getAsLong",
            "run",
            "test",
        ];
        let Some((takes, gives)) = library::function_types(interface, args) else {
            return Err(format!(
                "the class {}, which implements {interface}",
                self.decls[id].name
            ));
        };
        let answers = self.answers(id, interface, NAMES)?;
        let [(_, at)] = answers[..] else {
            return Err(format!(
                "the class {}, which implements {interface}",
                self.decls[id].name
            ));
        };
        let types = self.at(id);
        let seen = self.seen(id, at)?;
        let mut given = Vec::new();
        let letters: Vec<String> = (0..takes.len()).map(|i| format!("a{i}")).collect();
        for ((letter, ty), (_, want)) in letters.iter().zip(&takes).zip(&seen.sig.params) {
            let have = types.owned(ty)?;
            given.push(match want.strip_prefix('&') {
                Some(_) => {
                    let text = argument(letter, &format!("&{have}"), want)?;
                    if text == *letter {
                        format!("&{letter}")
                    } else {
                        text
                    }
                }
                None => argument(letter, &have, want)?,
            });
        }
        let generics = types.generics(id)?;
        let (bounds, plain) = (
            super::types::angle(&generics, true),
            super::types::angle(&generics, false),
        );
        let ty = format!("{}{plain}", self.names.types[id]);
        let comma = if given.is_empty() { "" } else { ", " };
        let call = format!(
            "{}::{}(&x{comma}{})",
            self.names.types[id],
            seen.name,
            given.join(", ")
        );
        let body = types.answer(&call, (&seen.returns, seen.sig.raises), (&gives, true))?;
        let params: Vec<String> = letters
            .iter()
            .zip(&takes)
            .map(|(l, ty)| Ok(format!("{l}: {}", types.owned(ty)?)))
            .collect::<Result<_, String>>()?;
        let all: Vec<Type> = args.to_vec();
        let target = types.owned(&Type::Runtime {
            name: interface.to_string(),
            args: all,
        })?;
        let make = if interface == "java.util.Comparator" {
            "jvm::Comparator::new"
        } else {
            "Rc::new"
        };
        let text = format!(
            "\nimpl{bounds} From<{ty}> for {target} {{\n    fn from(x: {ty}) -> Self {{\n        {make}(move |{}| {})\n    }}\n}}\n",
            params.join(", "),
            indented(&body, 8)
        );
        self.header(id).push_str(&text);
        Ok(())
    }
}

/// The most characters of the exceptions that are named at one function. The
/// front end gives up to 64, and each function that calls one has them too.
const MOST_NAMED: usize = 1_000;

/// The names that fit, and how many more there are.
fn named(names: &[String]) -> String {
    let mut text = String::new();
    let mut long = 0;
    for (i, name) in names.iter().enumerate() {
        let comma = if i == 0 { "" } else { ", " };
        let next = format!("{comma}`{}`", crate::text::escape_controls(name));
        long += next.chars().count();
        if long > MOST_NAMED {
            let rest = names.len() - i;
            return match i {
                0 => format!("exceptions with long names ({rest})"),
                _ => format!("{text} and {rest} more"),
            };
        }
        text.push_str(&next);
    }
    text
}

/// What the prompt says about the code of a method or constructor of a type
/// with the parameters `around`, a sentence each: only what the code itself
/// does not show.
pub(super) fn facts(f: &Function, around: &[String]) -> Vec<String> {
    let mut facts = Vec::new();
    if !f.raises.is_empty() {
        let because = match f.throws_because.is_empty() {
            true => String::new(),
            false => format!(" ({})", f.throws_because.join("; ")),
        };
        facts.push(format!(
            "A call can end in {}{}: give it back as the `Err`.",
            named(&f.raises),
            crate::text::escape_controls(&because)
        ));
    }
    let traps = f.jvm.as_ref().map_or(&[][..], |j| &j.traps);
    if !traps.is_empty() {
        facts.push(format!(
            "Its own code can also end in {}, which nothing in the program catches: end such a call of the runtime with `.or_throw()`.",
            named(traps)
        ));
    }
    let words = source::tokens(&f.snippet.source, 1);
    if !(around.is_empty() && f.type_params.is_empty()) && words.iter().any(|w| w.is("null")) {
        facts.push(
            "A type parameter can stand for a type with null (`Option<..>`), so ask a value of one for null with `jvm::Object::is_null(&x)`, not `is_none()`.".into(),
        );
    }
    facts
}

/// The class's code for methods of a JDK interface: the Rust name, and where.
type Answers = Vec<(String, (Id, usize))>;

#[cfg(test)]
mod tests {
    use super::*;

    /// What stands between `can end in ` and `: give it back`.
    fn told(raises: &[String]) -> String {
        let f = serde_json::json!({
            "name": "f", "exported": true, "type_params": [], "params": [],
            "returns": { "kind": "void" },
            "generator": false, "is_async": false, "arrow": false, "throws": true,
            "snippet": { "span": { "line": 1, "column": 1, "end_line": 1 }, "source": "void f() {}" },
            "raises": raises,
        });
        let facts = facts(&serde_json::from_value(f).unwrap(), &[]);
        let [fact] = &facts[..] else {
            panic!("{facts:?}");
        };
        let names = fact.strip_prefix("A call can end in ").unwrap();
        let names = names.strip_suffix(": give it back as the `Err`.");
        names.unwrap().to_string()
    }

    /// As many as fit are named, up to the last character. The longest list
    /// of the public programs has 18.
    #[test]
    fn a_function_names_the_exceptions_that_fit_and_counts_the_others() {
        let names = |n: usize, long: usize| vec!["x".repeat(long); n];
        let shown = |raises: &[String]| told(raises).matches('`').count() / 2;
        assert_eq!(told(&names(2, 3)), "`xxx`, `xxx`");
        assert_eq!(shown(&names(18, 50)), 18);
        // 48 for each with its marks, 2 for each comma, and 2 more.
        let mut full = names(20, 46);
        full[0].push_str("xx");
        assert_eq!(told(&full).chars().count(), 1_000);
        assert_eq!(shown(&full), 20);
        full[19].push('x');
        assert_eq!(shown(&full), 19);
        assert!(told(&full).ends_with("x` and 1 more"), "{}", told(&full));
        full.extend(names(40, 500));
        assert_eq!(shown(&full), 19);
        assert!(told(&full).ends_with("x` and 41 more"), "{}", told(&full));
        // A name is there as a whole or not at all.
        assert_eq!(shown(&names(1, 998)), 1);
        assert_eq!(told(&names(3, 999)), "exceptions with long names (3)");
    }
}
