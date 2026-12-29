//! Static fields, the constants of enums, and when a class is initialised.
//!
//! A compile-time constant is a `const`. Every other static field is a cell
//! of the module with a function that reads it and, where the program sets
//! it, one that sets it. `class_init()` runs the static initialiser once,
//! in Java's order. Whatever initialises the class in Java calls it first,
//! unless nobody can tell when it runs.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use serde_json::Value;

use crate::ir::{ClassField, InitStep, JvmKind, Type};
use crate::skeleton::{SlotKind, names};

use super::decls::{Form, Id, has};
use super::source::{self, Kind};
use super::types::{default_value, literal};
use super::{Gen, Put, naming};

/// The cells of the rules' own, by names that no field has.
const CLASS_INIT: &str = "class init";
const CONSTANTS: &str = "constant fields";

/// A static field that is no compile-time constant.
struct Cell<'p> {
    field: &'p ClassField,
    /// `MAIN_NAMES`.
    cell: String,
    /// `names`, and `set_names`.
    get: String,
    set: String,
}

impl<'p> Gen<'p> {
    /// Whether the static initialiser of the class, or of one above it, does
    /// anything that the first values of the cells do not say.
    pub(super) fn needs_init(&self, id: Id) -> bool {
        *self.inits[id].get_or_init(|| self.finds_init(id))
    }

    fn finds_init(&self, id: Id) -> bool {
        let steps = &self.decls[id].jvm.static_init;
        let fields = self.has_constant_fields(id);
        let own = match self.decls[id].form {
            Form::Enum => fields || steps.iter().any(|s| !self.is_constant_step(id, s)),
            _ => !steps.iter().all(|s| self.first_value(id, s).is_some()),
        };
        own || self
            .decls
            .superclass(id)
            .is_some_and(|above| self.needs_init(above))
    }

    /// Whether the class, when its constructors and static methods are
    /// called, has to be initialised first: somebody can tell.
    pub(super) fn guards(&self, id: Id) -> bool {
        let main = self.program.main_class.as_ref();
        let is_main = main.is_some_and(|m| self.decls.find(&m.file, &m.name) == Some(id));
        let mut at = Some(id);
        let mut plain = true;
        while let Some(class) = at {
            plain &= self.decls[class].jvm.static_plain || !self.needs_init(class);
            at = self.decls.superclass(class);
        }
        // The class with `main` is initialised before anything else.
        !plain && !is_main && self.decls[id].form != Form::Enum
    }

    fn is_constant_step(&self, id: Id, step: &InitStep) -> bool {
        let constants = &self.decls[id].jvm.constants;
        step.field
            .as_ref()
            .is_some_and(|f| constants.iter().any(|c| c.name == *f))
    }

    /// The value a field can start with, for a step that only gives it one
    /// the compiler can write.
    fn first_value(&self, id: Id, step: &InitStep) -> Option<String> {
        let field = self.decls[id].static_field(step.field.as_ref()?)?;
        let java = field.initializer.as_deref()?;
        let value = literal(&field.ty, &source::tokens(java, 1))?;
        (!value.contains(".into()")).then_some(value)
    }

