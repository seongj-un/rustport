//! Rules for Java (issue #344, `docs/convert-java.md`): the types, the
//! static fields and the signatures of a Java program in Rust. The model
//! writes the bodies.
//!
//! - A class is an `Rc` of its fields, so a copy is the same object. A
//!   record is a value. An enum is a Rust enum.
//! - A type with others below it is a Rust enum of the classes that can be
//!   behind it, or a trait object where a lambda can be one ([`decls`]).
//! - What the rules or the runtime cannot do stops the conversion with its
//!   place ([`outside`]).

mod body;
mod calls;
mod decls;
mod exceptions;
mod family;
mod files;
mod inner;
mod items;
mod library;
mod naming;
mod source;
mod statics;
mod streams;
mod types;
mod used;

use std::cell::OnceCell;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use crate::ir::{self, Program};
use crate::text::escape_controls;

use super::{
    JsonReads, RustModule, Skeleton, Slot, SlotKind, mode_caps, module_order, names, one_line_each,
};
use decls::{Decls, Form, Id, MOST_ABOVE};
use naming::Names;
use types::Types;
#[cfg(test)]
pub(crate) use used::of_each_member;
pub use used::{Function, Used};

/// How a Java crate starts, and what its `impl` blocks begin with.
#[derive(Debug, Clone, Default)]
pub(super) struct JavaEntry {
    /// The statements of `main`, inside `jvm::run_main`.
    pub start: Vec<String>,
    /// `impl<T: jvm::Object> Pair<T>`, by module and type.
    pub heads: BTreeMap<(String, String), String>,
    /// What the prompts show of the runtime.
    pub used: Used,
}

pub(super) fn generate(program: &Program, package: &str) -> Skeleton {
    let (program, refused) = inner::generic(program);
    let mut generated = Gen::new(&program, refused);
    generated.types();
    generated.finish(package)
}

/// What the skeleton cannot hold or the runtime does not have, for `convert`
/// to stop at before any model call, in the order of the sources.
pub(super) fn outside(program: &Program) -> Vec<ir::Unsupported> {
    let (program, refused) = inner::generic(program);
    let mut generated = Gen::new(&program, refused);
    generated.types();
    let mut found = generated.stops;
    found.extend(calls::outside(&program, &generated.decls));
    found.extend(files::outside(&program, &generated.decls));
    found.sort_by(|a, b| {
        let key = |u: &ir::Unsupported| (u.file.clone(), u.line, u.column, u.construct.clone());
        key(a).cmp(&key(b))
    });
    found.dedup();
    found
}

/// The text of a module as it is written.
#[derive(Default)]
struct Out {
    header: String,
    slots: Vec<Slot>,
}

struct Gen<'p> {
    program: &'p Program,
    decls: Decls<'p>,
    names: Names,
    /// By Rust module.
    out: BTreeMap<String, Out>,
    heads: BTreeMap<(String, String), String>,
    /// The names of the thread-locals of each module.
    cells: BTreeMap<String, names::Given>,
    /// Those of each type, by what they hold.
    cell_names: BTreeMap<(Id, String), String>,
    /// The names of the functions of each type: [`Gen::functions`].
    functions: BTreeMap<Id, names::Given>,
    /// Every function so far.
    slots: BTreeSet<String>,
    /// By type: [`Gen::needs_init`], once it has been asked.
    inits: Vec<OnceCell<bool>>,
    /// [`calls::has_objects`].
    has_objects: bool,
    stops: Vec<ir::Unsupported>,
}

/// A function of the skeleton before it is a [`Slot`].
struct Put<'a> {
    owner: &'a str,
    name: &'a str,
    /// `Main.Row.add`.
    java: String,
    kind: SlotKind,
    signature: String,
    /// The Java code of it, for the model.
    source: String,
    /// The body, when the rules write it.
    body: Option<String>,
    file_modes: Vec<ir::FileMode>,
    hints: Vec<String>,
}

