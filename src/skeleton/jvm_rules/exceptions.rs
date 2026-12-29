//! The exceptions of the program. Every one is a [`jvm::Throwable`], which
//! knows the names of its classes; the type of a class is a view of it with
//! the fields the class declares.

use std::fmt::Write as _;

use crate::ir::{Function, Type};

use super::decls::{Form, Id};
use super::source::{self, Kind};
use super::types::Sig;
use super::{Gen, Put};

impl<'p> Gen<'p> {
    pub(super) fn exception(&mut self, id: Id) -> Result<(), String> {
        const FIXED: &[&str] = &[
            "getMessage()",
            "getLocalizedMessage()",
            "getCause()",
            "toString()",
            "fillInStackTrace()",
            "equals(java.lang.Object)",
            "hashCode()",
        ];
        let decl = &self.decls[id];
        if let Some(m) = decl
            .methods
            .iter()
            .find(|m| FIXED.contains(&m.signature.as_str()))
        {
            return Err(format!(
                "the exception {} with a {} of its own",
                decl.name, m.java
            ));
        }
        let binary = decl.jvm.binary_name.clone();
        let name = self.names.types[id].clone();
        let members = self.members(id)?;
        let mut text = String::new();
        let (held, copied) = match members.is_empty() {
            true => ("", ""),
            false => {
                let _ = write!(
                    text,
                    "\n/// The fields of [`{name}`].\npub struct {name}Fields {{\n{}}}\n",
                    self.member_lines(&members)
                );
                ("fields", "\n            fields: e.fields()?,")
            }
        };
        let field = if held.is_empty() {
            String::new()
        } else {
            format!("    pub fields: Rc<{name}Fields>,\n")
        };
        let _ = write!(
            text,
            "{}#[derive(Clone)]\npub struct {name} {{\n    throwable: jvm::Declared,\n{field}}}\n\nimpl {name} {{\n    pub const CLASS: &'static str = {binary:?};\n}}\n\nimpl std::ops::Deref for {name} {{\n    type Target = jvm::Throwable;\n\n    fn deref(&self) -> &jvm::Throwable {{\n        self.throwable.as_ref()\n    }}\n}}\n\nimpl From<{name}> for jvm::Throwable {{\n    fn from(e: {name}) -> jvm::Throwable {{\n        e.throwable.as_ref().clone()\n    }}\n}}\n",
            self.doc(id, ": a `Throwable` of that class or one below it.")
        );
        let mut above = self.decls.superclass(id);
        while let Some(at) = above.filter(|a| self.decls[*a].form == Form::Exception) {
            let up = self.names.path(&self.decls, &self.module(id), at, "");
            let _ = write!(
                text,
                "\nimpl From<{name}> for {up} {{\n    fn from(e: {name}) -> {up} {{\n        {up}::catch(&e).expect(\"a class below it\")\n    }}\n}}\n"
            );
            above = self.decls.superclass(at);
        }
        let _ = write!(
            text,
            "\nimpl jvm::Object for {name} {{\n    fn class_name(&self) -> &str {{\n        self.throwable.as_ref().class_name()\n    }}\n\n    fn equals(&self, other: &Self) -> bool {{\n        self.to_v().equals(&other.to_v())\n    }}\n\n    fn hash_code(&self) -> i32 {{\n        self.to_v().hash_code()\n    }}\n\n    fn to_jstring(&self) -> jvm::JString {{\n        self.throwable.as_ref().to_jstring()\n    }}\n\n    fn to_v(&self) -> jvm::V {{\n        jvm::v(self.throwable.as_ref())\n    }}\n}}\n"
        );
        self.header(id).push_str(&text);
        let java = self.decls[id].name.to_string();
        let signature = format!("pub fn catch(e: &jvm::Throwable) -> Option<{name}>");
        let body = format!(
            "Some({name} {{\n    throwable: e.as_class({name}::CLASS)?,{}\n}})",
            copied.replace("            ", "    ")
        );
        self.put(id, Put::rule(&name, "catch", &java, signature, &body));
        let (param, with_fields) = match held.is_empty() {
            true => (String::new(), ""),
            false => (
                format!(", fields: {name}Fields"),
                ".with_fields(Rc::new(fields))",
            ),
        };
        // What `super(..)` makes is of the class above: one that is not
        // would be caught by no `catch` for that class.
        let above = match self.program_exception_above(id) {
            Some(up) => self.names.path(&self.decls, &self.module(id), up, ""),
            None => "jvm::Throwable".into(),
        };
        let signature = format!("pub fn with_super(made: {above}{param}) -> {name}");
        let body = format!(
            "let made = jvm::Throwable::from(made)\n    .declared_as(&[{name}::CLASS]){with_fields};\n{name}::catch(&made).expect(\"its own class\")"
        );
        self.put(id, Put::rule(&name, "with_super", &java, signature, &body));
        Ok(())
    }

    /// The exception of the program that the class extends.
    fn program_exception_above(&self, id: Id) -> Option<Id> {
        let above = self.decls.superclass(id);
        above.filter(|a| self.decls[*a].form == Form::Exception)
    }