    pub(super) fn statics(&mut self, id: Id) -> Result<(), String> {
        self.quiet_init(id)?;
        let side = naming::static_side(&self.decls, &self.names, id);
        let mut given = std::mem::take(self.functions(id));
        given.reserve("CLASS".into());
        self.variants_of(id)
            .into_iter()
            .for_each(|v| given.reserve(v));
        let mut cells = Vec::new();
        let mut consts = String::new();
        for field in self.decls[id].statics() {
            if is_constant(field) && self.decls[id].static_step(&field.name).is_none() {
                let name = given.give(names::value(names::screaming(&field.name)), |_| vec![]);
                let (ty, value) = constant(&field.ty, field)?;
                let _ = writeln!(consts, "    pub const {name}: {ty} = {value};");
                continue;
            }
            let get = given.give(naming::value(&field.name), |n| {
                vec![format!("set_{}", names::bare(n))]
            });
            cells.push(Cell {
                field,
                cell: self.cell(id, &field.name),
                set: format!("set_{}", names::bare(&get)),
                get,
            });
        }
        if !consts.is_empty() {
            let text = format!("\nimpl {side} {{\n{consts}}}\n");
            self.header(id).push_str(&text);
        }
        let init = self.needs_init(id);
        self.cells(id, &cells, init)?;
        self.accessors(id, &side, &cells, init)?;
        if init {
            self.class_init(id, &side, &cells, &mut given)?;
        }
        *self.functions(id) = given;
        if self.decls[id].form == Form::Enum && self.has_constant_fields(id) {
            let (name, cell) = (self.names.types[id].clone(), self.cell(id, CONSTANTS));
            let text = format!(
                "\nimpl std::ops::Deref for {name} {{\n    type Target = {name}Fields;\n\n    fn deref(&self) -> &Self::Target {{\n        {name}::class_init();\n        {cell}.with(|x| x.get(*self as usize))\n    }}\n}}\n"
            );
            self.header(id).push_str(&text);
        }
        Ok(())
    }

    /// The thread-local for a static field or for one of the rules' own; the
    /// same name each time.
    fn cell(&mut self, id: Id, what: &str) -> String {
        if let Some(name) = self.cell_names.get(&(id, what.to_string())) {
            return name.clone();
        }
        let name = names::screaming(&format!(
            "{}_{}",
            self.names.types[id],
            what.replace(' ', "_")
        ));
        let module = self.module(id);
        let name = self.cells.entry(module).or_default().give(name, |_| vec![]);
        self.cell_names.insert((id, what.to_string()), name.clone());
        name
    }

    fn cells(&mut self, id: Id, cells: &[Cell], init: bool) -> Result<(), String> {
        let mut lines = String::new();
        if init {
            let _ = writeln!(
                lines,
                "    static {}: jvm::ClassInit = const {{ jvm::ClassInit::new({:?}) }};",
                self.cell(id, CLASS_INIT),
                self.decls[id].jvm.binary_name
            );
        }
        if self.decls[id].form == Form::Enum && self.has_constant_fields(id) {
            let _ = writeln!(
                lines,
                "    static {}: jvm::Constants<{}Fields> = const {{ jvm::Constants::new() }};",
                self.cell(id, CONSTANTS),
                self.names.types[id]
            );
        }
        for c in cells {
            let ty = self.at(id).owned(&c.field.ty)?;
            let step = self.decls[id].static_step(&c.field.name);
            let known = if init {
                None
            } else {
                step.and_then(|s| self.first_value(id, s))
            };
            let value = known.or_else(|| default_value(&c.field.ty).map(str::to_string));
            let first = match value {
                Some(value) => format!("jvm::Static::new({value})"),
                None => "jvm::Static::unset()".to_string(),
            };
            let _ = writeln!(
                lines,
                "    static {}: jvm::Static<{ty}> = const {{ {first} }};",
                c.cell
            );
        }
        if !lines.is_empty() {
            let text = format!("\nthread_local! {{\n{lines}}}\n");
            self.header(id).push_str(&text);
        }
        Ok(())
    }

    /// The functions that read and set the static fields.
    fn accessors(&mut self, id: Id, side: &str, cells: &[Cell], init: bool) -> Result<(), String> {
        let first = if init {
            format!("{side}::class_init();\n")
        } else {
            String::new()
        };
        for c in cells {
            let java = format!("{}.{}", self.decls[id].name, c.field.name);
            let ty = self.at(id).owned(&c.field.ty)?;
            let body = format!("{first}{}.with(|x| x.get())", c.cell);
            let signature = format!("pub fn {}() -> {ty}", c.get);
            self.put(id, Put::rule(side, &c.get, &java, signature, &body));
            // `static final int[] SQUARES;`: the block below sets it.
            let blank = c.field.readonly && c.field.initializer.is_none();
            if c.field.mutated || blank || !c.field.readonly {
                let body = format!("{first}{}.with(|f| f.set(x))", c.cell);
                let signature = format!("pub fn {}(x: {ty})", c.set);
                self.put(id, Put::rule(side, &c.set, &java, signature, &body));
            }
        }
        Ok(())
    }

