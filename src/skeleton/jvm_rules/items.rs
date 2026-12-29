//! What each type of the program becomes: its struct or enum, what Java
//! gives every object, and its constructors.

use std::collections::BTreeSet;
use std::fmt::Write as _;

use crate::ir::{ClassField, FileMode, Function, InitStep, JvmKind, Param, Type};
use crate::skeleton::{SlotKind, names};

use super::decls::{Form, Id, leaks_this};
use super::source::{self, Kind};
use super::statics::constant;
use super::types::{Sig, angle, default_value, literal};
use super::{Gen, Put, naming};

/// What a field of a Rust struct holds.
#[derive(Clone, Copy)]
pub(super) enum What<'p> {
    /// The fields of the superclass.
    Base(Id),
    /// The object of the class around it.
    Outer,
    /// A variable of the method around it.
    Capture,
    Own(&'p ClassField),
    /// Nothing: a type parameter that no field uses.
    Unused,
}

#[derive(Clone)]
pub(super) struct Member<'p> {
    pub name: String,
    /// Without the `cell` around it.
    pub ty: String,
    pub what: What<'p>,
    /// `jvm::Field` for one that changes, `jvm::Late` for one without a
    /// value until the constructor sets it.
    pub cell: Option<&'static str>,
}

impl Member<'_> {
    /// `value`, as the struct holds it.
    pub fn hold(&self, value: &str) -> String {
        match self.cell {
            Some(cell) => format!("{cell}::new({value})"),
            None => value.to_string(),
        }
    }
}

impl<'p> Gen<'p> {
    pub(super) fn item(&mut self, id: Id) {
        self.attempt(id, |g| g.declare(id));
        let name = self.names.types[id].clone();
        if naming::static_side(&self.decls, &self.names, id) != name {
            let _ = write!(
                self.header(id),
                "\n/// The static members of [`{name}`].\npub struct {name}Class;\n"
            );
        }
        self.attempt(id, |g| g.statics(id));
        if self.decls[id].form != Form::Names {
            self.constructors(id);
        }
        self.methods(id);
        self.attempt(id, |g| g.jdk_interfaces(id));
    }

    /// The type itself, with what Java gives every object.
    fn declare(&mut self, id: Id) -> Result<(), String> {
        match self.decls[id].form {
            Form::Names => {
                let doc = self.doc(id, ": static members only.");
                let name = self.names.types[id].clone();
                let _ = writeln!(self.header(id), "{doc}pub struct {name};");
                Ok(())
            }
            Form::Value => self.value(id),
            Form::Handle => {
                self.fields_struct(id)?;
                self.handle(id, "")
            }
            Form::Enum => self.enumeration(id),
            Form::Exception => self.exception(id),
            Form::Closed => {
                if self.decls[id].class().is_some() {
                    self.fields_struct(id)?;
                    if !self.decls[id].is_abstract() {
                        self.handle(id, "Object")?;
                    }
                }
                self.closed(id)
            }
            Form::Open => self.open(id),
            Form::Body(_) => Ok(()),
        }
    }

    /// `/// Java class `tabbook.Tab`` and more.
    pub(super) fn doc(&self, id: Id, more: &str) -> String {
        let decl = &self.decls[id];
        let kind = match decl.jvm.kind {
            JvmKind::Class if decl.is_abstract() => "abstract class",
            JvmKind::Class => "class",
            JvmKind::Record => "record",
            JvmKind::Enum => "enum",
            JvmKind::Interface => "interface",
            JvmKind::Data => "data class",
        };
        let name = crate::text::escape_controls(&decl.jvm.binary_name);
        format!("\n/// Java {kind} `{name}`{more}\n")
    }

    /// The type parameters of the declaration, with and without bounds, for
    /// its own `impl` blocks. Each type that has slots needs its head.
    pub(super) fn own_generics(
        &mut self,
        id: Id,
        suffix: &str,
    ) -> Result<(String, String), String> {
        let generics = self.at(id).generics(id)?;
        let (bounds, plain) = (angle(&generics, true), angle(&generics, false));
        if !generics.is_empty() {
            let name = format!("{}{suffix}", self.names.types[id]);
            let head = format!("impl{bounds} {name}{plain}");
            self.heads.insert((self.module(id), name), head);
        }
        Ok((bounds, plain))
    }

    /// The fields that a class has in Java, each with its name in Rust.
    pub(super) fn field_names(
        &self,
        id: Id,
        given: &mut names::Given,
    ) -> Vec<(String, &'p ClassField)> {
        let fields = self.decls[id].fields().into_iter();
        fields
            .map(|f| (given.give(naming::value(&f.name), |_| vec![]), f))
            .collect()
    }