    /// What the prompt says about a constructor that the model writes.
    pub(super) fn exception_hint(&self, id: Id) -> Option<String> {
        let name = &self.names.types[id];
        let fields = match self.members(id).ok()?.is_empty() {
            true => String::new(),
            false => format!(", {name}Fields {{ .. }}"),
        };
        let made = match (self.program_exception_above(id), self.decls[id].class()) {
            (Some(up), _) => {
                let up = self.names.path(&self.decls, &self.module(id), up, "");
                format!("the `{up}` that one of its constructors gives")
            }
            (None, Some(class)) => match &class.extends {
                Some(Type::Runtime { name: jdk, .. }) => {
                    format!("a `jvm::Throwable` of the class {jdk:?}")
                }
                _ => return None,
            },
            (None, None) => return None,
        };
        Some(format!(
            "It ends in `{name}::with_super(made{fields})`, where `made` is what `super(..)` makes: {made}."
        ))
    }

    /// The body of a constructor that only calls `super(..)` with what it
    /// gets, for an exception without fields.
    pub(super) fn plain_exception(&self, id: Id, f: &Function, sig: &Sig) -> Option<String> {
        let decl = &self.decls[id];
        if !decl.fields().is_empty()
            || !decl.jvm.instance_init.is_empty()
            || !self.members(id).ok()?.is_empty()
        {
            return None;
        }
        let name = &self.names.types[id];
        let tokens = source::tokens(&f.snippet.source, 1);
        let args = match tokens.iter().position(|t| t.is("{")) {
            // The one Java adds.
            None => Vec::new(),
            Some(open) => match &tokens[open..] {
                [_, _close] => Vec::new(),
                [_, call, rest @ .., end, _close] if call.is("super") && end.is(";") => {
                    let args = source::arguments(rest)?;
                    let whole = args.iter().map(|a| a.len()).sum::<usize>()
                        + args.len().saturating_sub(1)
                        + 2;
                    if whole != rest.len() {
                        return None;
                    }
                    args
                }
                _ => return None,
            },
        };
        // Each argument: a parameter as it is, or a string.
        let mut given = Vec::new();
        for arg in args {
            let [one] = arg else { return None };
            if one.kind == Kind::Text {
                given.push((Type::String, format!("{:?}", source::text_of(one.text)?)));
                continue;
            }
            let at = f.params.iter().position(|p| one.is(&p.name))?;
            given.push((f.params[at].ty.clone(), sig.params.get(at)?.0.clone()));
        }
        let bare = |ty: &Type| match ty {
            Type::JvmNullable { target } => (**target).clone(),
            other => other.clone(),
        };
        if let Some(above) = self.decls.superclass(id) {
            let constructors = &self.decls[above].jvm.constructors;
            let same = |c: &Function| {
                c.raises.is_empty()
                    && c.params.len() == given.len()
                    && c.params
                        .iter()
                        .zip(&given)
                        .all(|(p, (ty, text))| p.ty == *ty && !text.starts_with('"'))
            };
            let at = constructors.iter().position(same)?;
            let up = self.names.path(&self.decls, &self.module(id), above, "");
            let args: Vec<&str> = given.iter().map(|(_, x)| x.as_str()).collect();
            let call = format!(
                "{up}::{}({})",
                self.names.constructors[above][at],
                args.join(", ")
            );
            return Some(format!("{name}::with_super({call})"));
        }
        let Some(Type::Runtime { name: jdk, .. }) = decl.class().and_then(|c| c.extends.as_ref())
        else {
            return None;
        };
        let cause = |ty: &Type| matches!(bare(ty), Type::Runtime { name, .. } if name.ends_with("Exception") || name.ends_with("Error") || name == "java.lang.Throwable");
        let made = match &given[..] {
            [] => format!("jvm::Throwable::without_message({jdk:?})"),
            [(ty, message)] if bare(ty) == Type::String => {
                format!("jvm::Throwable::new({jdk:?}, {message})")
            }
            [(ty, from)] if cause(ty) => format!("jvm::Throwable::from_cause({jdk:?}, {from})"),
            [(ty, message), (of, from)] if bare(ty) == Type::String && cause(of) => {
                format!("jvm::Throwable::new({jdk:?}, {message}).with_cause({from})")
            }
            _ => return None,
        };
        Some(format!("{name}::with_super({made})"))
    }

    /// The function that callers of a method use which an exception below
    /// has too: the class of the exception decides. `at` is where the method
    /// is declared, in the class or in an interface of it.
    pub(super) fn exception_dispatch(&self, id: Id, at: (Id, usize)) -> Result<String, String> {
        let group = self.decls[at.0].methods[at.1].group;
        let mut below: Vec<Id> = self.decls.below(id);
        // Those furthest down first.
        below.sort_by_key(|b| std::cmp::Reverse(self.decls.above(*b).len()));
        let seen = self.seen(id, at)?;
        let mut body = String::new();
        for class in below {
            let own = self.decls[class]
                .methods
                .iter()
                .position(|m| m.group == group && !m.is_abstract);
            let Some(own) = own else { continue };
            let to = self.seen_below(id, class, own)?;
            let code = self.code_name((class, own));
            let x = seen.sig.free("x");
            let call = self.hand_on(id, &x, &code, &seen, &to)?;
            let path = self.names.path(&self.decls, &self.module(id), class, "");
            let _ = writeln!(
                body,
                "if let Some({x}) = {path}::catch(self) {{\n    return {call};\n}}"
            );
        }
        body.push_str(&self.own_code(id, group, &seen)?);
        Ok(body)
    }
}