    fn class_init(
        &mut self,
        id: Id,
        side: &str,
        cells: &[Cell],
        given: &mut names::Given,
    ) -> Result<(), String> {
        let raises = !self.decls[id].jvm.static_raises.is_empty();
        let (gives, end) = if raises { (true, "?") } else { (false, "") };
        let mut lines = Vec::new();
        if let Some(above) = self.decls.superclass(id).filter(|a| self.needs_init(*a)) {
            let above = naming::static_path(&self.decls, &self.names, &self.module(id), above);
            lines.push(format!("{above}::class_init();"));
        }
        let variants = self.variants_of(id);
        let of_field: BTreeMap<&str, &Cell> =
            cells.iter().map(|c| (c.field.name.as_str(), c)).collect();
        let steps: Vec<&'p InitStep> = self.decls[id].jvm.static_init.iter().collect();
        for step in steps {
            let constant = self.is_constant_step(id, step);
            if constant && !self.has_constant_fields(id) {
                continue;
            }
            let java = format!(
                "{}.{}",
                self.decls[id].name,
                step.field.as_deref().unwrap_or("static { .. }")
            );
            let mut body = None;
            let (name, returns) = if constant {
                let at = self.decls[id]
                    .jvm
                    .constants
                    .iter()
                    .position(|c| Some(&c.name) == step.field.as_ref());
                let at = at.unwrap_or_default();
                body = self.plain_constant(id, at, raises)?;
                let name = format!("init_{}", names::snake_plain(&variants[at]));
                (
                    given.give(name, |_| vec![]),
                    Some(format!("{}Fields", self.names.types[id])),
                )
            } else if let Some(c) = step.field.as_ref().and_then(|f| of_field.get(f.as_str())) {
                let known = c
                    .field
                    .initializer
                    .as_deref()
                    .and_then(|java| literal(&c.field.ty, &source::tokens(java, 1)));
                if let Some(value) = known {
                    lines.push(format!("{}.with(|x| x.set({value}));", c.cell));
                    continue;
                }
                let name = given.give(format!("init_{}", names::bare(&c.get)), |_| vec![]);
                (name, Some(self.at(id).owned(&c.field.ty)?))
            } else {
                (given.give("init_static".into(), |_| vec![]), None)
            };
            let call = format!("{side}::{name}(){end}");
            lines.push(match (&returns, constant) {
                (None, _) => format!("{call};"),
                (Some(_), true) => format!(
                    "let fields = {call};\n{}.with(|x| x.push(fields));",
                    self.cell(id, CONSTANTS)
                ),
                (Some(_), false) => {
                    let c = step.field.as_ref().and_then(|f| of_field.get(f.as_str()));
                    let cell = c.map_or("", |c| &c.cell);
                    format!("let value = {call};\n{cell}.with(|x| x.set(value));")
                }
            });
            let does = match (&returns, constant) {
                (None, _) => "runs the `static { .. }` block",
                (Some(_), true) => "gives the fields of the enum constant",
                (Some(_), false) => "gives the first value of the static field",
            };
            let hint = format!(
                "It {does}: the code the rules wrote calls it once, at its place in Java's order, and nothing else does."
            );
            let returns = match (returns, gives) {
                (Some(ty), true) => format!(" -> Result<{ty}, jvm::Throwable>"),
                (None, true) => " -> Result<(), jvm::Throwable>".into(),
                (Some(ty), false) => format!(" -> {ty}"),
                (None, false) => String::new(),
            };
            let put = Put {
                owner: side,
                name: &name,
                java,
                kind: SlotKind::Constant,
                signature: format!("fn {name}(){returns}"),
                source: step.snippet.source.clone(),
                body: body.map(|b| super::block(&b)),
                file_modes: step.file_modes.clone(),
                hints: vec![hint],
            };
            self.put(id, put);
        }
        lines.push("Ok(())".into());
        let cell = self.cell(id, CLASS_INIT);
        let body = format!(
            "{cell}.with(|class| {{\n    class.run(|| {{\n        {}\n    }})\n}})",
            super::items::indented(&lines.join("\n"), 8)
        );
        let java = format!("{}.<clinit>", self.decls[id].name);
        self.put(
            id,
            Put::rule(
                side,
                "class_init",
                &java,
                "pub fn class_init()".into(),
                &body,
            ),
        );
        Ok(())
    }