impl Put<'_> {
    /// A function that the rules write themselves.
    fn rule<'a>(
        owner: &'a str,
        name: &'a str,
        java: &str,
        signature: String,
        body: &str,
    ) -> Put<'a> {
        Put {
            owner,
            name,
            java: java.to_string(),
            kind: SlotKind::Method,
            signature,
            source: String::new(),
            body: Some(block(body)),
            file_modes: Vec::new(),
            hints: Vec::new(),
        }
    }
}

/// `{ .. }` around the lines of a body.
fn block(body: &str) -> String {
    let mut text = String::from("{\n");
    for line in body.lines() {
        if !line.is_empty() {
            text.push_str("    ");
        }
        text.push_str(line);
        text.push('\n');
    }
    text.push('}');
    text
}

impl<'p> Gen<'p> {
    fn new(program: &'p Program, refused: inner::Refused) -> Gen<'p> {
        let mut decls = Decls::new(program);
        for ((file, name), reason) in refused {
            let id = decls.find(&file, &name).expect("a type of the program");
            decls.refused.push((id, reason));
        }
        let names = Names::new(program, &decls);
        let out = names.modules.values().map(|m| (m.clone(), Out::default()));
        Gen {
            program,
            out: out.collect(),
            inits: vec![OnceCell::new(); decls.ids().len()],
            decls,
            names,
            heads: BTreeMap::new(),
            cells: BTreeMap::new(),
            cell_names: BTreeMap::new(),
            functions: BTreeMap::new(),
            slots: BTreeSet::new(),
            has_objects: calls::has_objects(program),
            stops: Vec::new(),
        }
    }

    /// Goes on past what cannot be written, so that every reason is told.
    fn attempt(&mut self, id: Id, part: impl FnOnce(&mut Self) -> Result<(), String>) {
        if let Err(reason) = part(self) {
            self.stop(id, self.decls[id].line(), reason);
        }
    }

    /// The types as the module of `id` writes them.
    fn at(&self, id: Id) -> Types<'_, 'p> {
        Types {
            decls: &self.decls,
            names: &self.names,
            module: self.names.module(&self.decls, id),
        }
    }

    fn module(&self, id: Id) -> String {
        self.names.module(&self.decls, id).to_string()
    }

    /// The module's text so far, to add to.
    fn header(&mut self, id: Id) -> &mut String {
        let module = self.module(id);
        &mut self
            .out
            .get_mut(&module)
            .expect("every file has a module")
            .header
    }

    fn stop(&mut self, id: Id, line: u32, reason: String) {
        self.stops.push(ir::Unsupported {
            file: self.decls[id].file.to_string(),
            line,
            column: 1,
            construct: reason,
            excerpt: self.decls[id].excerpt(line),
        });
    }

    fn put(&mut self, id: Id, mut put: Put) {
        let decl = &self.decls[id];
        let above = match decl.class().and_then(|c| c.extends.as_ref()) {
            Some(ir::Type::Runtime { name, .. }) => Some(name.as_str()),
            _ => None,
        };
        let facts = calls::facts(self.program, self.has_objects, &put.source, above);
        put.hints.extend(facts);
        put.hints.extend(streams::facts(self.program, &put.source));
        let module = self.names.module(&self.decls, id).to_string();
        let slot = Slot {
            id: format!("{module}::{}::{}", put.owner, put.name),
            module: module.clone(),
            ts_file: decl.file.to_string(),
            owner: Some(put.owner.to_string()),
            name: put.name.to_string(),
            ts_name: put.java,
            state: None,
            kind: put.kind,
            signature: Some(put.signature),
            unmapped: None,
            ts_source: put.source,
            writes_files: !put.file_modes.is_empty(),
            file_modes: put.file_modes,
            rule_body: put.body,
            regex_helper: false,
            hints: put.hints,
        };
        if !self.slots.insert(slot.id.clone()) {
            let (owner, name) = (slot.owner.unwrap_or_default(), slot.name);
            let reason = format!("two functions of {owner} with the name {name} in Rust");
            return self.stop(id, self.decls[id].line(), reason);
        }
        self.out
            .get_mut(&module)
            .expect("every file has a module")
            .slots
            .push(slot);
    }

    /// Writes every type. What cannot be written is in `stops`.
    fn types(&mut self) {
        for (id, reason) in std::mem::take(&mut self.decls.refused) {
            self.stop(id, self.decls[id].line(), reason);
        }
        if let Some(id) = self.decls.too_long {
            let reason = format!(
                "the type {}, which has more than {MOST_ABOVE} types of the program above it",
                self.decls[id].name
            );
            return self.stop(id, self.decls[id].line(), reason);
        }
        for id in self.decls.ids() {
            if matches!(self.decls[id].form, Form::Body(_)) {
                continue;
            }
            self.item(id);
        }
    }

    fn finish(mut self, package: &str) -> Skeleton {
        let mut modules = Vec::new();
        let mut slots = Vec::new();
        for file in module_order(self.program) {
            let name = self.names.modules[&file].clone();
            let out = self.out.remove(&name).unwrap_or_default();
            modules.push(RustModule {
                header: format!("{}{}", self.head(&file, &name), out.header),
                name,
                ts_file: file,
                inits: Vec::new(),
            });
            slots.extend(out.slots);
        }
        let place = |u: &ir::Unsupported| {
            format!(
                "{}:{}: 지원하지 않는 구문({}): {}",
                u.file, u.line, u.construct, u.excerpt
            )
        };
        let mut notes: Vec<String> = self.program.unsupported.iter().map(place).collect();
        notes.extend(self.stops.iter().map(place));
        let start = self.start();
        Skeleton {
            package: package.to_string(),
            modules,
            slots,
            notes: one_line_each(notes),
            thrown: String::new(),
            impl_generics: BTreeMap::new(),
            python: None,
            script: None,
            c: None,
            go: None,
            java: Some(JavaEntry {
                start,
                heads: self.heads,
                used: used::used(self.program, &self.decls),
            }),
            references: BTreeMap::new(),
            includes: BTreeMap::new(),
            json_reads: JsonReads::default(),
            mode_caps: mode_caps(self.program),
            mode_caps_widened: Vec::new(),
            model_types: Vec::new(),
            classes: BTreeMap::new(),
            above: Default::default(),
            recursion_limit: String::new(),
        }
    }

    /// The comment and the `use` lines of a module.
    fn head(&self, file: &str, module: &str) -> String {
        let mut text = format!(
            "//! Converted from Java `{}` by rustport.\n\nuse std::rc::Rc;\n\nuse crate::jvm::{{self, Enum as _, Object as _, OrThrow as _}};\n",
            escape_controls(file)
        );
        let mut from: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
        for (name, home) in self.names.imports.get(module).into_iter().flatten() {
            from.entry(home).or_default().insert(name);
        }
        for (home, names) in from {
            let names: Vec<&str> = names.into_iter().collect();
            let _ = match names[..] {
                [one] => writeln!(text, "use crate::{home}::{one};"),
                _ => writeln!(text, "use crate::{home}::{{{}}};", names.join(", ")),
            };
        }
        text
    }

    /// The statements that run the program's `main`.
    fn start(&self) -> Vec<String> {
        let main = self.program.main_class.as_ref();
        let Some(id) = main.and_then(|m| self.decls.find(&m.file, &m.name)) else {
            return Vec::new();
        };
        let class = naming::static_path(&self.decls, &self.names, "", id);
        let mut start = Vec::new();
        if self.needs_init(id) {
            start.push(format!("{class}::class_init();"));
        }
        let methods = &self.decls[id].methods;
        let at = methods
            .iter()
            .position(|m| m.signature == "main(java.lang.String[])");
        if let Some(at) = at {
            let raises = methods[at].func.is_some_and(|f| !f.raises.is_empty());
            let end = if raises { "?" } else { "" };
            let name = &self.names.methods[id][at];
            start.push(format!("{class}::{name}(&args){end};"));
        }
        start
    }
}