    /// The fields of the Rust struct for the objects of a class.
    pub(super) fn members(&self, id: Id) -> Result<Vec<Member<'p>>, String> {
        let decl = &self.decls[id];
        let types = self.at(id);
        let mut members = Vec::new();
        let mut given = names::Given::default();
        // The Java fields keep their names; the others make way.
        let own = self.field_names(id, &mut given);
        let mut add = |given: &mut names::Given, name: &str, ty: String, what| {
            let name = given.give(naming::value(name), |_| vec![]);
            members.push(Member {
                name,
                ty,
                what,
                cell: None,
            });
        };
        if decl.form != Form::Exception
            && let Some(above) = self.decls.superclass(id)
        {
            let args = self.decls.args_above(id, above).unwrap_or_default();
            let mut ty = self.names.path(&self.decls, types.module, above, "Fields");
            if !args.is_empty() {
                let args: Vec<String> = args
                    .iter()
                    .map(|a| types.owned(a))
                    .collect::<Result<_, _>>()?;
                let _ = write!(ty, "<{}>", args.join(", "));
            }
            add(&mut given, "base", ty, What::Base(above));
        }
        if decl.jvm.holds_outer
            && let Some(outer) = &decl.jvm.outer
        {
            let of = self
                .decls
                .find(&outer.file, &outer.name)
                .ok_or("an inner class without the one around it")?;
            // It has those parameters too, under the same names.
            let args = self.decls.args_above(of, of).unwrap_or_default();
            let outer = Type::Named {
                name: outer.name.clone(),
                file: outer.file.clone(),
                args,
            };
            add(&mut given, "outer", types.owned(&outer)?, What::Outer);
        }
        for capture in &decl.jvm.captures {
            add(
                &mut given,
                &capture.name,
                types.owned(&capture.ty)?,
                What::Capture,
            );
        }
        for (name, field) in own {
            let ty = types.owned(&field.ty)?;
            let empty = default_value(&field.ty).is_none();
            members.push(Member {
                name,
                ty,
                what: What::Own(field),
                cell: match decl.late {
                    true if empty && self.held(id, field)?.is_none() => Some("jvm::Late"),
                    late => (late || field.mutated).then_some("jvm::Field"),
                },
            });
        }
        let generics = types.generics(id)?;
        let used = |p: &str| {
            members.iter().any(|m| {
                let part = |c: char| c.is_alphanumeric() || c == '_';
                m.ty.split(|c| !part(c)).any(|w| w == p)
            })
        };
        let unused: Vec<&str> = generics
            .iter()
            .map(|(p, _)| p.as_str())
            .filter(|p| !used(p))
            .collect();
        if !unused.is_empty() {
            let ty = format!("std::marker::PhantomData<({},)>", unused.join(", "));
            let name = given.give("unused_types".into(), |_| vec![]);
            members.push(Member {
                name,
                ty,
                what: What::Unused,
                cell: None,
            });
        }
        Ok(members)
    }

    /// `pub name: jvm::Field<i32>,` for each.
    pub(super) fn member_lines(&self, members: &[Member]) -> String {
        let mut text = String::new();
        for m in members {
            let doc = match m.what {
                What::Base(above) => format!("What `{}` has.", self.decls[above].name),
                What::Outer => "The object of the class around it.".to_string(),
                What::Capture => "A variable of the method around it.".to_string(),
                What::Own(_) | What::Unused => String::new(),
            };
            if !doc.is_empty() {
                let _ = writeln!(text, "    /// {doc}");
            }
            let ty = match m.cell {
                Some(cell) => format!("{cell}<{}>", m.ty),
                None => m.ty.clone(),
            };
            let _ = writeln!(text, "    pub {}: {ty},", m.name);
        }
        text
    }

    /// `struct TabFields`, and the way from it to those of the superclass.
    fn fields_struct(&mut self, id: Id) -> Result<(), String> {
        let members = self.members(id)?;
        let (bounds, plain) = self.own_generics(id, "Fields")?;
        let name = self.names.types[id].clone();
        let mut text = format!(
            "\n/// The fields of [`{name}`].\npub struct {name}Fields{bounds} {{\n{}}}\n",
            self.member_lines(&members)
        );
        if let Some(Member {
            name: field, ty, ..
        }) = members.iter().find(|m| matches!(m.what, What::Base(_)))
        {
            let _ = write!(
                text,
                "\nimpl{bounds} std::ops::Deref for {name}Fields{plain} {{\n    type Target = {ty};\n\n    fn deref(&self) -> &Self::Target {{\n        &self.{field}\n    }}\n}}\n"
            );
        }
        if self.decls[id].late {
            let before = self.before(id)?;
            let args: Vec<String> = before.iter().map(|(n, ty)| format!("{n}: {ty}")).collect();
            let _ = write!(
                text,
                "\nimpl{bounds} {name}Fields{plain} {{\n    /// As Java has them before a constructor runs: 0, false and null, and\n    /// the value of a constant.\n    pub fn blank({}) -> {name}Fields{plain} {{\n        {}\n    }}\n}}\n",
                args.join(", "),
                indented(&self.blank(id, &members)?, 8)
            );
        }
        self.header(id).push_str(&text);
        Ok(())
    }

    /// The fields of an object whose constructor has not run.
    fn blank(&self, id: Id, members: &[Member]) -> Result<String, String> {
        let value = |m: &Member| -> Result<String, String> {
            if let What::Own(field) = m.what
                && let Some(constant) = self.held(id, field)?
            {
                return Ok(m.hold(&constant));
            }
            Ok(match (m.what, m.cell) {
                (What::Base(above), _) => {
                    let module = self.module(id);
                    let fields = self.names.path(&self.decls, &module, above, "Fields");
                    format!("{fields}::blank()")
                }
                (What::Own(field), Some("jvm::Field")) => {
                    m.hold(default_value(&field.ty).unwrap_or_default())
                }
                (What::Own(_), _) => "jvm::Late::unset()".into(),
                (What::Unused, _) => "std::marker::PhantomData".into(),
                (What::Outer | What::Capture, _) => m.name.clone(),
            })
        };
        let values = members.iter().map(|m| Ok((m.name.clone(), value(m)?)));
        let values = values.collect::<Result<Vec<_>, String>>()?;
        Ok(made_of(&format!("{}Fields", self.names.types[id]), &values))
    }

    /// The handle of a class: `struct Tab(Rc<TabFields>)`. The one of a class
    /// with subclasses has a `suffix`, since its own name is the enum.
    fn handle(&mut self, id: Id, suffix: &str) -> Result<(), String> {
        let (bounds, plain) = self.own_generics(id, suffix)?;
        let name = self.names.types[id].clone();
        let more = match suffix {
            "" => ": a handle, whose copies are the same object.".to_string(),
            _ => {
                format!(" itself, and none of the classes below it: what [`{name}`] holds for one.")
            }
        };
        let text = format!(
            "{}#[derive(Clone)]\npub struct {name}{suffix}{bounds}(pub Rc<{name}Fields{plain}>);\n\nimpl{bounds} std::ops::Deref for {name}{suffix}{plain} {{\n    type Target = {name}Fields{plain};\n\n    fn deref(&self) -> &Self::Target {{\n        &self.0\n    }}\n}}\n",
            self.doc(id, &more)
        );
        self.header(id).push_str(&text);
        self.object(id, suffix)
    }

    fn value(&mut self, id: Id) -> Result<(), String> {
        let members = self.members(id)?;
        let (bounds, _) = self.own_generics(id, "")?;
        let name = self.names.types[id].clone();
        let text = format!(
            "{}#[derive(Clone)]\npub struct {name}{bounds} {{\n{}}}\n",
            self.doc(id, ": a value that never changes."),
            self.member_lines(&members)
        );
        self.header(id).push_str(&text);
        self.object(id, "")
    }

    /// The method of `java.lang.Object` that the class or one above it
    /// writes, with where it is.
    pub(super) fn special(&self, id: Id, signature: &str) -> Option<(Id, usize)> {
        let mut at = Some(id);
        while let Some(class) = at {
            let methods = &self.decls[class].methods;
            if let Some(found) = methods
                .iter()
                .position(|m| m.signature == signature && !m.is_static)
            {
                return Some((class, found));
            }
            at = self.decls.superclass(class);
        }
        None
    }

    /// The `compareTo` that answers for `java.lang.Comparable`.
    pub(super) fn comparison(&self, id: Id) -> Option<(Id, usize)> {
        let mut ids = vec![id];
        ids.extend(self.decls.above(id));
        ids.into_iter().find_map(|id| {
            let at = self.decls[id].methods.iter().position(|m| {
                let jvm = m.func.and_then(|f| f.jvm.as_ref());
                jvm.is_some_and(|j| {
                    j.overrides
                        .iter()
                        .any(|o| o.starts_with("java.lang.Comparable.compareTo("))
                })
            })?;
            Some((id, at))
        })
    }

    /// `other`, a reference to an object of `id`, as the one parameter of the
    /// method at `at` wants it. `suffix` is that of its Rust type.
    pub(super) fn other(&self, id: Id, suffix: &str, at: (Id, usize)) -> String {
        let param = self.decls[at.0].methods[at.1]
            .func
            .and_then(|f| f.params.first());
        let (nullable, ty) = match param.map(|p| &p.ty) {
            Some(Type::JvmNullable { target }) => (true, Some(&**target)),
            other => (false, other),
        };
        let value = match ty.and_then(|ty| self.decls.named(ty)) {
            Some((named, _)) if named == id && suffix.is_empty() => match nullable {
                true => "other.clone()".into(),
                false => return "other".into(),
            },
            Some((named, _)) if named == id => {
                format!("{}::from(other.clone())", self.names.types[id])
            }
            Some(_) => "other.clone().into()".into(),
            None => "jvm::v(other)".to_string(),
        };
        match nullable {
            true => format!("&Some({value})"),
            false => format!("&{value}"),
        }
    }

    /// A call of the method at `at` on `self`, an object of the class.
    fn special_call(&self, id: Id, suffix: &str, at: (Id, usize), args: &str) -> String {
        let name = &self.names.methods[at.0][at.1];
        let ty = &self.names.types[id];
        let comma = if args.is_empty() { "" } else { ", " };
        let call = match suffix {
            "" => format!("{ty}::{name}(self{comma}{args})"),
            _ => format!("{ty}::from(self.clone()).{name}({args})"),
        };
        let raises = self.decls[at.0].methods[at.1]
            .func
            .is_some_and(|f| !f.raises.is_empty());
        if raises {
            format!("{call}.or_throw()")
        } else {
            call
        }
    }

    /// The `equals(Object)` of the program that an object of the class has,
    /// for the runtime to ask about any object.
    fn asked_equals(&self, id: Id, suffix: &str) -> String {
        let Some(at) = self.special(id, "equals(java.lang.Object)") else {
            return String::new();
        };
        let param = self.decls[at.0].methods[at.1]
            .func
            .and_then(|f| f.params.first());
        let (other, args) = match param.map(|p| &p.ty) {
            Some(Type::JvmNullable { .. }) => (
                "        let other = (!other.is_null()).then(|| other.clone());\n",
                "&other",
            ),
            _ => ("", "other"),
        };
        let call = self.special_call(id, suffix, at, args);
        format!(
            "\n    fn equals_v(&self, other: &jvm::V) -> bool {{\n{other}        {call}\n    }}\n\n    fn asks(&self) -> bool {{\n        true\n    }}\n"
        )
    }

    /// The method at `at` that answers for `Comparable`, for the runtime to
    /// ask about any object: a class has it from the one above it with that
    /// one's objects.
    fn compared(&self, id: Id, suffix: &str, at: (Id, usize)) -> String {
        let param = self.decls[at.0].methods[at.1]
            .func
            .and_then(|f| f.params.first());
        let (nullable, ty) = match param.map(|p| &p.ty) {
            Some(Type::JvmNullable { target }) => (true, Some(&**target)),
            other => (false, other),
        };
        let named = ty.and_then(|ty| self.decls.named(ty)).map(|(up, _)| up);
        let up = match named {
            Some(up) if up == id && suffix.is_empty() => return String::new(),
            Some(up) if self.decls[up].type_params().is_empty() => {
                let path = self.names.path(&self.decls, &self.module(id), up, "");
                format!("{}?", self.downcast(id, up, &path))
            }
            // The type arguments of the other are not known here.
            Some(up) => {
                let what = format!("a comparison with another {}", self.decls[up].name);
                return format!(
                    "\n    fn compare_v(&self, v: &jvm::V) -> Option<i32> {{\n        match v.downcast::<Self>() {{\n            Some(other) => jvm::Object::compare_to(self, &other),\n            None => jvm::unsupported({what:?}),\n        }}\n    }}\n"
                );
            }
            None => return String::new(),
        };
        let args = if nullable { "&Some(other)" } else { "&other" };
        let call = self.special_call(id, suffix, at, args);
        format!(
            "\n    fn compare_v(&self, v: &jvm::V) -> Option<i32> {{\n        let other = {up};\n        Some({call})\n    }}\n"
        )
    }

    /// What Java gives every object, as the runtime asks for it.
    fn object(&mut self, id: Id, suffix: &str) -> Result<(), String> {
        let decl = &self.decls[id];
        let (bounds, plain) = {
            let generics = self.at(id).generics(id)?;
            (angle(&generics, true), angle(&generics, false))
        };
        let record = decl.jvm.kind == JvmKind::Record;
        let members = self.members(id)?;
        let own: Vec<(&str, &str)> = members
            .iter()
            .filter_map(|m| match m.what {
                What::Own(f) => Some((f.name.as_str(), m.name.as_str())),
                _ => None,
            })
            .collect();
        let handle = decl.form != Form::Value;
        let equals = match self.special(id, "equals(java.lang.Object)") {
            Some(at) => self.special_call(id, suffix, at, &self.other(id, suffix, at)),
            None if record && own.is_empty() => "true".into(),
            None if record => {
                let one =
                    |(_, n): &(&str, &str)| format!("jvm::objects::equals(&self.{n}, &other.{n})");
                // JDK 25 looks at the last field first, and at no field of a
                // record that is the same object.
                let fields: Vec<String> = own.iter().rev().map(one).collect();
                let same = if handle {
                    "Rc::ptr_eq(&self.0, &other.0)\n            || "
                } else {
                    ""
                };
                format!("{same}{}", fields.join("\n            && "))
            }
            None => "Rc::ptr_eq(&self.0, &other.0)".into(),
        };
        let hash_code = match self.special(id, "hashCode()") {
            Some(at) => self.special_call(id, suffix, at, ""),
            None if record => {
                let one = |(_, n): &(&str, &str)| format!("jvm::Object::hash_code(&self.{n})");
                format!(
                    "jvm::hash::of_record([{}])",
                    own.iter().map(one).collect::<Vec<_>>().join(", ")
                )
            }
            None => "jvm::hash::identity(&self.0)".into(),
        };
        let to_jstring = match self.special(id, "toString()") {
            Some(at) => self.special_call(id, suffix, at, ""),
            None if record => {
                let simple = decl.simple().unwrap_or_default();
                let mut parts = Vec::new();
                for (i, (java, name)) in own.iter().enumerate() {
                    let before = if i == 0 {
                        format!("{simple}[")
                    } else {
                        ", ".into()
                    };
                    parts.push(format!("{:?}", format!("{before}{java}=")));
                    parts.push(format!("self.{name}"));
                }
                parts.push(format!(
                    "{:?}",
                    if own.is_empty() {
                        format!("{simple}[]")
                    } else {
                        "]".into()
                    }
                ));
                format!("jvm::concat!({})", parts.join(", "))
            }
            None => "jvm::identity_text(self.class_name())".into(),
        };
        let generic = match plain.is_empty() {
            true => String::new(),
            false => format!(
                "    const GENERIC: &'static str = {:?};\n\n",
                decl.jvm.binary_name
            ),
        };
        let mut text = format!(
            "\nimpl{bounds} jvm::Object for {}{suffix}{plain} {{\n{generic}    fn class_name(&self) -> &str {{\n        {:?}\n    }}\n\n    fn equals(&self, other: &Self) -> bool {{\n        {equals}\n    }}\n\n    fn hash_code(&self) -> i32 {{\n        {hash_code}\n    }}\n\n    fn to_jstring(&self) -> jvm::JString {{\n        {to_jstring}\n    }}\n",
            self.names.types[id], decl.jvm.binary_name
        );
        if handle {
            text.push_str("\n    fn same(&self, other: &Self) -> bool {\n        Rc::ptr_eq(&self.0, &other.0)\n    }\n");
        }
        if let Some(at) = self.comparison(id) {
            let other = self.other(id, suffix, at);
            let call = self.special_call(id, suffix, at, &other);
            let _ = write!(
                text,
                "\n    fn compare_to(&self, other: &Self) -> Option<i32> {{\n        Some({call})\n    }}\n"
            );
            text.push_str(&self.compared(id, suffix, at));
        }
        text.push_str(&self.asked_equals(id, suffix));
        if record && decl.asks && self.special(id, "equals(java.lang.Object)").is_none() {
            let asked = members.iter().filter_map(|m| match m.what {
                What::Own(f) => Some((self.decls.field_asks(&f.ty), m.name.as_str())),
                _ => None,
            });
            let asked: Vec<_> = asked.collect();
            let one = |(_, n): &(_, &str)| format!("jvm::Object::asks(&self.{n})");
            let told: Vec<String> = asked.iter().filter(|a| a.0.is_none()).map(one).collect();
            let asks = match asked.iter().any(|a| a.0 == Some(true)) {
                true => "true".into(),
                false => told.join(" || "),
            };
            let _ = write!(
                text,
                "\n    fn asks(&self) -> bool {{\n        {asks}\n    }}\n"
            );
        }
        text.push_str("}\n");
        self.header(id).push_str(&text);
        Ok(())
    }

    fn enumeration(&mut self, id: Id) -> Result<(), String> {
        let decl = &self.decls[id];
        let name = self.names.types[id].clone();
        let variants = self.variants_of(id);
        let mut text = format!(
            "{}#[derive(Clone, Copy, PartialEq, Eq)]\npub enum {name} {{\n",
            self.doc(id, ".")
        );
        for v in &variants {
            let _ = writeln!(text, "    {v},");
        }
        let all: Vec<String> = variants.iter().map(|v| format!("{name}::{v}")).collect();
        let arms: Vec<(String, String)> = all
            .iter()
            .zip(&decl.jvm.constants)
            .map(|(v, c)| (v.clone(), format!("{:?}", c.name)))
            .collect();
        let ordinal = if all.is_empty() {
            "match *self {}"
        } else {
            "*self as i32"
        };
        let _ = write!(
            text,
            "}}\n\nimpl jvm::Enum for {name} {{\n    const CLASS: &'static str = {:?};\n\n    fn values() -> Vec<{name}> {{\n        vec![{}]\n    }}\n\n    fn ordinal(&self) -> i32 {{\n        {ordinal}\n    }}\n\n    fn name(&self) -> &'static str {{\n        {}\n    }}\n",
            decl.jvm.binary_name,
            all.join(", "),
            indented(&matching("self", &arms), 8),
        );
        if let Some(at) = self.special(id, "toString()") {
            let call = self.special_call(id, "", at, "");
            let _ = write!(
                text,
                "\n    fn text(&self) -> jvm::JString {{\n        {call}\n    }}\n"
            );
        } else if self
            .decls
            .below(id)
            .iter()
            .any(|b| self.special(*b, "toString()").is_some())
        {
            return Err(
                "an enum constant with a toString() of its own, which the enum does not have"
                    .into(),
            );
        }
        text.push_str("}\n");
        self.header(id).push_str(&text);
        if self.has_constant_fields(id) {
            self.fields_struct(id)?;
        }
        Ok(())
    }

    /// The Rust names of an enum's constants.
    pub(super) fn variants_of(&self, id: Id) -> Vec<String> {
        let mut given = names::Given::default();
        let constants = &self.decls[id].jvm.constants;
        constants
            .iter()
            .map(|c| given.give(names::pascal(&c.name), |_| vec![]))
            .collect()
    }

    /// Whether the constants of an enum are made with something: fields, or
    /// a constructor that does more than nothing.
    pub(super) fn has_constant_fields(&self, id: Id) -> bool {
        let decl = &self.decls[id];
        let implicit = |c: &Function| c.jvm.as_ref().is_some_and(|j| j.implicit);
        !decl.fields().is_empty()
            || !decl.jvm.instance_init.is_empty()
            || !decl.jvm.constructors.iter().all(implicit)
    }

    /// The parameters a constructor has in Rust before those in Java: what
    /// Java hands on without a word.
    fn before(&self, id: Id) -> Result<Vec<(String, String)>, String> {
        let members = self.members(id)?;
        let hidden = |m: &&Member| matches!(m.what, What::Outer | What::Capture);
        Ok(members
            .iter()
            .filter(hidden)
            .map(|m| (m.name.clone(), m.ty.clone()))
            .collect())
    }

    fn constructors(&mut self, id: Id) {
        let decl = &self.decls[id];
        let form = decl.form;
        if decl.jvm.kind == JvmKind::Interface
            || form == Form::Enum && !self.has_constant_fields(id)
        {
            return;
        }
        let constructors: Vec<&'p Function> = decl.jvm.constructors.iter().collect();
        for (at, f) in constructors.into_iter().enumerate() {
            let line = match f.snippet.span.line {
                0 => self.decls[id].line(),
                line => line,
            };
            if let Err(reason) = self.constructor(id, at, f) {
                self.stop(id, line, reason);
            }
        }
    }

    fn constructor(&mut self, id: Id, at: usize, f: &'p Function) -> Result<(), String> {
        let (_, plain) = self.own_generics(id, "")?;
        let decl = &self.decls[id];
        let ty = self.names.types[id].clone();
        let name = self.names.constructors[id][at].clone();
        let java = format!("{}.new", decl.name);
        if decl.late {
            return self.late_constructor(id, at, f);
        }
        let parts = matches!(decl.form, Form::Closed | Form::Enum);
        if parts && leaks_this(f) {
            let why = if decl.form == Form::Enum {
                "an enum"
            } else {
                "a class with others below it that has an object or a variable around it"
            };
            return Err(format!(
                "a constructor that uses the object it makes, in {why} ({})",
                decl.name
            ));
        }
        let owner = if parts {
            format!("{ty}Fields")
        } else {
            ty.clone()
        };
        let returns = format!("{owner}{plain}");
        let sig = self
            .at(id)
            .signature(f, true, Some(&returns), self.before(id)?)?;
        let body = self.plain_constructor(id, f, &sig)?;
        let guarded = !parts && self.guards(id);
        let inner = if guarded {
            self.body_name(id, &name)
        } else {
            name.clone()
        };
        let put = Put {
            owner: &owner,
            name: &inner,
            java: java.clone(),
            kind: SlotKind::Constructor,
            signature: sig.text(!guarded, &inner, false),
            source: self.constructor_source(id, f),
            body: body.map(|b| super::block(&b)),
            file_modes: self.constructor_writes(id, f),
            hints: super::body::facts(f, self.decls[id].type_params()),
        };
        self.put(id, put);
        let args = sig.arguments();
        let init = self.init_first(id);
        if guarded {
            let body = format!("{init}{ty}::{inner}({args})");
            self.put(
                id,
                Put::rule(&ty, &name, &java, sig.text(true, &name, false), &body),
            );
        }
        if parts && self.decls[id].form == Form::Closed && !self.decls[id].is_abstract() {
            let whole = Sig {
                returns: format!("{ty}{plain}"),
                ..sig.clone()
            };
            let variants = self.variants(id)?;
            let own = variants
                .iter()
                .find(|v| v.leaf.id == id)
                .ok_or("a class without itself")?;
            let made = |fields: String| format!("{}({ty}Object(Rc::new({fields})))", own.path);
            let body = match sig.raises {
                true => format!("{init}Ok({})", made(format!("{owner}::{inner}({args})?"))),
                false => format!("{init}{}", made(format!("{owner}::{inner}({args})"))),
            };
            self.put(
                id,
                Put::rule(&ty, &name, &java, whole.text(true, &name, false), &body),
            );
        }
        Ok(())
    }

    /// A constructor for an object that is there already: `construct` does
    /// what the Java one does, and `new` makes the object for it.
    fn late_constructor(&mut self, id: Id, at: usize, f: &'p Function) -> Result<(), String> {
        let (_, plain) = self.own_generics(id, "")?;
        let ty = self.names.types[id].clone();
        let name = self.names.late[id][at].clone();
        let java = format!("{}.new", self.decls[id].name);
        let types = self.at(id);
        let sig = types.signature(f, true, Some("()"), Vec::new())?;
        let mut source = self.constructor_source(id, f);
        let mut hints = super::body::facts(f, self.decls[id].type_params());
        hints.push("The object is made already, with 0, false and null in its fields, so other code can see it: give each field its value with `self.field.set(..)`, in the order of Java.".into());
        // A field that cannot be written has its own stop.
        let members = self.members(id).unwrap_or_default().into_iter();
        let constants: Vec<String> = members
            .filter(|m| matches!(m.what, What::Own(f) if matches!(self.held(id, f), Ok(Some(_)))))
            .map(|m| format!("`{}`", m.name))
            .collect();
        if !constants.is_empty() {
            hints.push(format!(
                "Its constants have their values already: {}.",
                constants.join(", ")
            ));
        }
        if let Some(above) = self.decls.superclass(id)
            && !calls(f, "this")
        {
            let path = self.names.path(&self.decls, types.module, above, "");
            hints.push(format!(
                "`super(..)` calls on `{path}::from(self.clone())` {}.",
                self.constructs(above)
            ));
            if !calls(f, "super") {
                let args: Vec<&str> = match f.jvm.as_ref().is_some_and(|j| j.implicit) {
                    true => f.params.iter().map(|p| p.name.as_str()).collect(),
                    false => Vec::new(),
                };
                source = format!(
                    "super({}); // Java does this first\n{source}",
                    args.join(", ")
                );
            }
        }
        if calls(f, "this") {
            hints.push(format!(
                "`this(..)` calls on `self` {}.",
                self.constructs(id)
            ));
        }
        let put = Put {
            owner: &ty,
            name: &name,
            java: java.clone(),
            kind: SlotKind::Method,
            signature: sig.text(true, &name, true),
            source,
            body: self.plain_construct(id, f, &sig).map(|b| super::block(&b)),
            file_modes: self.constructor_writes(id, f),
            hints,
        };
        self.put(id, put);
        if self.decls[id].is_abstract() {
            return Ok(());
        }
        let before = self.before(id)?;
        let blank: Vec<&str> = before.iter().map(|(n, _)| n.as_str()).collect();
        let object = format!("Rc::new({ty}Fields::blank({}))", blank.join(", "));
        let object = match self.decls[id].form {
            Form::Closed => {
                let variants = self.variants(id)?;
                let own = variants.iter().find(|v| v.leaf.id == id);
                let own = own.ok_or("a class without itself")?;
                format!("{}({ty}Object({object}))", own.path)
            }
            _ => format!("{ty}({object})"),
        };
        let returns = format!("{ty}{plain}");
        let skipped = before.len();
        let whole = self.at(id).signature(f, true, Some(&returns), before)?;
        // `construct` knows nothing of those before them, which can have
        // the name of one.
        let args = whole.params[skipped..].iter().map(|(n, _)| n.as_str());
        let made = whole.free("made");
        let init = self.init_first(id);
        let (end, result) = match sig.raises {
            true => ("?", format!("Ok({made})")),
            false => ("", made.clone()),
        };
        let body = format!(
            "{init}let {made} = {object};\n{made}.{name}({}){end};\n{result}",
            args.collect::<Vec<_>>().join(", ")
        );
        let new = self.names.constructors[id][at].clone();
        self.put(
            id,
            Put::rule(&ty, &new, &java, whole.text(true, &new, false), &body),
        );
        Ok(())
    }

    /// What a constructor starts with, when it initialises the class.
    fn init_first(&self, id: Id) -> String {
        if !self.guards(id) {
            return String::new();
        }
        let side = naming::static_side(&self.decls, &self.names, id);
        format!("{side}::class_init();\n")
    }

    /// What each constructor of a class is for an object that is there
    /// already. A Java method can have the name `construct` too. Each
    /// constructor is told, so of very many it is the first ones.
    fn constructs(&self, id: Id) -> String {
        let one = |(name, f): (&String, &Function)| {
            let java = f.jvm.as_ref().map_or("", |j| j.signature.as_str());
            format!("`{name}` for `{}`", crate::text::escape_controls(java))
        };
        const TOLD: usize = 50;
        let all = &self.decls[id].jvm.constructors;
        let names = self.names.late[id].iter().zip(all);
        let mut told: Vec<String> = names.take(TOLD).map(one).collect();
        if all.len() > TOLD {
            let more = all.len() - TOLD;
            told.push(format!("and {more} more, each named after its types"));
        }
        told.join(", ")
    }

    /// The body of `construct` for a constructor that Java adds, when all it
    /// does is give the fields values the rules know.
    fn plain_construct(&self, id: Id, f: &Function, sig: &Sig) -> Option<String> {
        if !f.jvm.as_ref()?.implicit {
            return None;
        }
        let mut lines = Vec::new();
        if let Some(above) = self.decls.superclass(id) {
            let name = &self.names.late[above][self.constructor_above(above, f)?];
            let above = self.names.path(&self.decls, &self.module(id), above, "");
            lines.push(format!(
                "{above}::from(self.clone()).{name}({});",
                sig.arguments()
            ));
        }
        let members = self.members(id).ok()?;
        for step in &self.decls[id].jvm.instance_init {
            let field = step.field.as_deref()?;
            let (name, field) = members.iter().find_map(|m| match m.what {
                What::Own(f) if f.name == field => Some((&m.name, f)),
                _ => None,
            })?;
            if self.held(id, field).ok()?.is_some() {
                continue;
            }
            let java = field.initializer.as_deref()?;
            let value = literal(&field.ty, &source::tokens(java, 1))?;
            lines.push(format!("self.{name}.set({value});"));
        }
        Some(lines.join("\n"))
    }

    /// The value that a field has before the constructor runs, where the
    /// object is there first: that of a compile-time constant (`final int n =
    /// 3;`). Java writes it wherever the name is, so nobody sees the field
    /// without it.
    fn held(&self, id: Id, field: &ClassField) -> Result<Option<String>, String> {
        if !self.decls[id].late || !field.readonly {
            return Ok(None);
        }
        let (ty, nullable) = match &field.ty {
            Type::JvmNullable { target } => (&**target, true),
            ty => (ty, false),
        };
        if field.literal.is_none() && !self.is_endless(ty, field) {
            return Ok(None);
        }
        let (_, mut value) = constant(ty, field)?;
        if *ty == Type::String {
            value += ".into()";
        }
        Ok(Some(match nullable {
            true => format!("Some({value})"),
            false => value,
        }))
    }

    /// Whether the value is made of numbers and constants only. It is one too
    /// then, and has no `literal` when it is NaN or an infinity.
    fn is_endless(&self, ty: &Type, field: &ClassField) -> bool {
        const NAMES: &str =
            "Double Float double float MAX_VALUE MIN_VALUE NaN POSITIVE_INFINITY NEGATIVE_INFINITY";
        let java = field.initializer.as_deref().unwrap_or_default();
        let tokens = source::tokens(java, 1);
        let named = |name: &str| {
            let mut all = self.decls.ids().flat_map(|id| {
                let decl = &self.decls[id];
                decl.fields().into_iter().chain(decl.statics())
            });
            NAMES.split(' ').any(|n| n == name)
                || all.any(|f| f.name == name && f.literal.is_some())
        };
        let known = |(i, t): (usize, &source::Token)| match t.kind {
            Kind::Word => tokens.get(i + 1).is_some_and(|t| t.is(".")) || named(t.text),
            kind => kind != Kind::Text,
        };
        matches!(ty, Type::JvmFloat { .. })
            && !tokens.is_empty()
            && tokens.iter().enumerate().all(known)
    }

    /// The initialisers and blocks that a constructor runs before its own
    /// code: none when it calls `this(..)`, whose constructor runs them.
    fn steps(&self, id: Id, f: &Function) -> Vec<&'p InitStep> {
        if calls(f, "this") {
            return Vec::new();
        }
        let fields = self.decls[id].fields().into_iter();
        let held: BTreeSet<&str> = fields
            .filter(|f| matches!(self.held(id, f), Ok(Some(_))))
            .map(|f| f.name.as_str())
            .collect();
        let held = |s: &InitStep| s.field.as_deref().is_some_and(|f| held.contains(f));
        let steps = self.decls[id].jvm.instance_init.iter();
        steps.filter(|s| !held(s)).collect()
    }

    /// What makes files or folders in the code of [`Gen::constructor_source`].
    fn constructor_writes(&self, id: Id, f: &Function) -> Vec<FileMode> {
        let steps = self.steps(id, f).into_iter();
        let before = steps.flat_map(|s| &s.file_modes);
        before.chain(&f.file_modes).cloned().collect()
    }

    /// The Java code a constructor runs: the initialisers of the fields,
    /// then its own.
    fn constructor_source(&self, id: Id, f: &Function) -> String {
        let steps = self.steps(id, f).into_iter();
        let steps: Vec<&str> = steps.map(|s| s.snippet.source.as_str()).collect();
        let own = f.snippet.source.as_str();
        match (steps.is_empty(), own.is_empty()) {
            (true, _) => own.to_string(),
            (false, true) => format!("// For each object:\n{}", steps.join("\n")),
            (false, false) => format!(
                "// For each object, after super(..):\n{}\n// Then the constructor:\n{own}",
                steps.join("\n")
            ),
        }
    }

    /// The body of a constructor that Java adds, when all it does is give
    /// the fields values the rules know.
    fn plain_constructor(&self, id: Id, f: &Function, sig: &Sig) -> Result<Option<String>, String> {
        let decl = &self.decls[id];
        if decl.form == Form::Exception {
            return Ok(self.plain_exception(id, f, sig));
        }
        let jvm = f.jvm.as_ref();
        if !jvm.is_some_and(|j| j.implicit) {
            return Ok(None);
        }
        let members = self.members(id)?;
        let steps = &decl.jvm.instance_init;
        let mut values = Vec::new();
        for m in &members {
            let value = match m.what {
                What::Outer | What::Capture => Some(m.name.clone()),
                What::Unused => Some("std::marker::PhantomData".into()),
                What::Base(above) => self.plain_base(id, above, f, sig),
                What::Own(field) if decl.jvm.kind == JvmKind::Record => {
                    let at = decl.fields().iter().position(|x| std::ptr::eq(*x, field));
                    at.and_then(|at| sig.params.get(at))
                        .map(|(name, _)| name.clone())
                }
                What::Own(field) => {
                    let step = steps
                        .iter()
                        .find(|s| s.field.as_deref() == Some(&field.name));
                    match step {
                        None => default_value(&field.ty).map(str::to_string),
                        Some(_) => field
                            .initializer
                            .as_deref()
                            .and_then(|java| literal(&field.ty, &source::tokens(java, 1))),
                    }
                }
            };
            let Some(value) = value else { return Ok(None) };
            values.push((m.name.clone(), m.hold(&value)));
        }
        if steps.iter().any(|s| s.field.is_none()) {
            return Ok(None);
        }
        let ty = &self.names.types[id];
        let fields = |name: &str| made_of(name, &values);
        Ok(Some(match decl.form {
            Form::Value => fields(ty),
            Form::Handle => format!("{ty}(Rc::new({}))", fields(&format!("{ty}Fields"))),
            _ => fields(&format!("{ty}Fields")),
        }))
    }

    /// The superclass's fields for a constructor that Java adds: it calls
    /// `super()`, or for an anonymous class hands its arguments on.
    fn plain_base(&self, id: Id, above: Id, f: &Function, sig: &Sig) -> Option<String> {
        if !self.before(above).ok()?.is_empty() {
            return None;
        }
        let name = &self.names.constructors[above][self.constructor_above(above, f)?];
        let fields = self
            .names
            .path(&self.decls, &self.module(id), above, "Fields");
        let skipped = sig.params.len() - f.params.len();
        let args: Vec<&str> = sig.params[skipped..]
            .iter()
            .map(|(n, _)| n.as_str())
            .collect();
        Some(format!("{fields}::{name}({})", args.join(", ")))
    }

    /// The constructor of the superclass that `f`, one Java adds, calls.
    /// `None` for one that can end in an exception.
    fn constructor_above(&self, above: Id, f: &Function) -> Option<usize> {
        let types =
            |params: &[Param]| -> Vec<Type> { params.iter().map(|p| p.ty.clone()).collect() };
        let same = |c: &Function| types(&c.params) == types(&f.params) && c.raises.is_empty();
        self.decls[above].jvm.constructors.iter().position(same)
    }
}