    /// The fields of an enum constant whose arguments are all literals.
    fn plain_constant(&self, id: Id, at: usize, raises: bool) -> Result<Option<String>, String> {
        let decl = &self.decls[id];
        let tokens = source::tokens(&decl.jvm.constants[at].source, 1);
        let bare = !tokens.get(1).is_some_and(|t| t.is("("));
        let args = match bare {
            true => Vec::new(),
            false => source::arguments(&tokens).unwrap_or_default(),
        };
        let mut fits = decl
            .jvm
            .constructors
            .iter()
            .enumerate()
            .filter(|(_, f)| f.params.len() == args.len() || f.params.iter().any(|p| p.rest));
        let (Some((which, f)), None) = (fits.next(), fits.next()) else {
            return Ok(None);
        };
        if f.params.iter().any(|p| p.rest) {
            return Ok(None);
        }
        let values: Option<Vec<String>> = f
            .params
            .iter()
            .zip(&args)
            .map(|(p, a)| literal(&p.ty, a))
            .collect();
        let Some(values) = values else {
            return Ok(None);
        };
        let call = format!(
            "{}Fields::{}({})",
            self.names.types[id],
            self.names.constructors[id][which],
            values.join(", ")
        );
        Ok(Some(match (raises, f.raises.is_empty()) {
            (true, true) => format!("Ok({call})"),
            (false, false) => return Ok(None),
            _ => call,
        }))
    }

    /// Stops at a static initialiser that somebody could see running, where
    /// the rules cannot run it at the moment Java does: the first use of a
    /// constant of an enum, or of a class with an interface's default
    /// methods.
    fn quiet_init(&self, id: Id) -> Result<(), String> {
        let decl = &self.decls[id];
        if decl.jvm.static_plain || !self.needs_init(id) {
            return Ok(());
        }
        let default = |m: &super::decls::Meth| !m.is_static && !m.is_abstract && !m.private;
        let visible = match decl.jvm.kind {
            JvmKind::Interface => decl.methods.iter().any(default),
            JvmKind::Enum => !decl.jvm.static_raises.is_empty() || !self.only_fills(id),
            _ => false,
        };
        match visible {
            true => Err(format!(
                "the static initialiser of the {} {}, which may do more than give its fields their values",
                if decl.jvm.kind == JvmKind::Enum {
                    "enum"
                } else {
                    "interface"
                },
                decl.name
            )),
            false => Ok(()),
        }
    }

    /// Whether the static initialiser of an enum and the constructors it
    /// runs only fill collections and fields of the enum itself: they name
    /// no other type of the program and call nothing but these.
    fn only_fills(&self, id: Id) -> bool {
        const CALLS: &[&str] = &[
            "add",
            "charAt",
            "copyOf",
            "entry",
            "get",
            "length",
            "name",
            "of",
            "ofEntries",
            "ordinal",
            "put",
            "putIfAbsent",
            "size",
            "toLowerCase",
            "toUpperCase",
            "unmodifiableList",
            "unmodifiableMap",
            "unmodifiableSet",
            "values",
        ];
        let decl = &self.decls[id];
        let own: Vec<&str> = decl
            .methods
            .iter()
            .filter(|m| self.only_gives(m))
            .map(|m| m.java)
            .collect();
        let others: Vec<&str> = self
            .decls
            .ids()
            .filter(|i| *i != id)
            .filter_map(|i| self.decls[i].simple())
            .collect();
        let steps = decl.jvm.static_init.iter().chain(&decl.jvm.instance_init);
        let steps = steps.map(|s| (&s.snippet, self.is_constant_step(id, s)));
        let constructors = decl.jvm.constructors.iter().map(|c| (&c.snippet, false));
        steps.chain(constructors).all(|(snippet, constant)| {
            let mut tokens = source::tokens(&snippet.source, 1);
            if constant {
                // `PLUS("+") { .. }`: the body is of the methods.
                let args =
                    source::arguments(&tokens).filter(|_| tokens.get(1).is_some_and(|t| t.is("(")));
                tokens = args.unwrap_or_default().concat();
            }
            tokens.iter().enumerate().all(|(i, t)| {
                let called = tokens.get(i + 1).is_some_and(|n| n.is("("));
                let made = i > 0 && tokens[i - 1].is("new");
                let known = matches!(t.text, "for" | "if" | "while" | "this" | "super" | "switch")
                    || CALLS.contains(&t.text)
                    || own.contains(&t.text)
                    || decl.simple() == Some(t.text)
                    || decl.jvm.constants.iter().any(|c| c.name == t.text)
                    || made;
                t.kind != Kind::Word
                    || !others.contains(&t.text) && (!called || known) && !t.is("System")
            })
        })
    }

    /// `return symbol;`.
    fn only_gives(&self, m: &super::decls::Meth) -> bool {
        m.func.is_some_and(|f| {
            let tokens = source::tokens(&f.snippet.source, 1);
            let body = tokens.iter().position(|t| t.is("{")).map(|at| &tokens[at + 1..]);
            matches!(body, Some([give, name, end, close]) if give.is("return") && name.kind == Kind::Word && end.is(";") && close.is("}"))
        })
    }
}

/// `static final int MAX = 4 * 1024`: Java puts the value where the name is.
fn is_constant(field: &ClassField) -> bool {
    field.readonly && field.initializer.is_some()
}

/// The type and the value of a compile-time constant of the type `ty`.
pub(super) fn constant(ty: &Type, field: &ClassField) -> Result<(String, String), String> {
    let known = |ty: &str, value: String| Ok((ty.to_string(), value));
    let missing = || format!("the value of the constant {}", field.name);
    let Some(value) = &field.literal else {
        let text = field
            .initializer
            .as_deref()
            .unwrap_or_default()
            .replace(char::is_whitespace, "");
        let bits = match ty {
            Type::JvmFloat { bits } => *bits,
            _ => return Err(missing()),
        };
        let name = match text.as_str() {
            "Double.NaN" | "Float.NaN" | "0.0/0.0" | "0.0/0" | "0/0.0" | "0.0f/0.0f" => "NAN",
            "Double.POSITIVE_INFINITY"
            | "Float.POSITIVE_INFINITY"
            | "1.0/0.0"
            | "1/0.0"
            | "1.0/0"
            | "1.0f/0.0f" => "INFINITY",
            "Double.NEGATIVE_INFINITY"
            | "Float.NEGATIVE_INFINITY"
            | "-1.0/0.0"
            | "-1/0.0"
            | "-1.0/0"
            | "-1.0f/0.0f" => "NEG_INFINITY",
            _ => return Err(missing()),
        };
        return known(&format!("f{bits}"), format!("f{bits}::{name}"));
    };
    match (ty, value) {
        (Type::JvmInt { bits }, Value::Number(n)) if n.is_i64() => {
            known(&format!("i{bits}"), n.to_string())
        }
        (Type::JvmChar, Value::Number(n)) if n.is_u64() => known("u16", n.to_string()),
        (Type::JvmFloat { bits: 64 }, Value::Number(n)) => {
            known("f64", format!("{:?}", n.as_f64().ok_or_else(missing)?))
        }
        (Type::JvmFloat { .. }, Value::Number(n)) => known(
            "f32",
            format!("{:?}", n.as_f64().ok_or_else(missing)? as f32),
        ),
        (Type::Boolean, Value::Bool(b)) => known("bool", b.to_string()),
        (Type::String, Value::String(text)) => known("&'static str", format!("{text:?}")),
        _ => Err(missing()),
    }
}

/// Whether a method is `native`: its code is not Java.
pub(super) fn is_native(modifiers: &[String]) -> bool {
    has(modifiers, "native")
}