/// Whether the constructor has a `this(..)` or `super(..)`, which can come
/// after statements of its own (`outer.super(..)` too). It is in no block: one
/// that is belongs to a constructor of a class in this one.
fn calls(f: &Function, word: &str) -> bool {
    let mut depth = 0;
    let tokens = source::tokens(&f.snippet.source, 1);
    tokens.windows(2).any(|w| {
        match w[0].text {
            "{" => depth += 1,
            "}" => depth -= 1,
            _ => {}
        }
        depth == 1 && w[0].is(word) && w[1].is("(")
    })
}

/// `TabFields { .. }`, a line for each field.
fn made_of(name: &str, values: &[(String, String)]) -> String {
    let one = |(name, value): &(String, String)| match name == value {
        true => format!("    {name},\n"),
        false => format!("    {name}: {value},\n"),
    };
    match values.is_empty() {
        true => format!("{name} {{}}"),
        false => format!(
            "{name} {{\n{}}}",
            values.iter().map(one).collect::<String>()
        ),
    }
}

/// `match self { .. }` over whole patterns; a type without any has none.
pub(super) fn matching(of: &str, arms: &[(String, String)]) -> String {
    if arms.is_empty() {
        return format!("match *{of} {{}}");
    }
    let mut text = format!("match {of} {{\n");
    for (pattern, value) in arms {
        let _ = writeln!(text, "    {pattern} => {value},");
    }
    text.push('}');
    text
}

/// `text` with every line after the first moved in.
pub(super) fn indented(text: &str, by: usize) -> String {
    text.replace('\n', &format!("\n{}", " ".repeat(by)))
}
