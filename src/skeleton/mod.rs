//! The skeleton: a Rust crate made by rules from the intermediate
//! representation, with every function body left as `todo!()`
//! (`docs/convert.md`).
//!
//! - One Rust module per TypeScript file (`report.ts` is `report`; a name
//!   Rust or the skeleton already uses gets `_ts`: `main.ts` is `main_ts`).
//! - Types by [`types::Types`]; constants with a literal value as `const`;
//!   other constants as functions returning the value.
//! - Every function, method, constructor, non-literal constant and the
//!   top-level statements of a module become a [`Slot`]: a signature fixed
//!   by the rules and a body the model writes. A function whose signature
//!   the rules cannot write (generic functions, unmappable types) is a slot
//!   without a signature: the model writes it whole, with the reason kept
//!   for the report.
//! - `src/js.rs` is the fixed runtime of JavaScript behavior
//!   ([`RUNTIME_JS`]); `src/thrown.rs` holds `Exception`, one variant per
//!   error class plus runtime errors; functions that can throw return
//!   `Result<_, Exception>`.

pub mod names;
pub mod types;

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use crate::ir::{self, Item, Program, Type};
use types::{RTy, Types};

/// The JavaScript runtime every converted crate gets as `src/js.rs`.
pub const RUNTIME_JS: &str = include_str!("runtime_js.rs");

/// The Python runtime every converted Python crate gets as `src/py.rs` and
/// its submodules in `src/py/`. Only these files are copied; the tests and
/// `cpython_expected.py` next to them stay in rustport.
pub const RUNTIME_PY: &[(&str, &str)] = &[
    ("src/py.rs", include_str!("runtime_py/mod.rs")),
    ("src/py/argparse.rs", include_str!("runtime_py/argparse.rs")),
    ("src/py/csv.rs", include_str!("runtime_py/csv.rs")),
    ("src/py/json.rs", include_str!("runtime_py/json.rs")),
];

/// Dependencies of every converted crate (all on the allowed list).
const CARGO_DEPENDENCIES: &str = "indexmap = { version = \"2\", features = [\"serde\"] }\n\
regex = \"1\"\n\
serde = { version = \"1\", features = [\"derive\"] }\n\
serde_json = { version = \"1\", features = [\"preserve_order\"] }\n";

/// Module names the skeleton itself uses or Rust reserves.
const RESERVED_MODULES: &[&str] = &[
    "main", "js", "thrown", "lib", "std", "core", "alloc", "crate",
];

/// What kind of code a slot holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SlotKind {
    Function,
    Method,
    Constructor,
    /// A constant whose value is not a literal: a function returning it.
    Constant,
    /// A constant some function changes (`seen.add(x)`): the function
    /// returns its initial value, and the value lives in a thread-local
    /// `<NAME>_STATE` (see [`shared_state_name`]).
    SharedConstant,
    /// The module's top-level statements: `module_init()`.
    ModuleInit,
}

/// A function the model writes (or the rules wrote).
#[derive(Debug, Clone)]
pub struct Slot {
    /// `ledger::Ledger::add`.
    pub id: String,
    pub module: String,
    pub ts_file: String,
    /// The type of the `impl` block, for methods and constructors.
    pub owner: Option<String>,
    pub name: String,
    /// The TypeScript name (`Ledger.add`, `parseArgs`).
    pub ts_name: String,
    pub kind: SlotKind,
    /// `pub fn add(&mut self, tx: &Transaction)`; `None` when the model
    /// writes the signature too.
    pub signature: Option<String>,
    /// Why the rules left the signature to the model.
    pub unmapped: Option<String>,
    /// The TypeScript source of the function (or constant, or statements).
    pub ts_source: String,
    /// The TypeScript code writes files, so the Rust code may.
    pub writes_files: bool,
    /// A body the rules wrote; such slots never go to the model.
    pub rule_body: Option<String>,
}

impl Slot {
    /// The stub: the signature with a `todo!()` body.
    pub fn stub(&self) -> Option<String> {
        if let Some(body) = &self.rule_body {
            return self.signature.as_ref().map(|s| format!("{s} {body}"));
        }
        self.signature
            .as_ref()
            .map(|s| format!("{s} {{\n    todo!()\n}}"))
    }
}

/// A Rust module of the skeleton.
#[derive(Debug, Clone)]
pub struct RustModule {
    pub name: String,
    pub ts_file: String,
    /// `use` lines, type declarations and literal constants.
    pub header: String,
    /// Has top-level statements (`module_init` is called from `main`).
    pub has_init: bool,
}

/// The rules' output for one program.
#[derive(Debug, Clone)]
pub struct Skeleton {
    pub package: String,
    /// In fill order: a module comes after the modules it imports.
    pub modules: Vec<RustModule>,
    pub slots: Vec<Slot>,
    /// Constructs the rules could not convert, and why. Each one also
    /// shows up as an unmapped slot or a missing type.
    pub notes: Vec<String>,
    thrown: String,
    /// Type parameters of generic classes, by (module, Rust name).
    impl_generics: BTreeMap<(String, String), Vec<String>>,
}

/// The last part of the [`Placed::id`] of a model's `use` line
/// (`report::#use`).
pub const USE_ID: &str = "#use";

/// Code for one slot or helper in a rendered file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Placed {
    /// Slot id, or `module::helper` for a helper function.
    pub id: String,
    pub file: String,
    /// 1-based, inclusive.
    pub first_line: usize,
    pub last_line: usize,
}

/// Filled code: per slot id the whole function; per module the model's
/// helper items (keyed `fn name`, `struct Name`, `impl Trait for Name` ...)
/// and `use` lines; per (module, type) helper methods.
#[derive(Debug, Clone, Default)]
pub struct Filled {
    pub functions: BTreeMap<String, String>,
    pub items: BTreeMap<String, Vec<(String, String)>>,
    pub methods: BTreeMap<(String, String), Vec<(String, String)>>,
    pub uses: BTreeMap<String, BTreeSet<String>>,
}

impl Filled {
    /// Sets the code of a helper item, replacing one with the same key.
    pub fn set_item(&mut self, module: &str, key: &str, code: String) {
        let items = self.items.entry(module.to_string()).or_default();
        match items.iter_mut().find(|(k, _)| k == key) {
            Some(item) => item.1 = code,
            None => items.push((key.to_string(), code)),
        }
    }

    /// Sets the code of a helper method, replacing one with the same name.
    pub fn set_method(&mut self, module: &str, owner: &str, name: &str, code: String) {
        let methods = self
            .methods
            .entry((module.to_string(), owner.to_string()))
            .or_default();
        match methods.iter_mut().find(|(n, _)| n == name) {
            Some(method) => method.1 = code,
            None => methods.push((name.to_string(), code)),
        }
    }

    /// The code of a slot, helper item (`module::key`) or helper method
    /// (`module::Owner::name`).
    pub fn code(&self, id: &str) -> Option<&str> {
        if let Some(code) = self.functions.get(id) {
            return Some(code);
        }
        let (module, rest) = id.split_once("::")?;
        if let Some((_, code)) = self
            .items
            .get(module)
            .and_then(|items| items.iter().find(|(k, _)| k == rest))
        {
            return Some(code);
        }
        let (owner, name) = rest.split_once("::")?;
        self.methods
            .get(&(module.to_string(), owner.to_string()))
            .and_then(|m| m.iter().find(|(n, _)| n == name))
            .map(|(_, code)| code.as_str())
    }

    /// Whether the model's code holds this function, helper or method.
    pub fn contains(&self, id: &str) -> bool {
        if self.functions.contains_key(id) {
            return true;
        }
        let Some((module, rest)) = id.split_once("::") else {
            return false;
        };
        if self
            .items
            .get(module)
            .is_some_and(|items| items.iter().any(|(k, _)| k == rest))
        {
            return true;
        }
        rest.split_once("::").is_some_and(|(owner, name)| {
            self.methods
                .get(&(module.to_string(), owner.to_string()))
                .is_some_and(|methods| methods.iter().any(|(n, _)| n == name))
        })
    }

    /// Takes the model's code for `id` out (a function, helper item or
    /// method that keeps failing); returns whether there was any.
    pub fn remove(&mut self, id: &str) -> bool {
        let had = self.contains(id);
        self.functions.remove(id);
        let Some((module, rest)) = id.split_once("::") else {
            return had;
        };
        if let Some(items) = self.items.get_mut(module) {
            items.retain(|(k, _)| k != rest);
        }
        if let Some((owner, name)) = rest.split_once("::")
            && let Some(methods) = self
                .methods
                .get_mut(&(module.to_string(), owner.to_string()))
        {
            methods.retain(|(n, _)| n != name);
        }
        had
    }
}

/// The crate's files, relative path to content, and where each function is.
#[derive(Debug, Clone)]
pub struct Rendered {
    pub files: BTreeMap<String, String>,
    pub placed: Vec<Placed>,
}

impl Rendered {
    /// The slot or helper at a line of a file.
    pub fn at(&self, file: &str, line: usize) -> Option<&Placed> {
        self.placed
            .iter()
            .find(|p| p.file == file && p.first_line <= line && line <= p.last_line)
    }
}

/// Builds the skeleton of `program`; the crate and binary are `package`.
pub fn generate(program: &Program, package: &str) -> Skeleton {
    let order = module_order(program);
    let mut modules_by_file = BTreeMap::new();
    let mut used = BTreeSet::new();
    for module in &program.modules {
        let stem = module.file.trim_end_matches(".ts").replace('/', "_");
        let mut name = names::snake_plain(&stem);
        if RESERVED_MODULES.contains(&name.as_str()) || !names::is_plain_ident(&name) {
            name = format!("{name}_ts");
        }
        let name = names::unique(name, |n| used.contains(n));
        used.insert(name.clone());
        modules_by_file.insert(module.file.clone(), name);
    }
    let mut types = Types::new(program, modules_by_file.clone());
    types.declare_all();
    let mut notes = Vec::new();
    for ((file, ts_name), declared) in &types.declared {
        if let Some(Err(reason)) = &declared.result {
            notes.push(format!("{file}: {ts_name}: {reason}"));
        }
    }

    let mut builder = Gen {
        program,
        types,
        modules_by_file: modules_by_file.clone(),
        slots: Vec::new(),
        notes,
        fn_names: BTreeMap::new(),
        impl_generics: BTreeMap::new(),
        shared: BTreeMap::new(),
    };
    builder.name_values();
    let mut modules = Vec::new();
    for file in &order {
        let module = program.module(file).expect("ordered modules exist");
        modules.push(builder.module(module));
    }
    let thrown = builder.thrown();
    for u in &program.unsupported {
        builder.notes.push(format!(
            "{}:{}: 지원하지 않는 구문({}): {}",
            u.file, u.line, u.construct, u.excerpt
        ));
    }
    Skeleton {
        package: package.to_string(),
        modules,
        slots: builder.slots,
        notes: builder.notes,
        thrown,
        impl_generics: builder.impl_generics,
    }
}

/// Files in an order where imported modules come first.
fn module_order(program: &Program) -> Vec<String> {
    let mut done: Vec<String> = Vec::new();
    let mut visiting = BTreeSet::new();
    fn visit(
        program: &Program,
        file: &str,
        done: &mut Vec<String>,
        visiting: &mut BTreeSet<String>,
    ) {
        if done.iter().any(|f| f == file) || !visiting.insert(file.to_string()) {
            return;
        }
        if let Some(module) = program.module(file) {
            for import in &module.imports {
                if let Some(dep) = &import.file {
                    visit(program, dep, done, visiting);
                }
            }
        }
        done.push(file.to_string());
    }
    for module in &program.modules {
        visit(program, &module.file, &mut done, &mut visiting);
    }
    done
}

struct Gen<'p> {
    program: &'p Program,
    types: Types<'p>,
    modules_by_file: BTreeMap<String, String>,
    slots: Vec<Slot>,
    notes: Vec<String>,
    /// (file, TypeScript name) of functions and constants to their Rust
    /// name.
    fn_names: BTreeMap<(String, String), String>,
    impl_generics: BTreeMap<(String, String), Vec<String>>,
    /// (file, TypeScript name) of constants kept in a thread-local, to
    /// the thread-local's name.
    shared: BTreeMap<(String, String), String>,
}

/// The thread-local that holds a module constant functions change:
/// `seen` is `SEEN_STATE`.
pub fn shared_state_name(ts_name: &str) -> String {
    format!("{}_STATE", names::screaming(ts_name))
}

/// The thread-local of a shared constant (`ts_name`, read by the function
/// `fn_name`) holding a `ty`.
fn shared_state_decl(ts_name: &str, fn_name: &str, ty: &str) -> String {
    let state = shared_state_name(ts_name);
    format!(
        "thread_local! {{\n    /// `{ts_name}`, which functions change. Read it with `{state}.with_borrow(|v| ...)`, change it with `{state}.with_borrow_mut(|v| ...)`.\n    pub static {state}: std::cell::RefCell<{ty}> = std::cell::RefCell::new({fn_name}());\n}}"
    )
}

/// The return type of a function with no parameters as written (`()`
/// without one); `None` when `code` is not such a function.
fn return_type_of(code: &str) -> Option<String> {
    let file: syn::File = syn::parse_str(code).ok()?;
    let syn::Item::Fn(f) = file.items.first()? else {
        return None;
    };
    if !f.sig.inputs.is_empty() || !f.sig.generics.params.is_empty() {
        return None;
    }
    match &f.sig.output {
        syn::ReturnType::Default => Some("()".to_string()),
        syn::ReturnType::Type(..) => {
            let sig = signature_of(code)?;
            let (_, ty) = sig.split_once("->")?;
            Some(ty.trim().to_string())
        }
    }
}

impl Slot {
    /// For a shared constant whose type the model writes: the
    /// thread-local that goes after the model's function (`code`), typed
    /// by its return type.
    fn state_after(&self, code: &str) -> Option<String> {
        if self.kind != SlotKind::SharedConstant || self.signature.is_some() {
            return None;
        }
        let ty = return_type_of(code)?;
        Some(shared_state_decl(&self.ts_name, &self.name, &ty))
    }
}

const WRITE_CALLS: &[&str] = &[
    "writeFileSync",
    "appendFileSync",
    "mkdirSync",
    "rmSync",
    "rmdirSync",
    "unlinkSync",
    "renameSync",
    "copyFileSync",
    "writeFile(",
    "appendFile(",
    "createWriteStream",
    "writeSync",
    "mkdtempSync",
];

fn writes_files(source: &str) -> bool {
    WRITE_CALLS.iter().any(|call| source.contains(call))
}

fn is_literal_const(c: &ir::Const) -> bool {
    matches!(
        c.literal,
        Some(
            serde_json::Value::String(_)
                | serde_json::Value::Number(_)
                | serde_json::Value::Bool(_)
        )
    )
}

impl Gen<'_> {
    /// Rust names of every function and constant, so imports and other
    /// modules can refer to them.
    fn name_values(&mut self) {
        for module in &self.program.modules {
            let mut taken: BTreeSet<String> = BTreeSet::new();
            for item in &module.items {
                let name = match item {
                    Item::Function(f) => names::value(names::snake(&f.name)),
                    Item::Const(c) if is_literal_const(c) => names::screaming(&c.name),
                    Item::Const(c) => names::value(names::snake(&c.name)),
                    _ => continue,
                };
                let name = names::unique(name, |n| taken.contains(n) || n == "module_init");
                taken.insert(name.clone());
                self.fn_names
                    .insert((module.file.clone(), item.name().to_string()), name);
            }
        }
    }

    /// The Rust name an imported TypeScript name refers to.
    fn exported_name(&self, file: &str, name: &str) -> Option<String> {
        if let Some(declared) = self
            .types
            .declared
            .get(&(file.to_string(), name.to_string()))
        {
            return Some(declared.name.clone());
        }
        self.fn_names
            .get(&(file.to_string(), name.to_string()))
            .cloned()
    }

    fn module(&mut self, module: &ir::Module) -> RustModule {
        let rust_mod = self.modules_by_file[&module.file].clone();
        let mut header = format!(
            "//! Converted from `{}` by rustport.\n\nuse std::rc::Rc;\n\nuse indexmap::{{IndexMap, IndexSet}};\n\nuse crate::js;\nuse crate::thrown::Exception;\n",
            module.file
        );
        for import in &module.imports {
            let Some(dep) = &import.file else { continue };
            let Some(dep_mod) = self.modules_by_file.get(dep).cloned() else {
                continue;
            };
            let mut parts = Vec::new();
            for name in &import.names {
                match name.name.as_str() {
                    "*" => {
                        let _ = writeln!(
                            header,
                            "use crate::{dep_mod} as {};",
                            names::value(names::snake(&name.alias))
                        );
                    }
                    "default" => self.notes.push(format!(
                        "{}: 기본(default) import는 지원하지 않습니다: {}",
                        module.file, import.from
                    )),
                    // A type the rules could not declare: there is nothing
                    // to import (the reason is in the notes already).
                    _ if self
                        .types
                        .declared
                        .get(&(dep.clone(), name.name.clone()))
                        .is_some_and(|d| matches!(d.result, Some(Err(_)))) =>
                    {
                        self.notes.push(format!(
                            "{}: {}에서 가져오는 {}는 규칙이 옮기지 못한 타입이라 가져오지 않습니다",
                            module.file, import.from, name.name
                        ));
                    }
                    _ => match self.exported_name(dep, &name.name) {
                        Some(rust) => {
                            let local = if name.alias == name.name {
                                rust.clone()
                            } else if rust
                                .chars()
                                .all(|c| c.is_uppercase() || c == '_' || c.is_ascii_digit())
                            {
                                names::screaming(&name.alias)
                            } else if rust.chars().next().is_some_and(char::is_uppercase) {
                                names::pascal(&name.alias)
                            } else {
                                names::value(names::snake(&name.alias))
                            };
                            if local == rust {
                                parts.push(rust);
                            } else {
                                parts.push(format!("{rust} as {local}"));
                            }
                            // A constant kept in a thread-local comes with it.
                            if let Some(state) = self.shared.get(&(dep.clone(), name.name.clone()))
                            {
                                parts.push(state.clone());
                            }
                        }
                        None => self.notes.push(format!(
                            "{}: {}에서 가져오는 {}를 찾지 못했습니다",
                            module.file, import.from, name.name
                        )),
                    },
                }
            }
            if !parts.is_empty() {
                parts.sort();
                parts.dedup();
                let _ = writeln!(header, "use crate::{dep_mod}::{{{}}};", parts.join(", "));
            }
        }
        header.push('\n');
        for item in &module.items {
            self.item(module, &rust_mod, item, &mut header);
        }
        if let Some(decls) = self.types.decls.get(&rust_mod) {
            for decl in decls {
                header.push_str(decl);
                header.push('\n');
            }
        }
        let has_init = !module.statements.is_empty();
        if has_init {
            let source: Vec<&str> = module
                .statements
                .iter()
                .map(|s| s.source.as_str())
                .collect();
            let source = source.join("\n");
            self.slots.push(Slot {
                id: format!("{rust_mod}::module_init"),
                module: rust_mod.clone(),
                ts_file: module.file.clone(),
                owner: None,
                name: "module_init".into(),
                ts_name: "(top-level statements)".into(),
                kind: SlotKind::ModuleInit,
                signature: Some("pub fn module_init()".into()),
                unmapped: None,
                writes_files: writes_files(&source),
                ts_source: source,
                rule_body: None,
            });
        }
        RustModule {
            name: rust_mod,
            ts_file: module.file.clone(),
            header,
            has_init,
        }
    }

    fn item(&mut self, module: &ir::Module, rust_mod: &str, item: &Item, header: &mut String) {
        match item {
            Item::Function(f) => {
                let name = self.fn_names[&(module.file.clone(), f.name.clone())].clone();
                let slot =
                    self.function_slot(module, rust_mod, None, &name, f, SlotKind::Function, None);
                self.slots.push(slot);
            }
            Item::Const(c) => self.constant(module, rust_mod, c, header),
            Item::Class(c) => self.class(module, rust_mod, c),
            Item::TypeAlias(_) | Item::Interface(_) | Item::Enum(_) => {}
        }
    }

    fn constant(
        &mut self,
        module: &ir::Module,
        rust_mod: &str,
        c: &ir::Const,
        header: &mut String,
    ) {
        let name = self.fn_names[&(module.file.clone(), c.name.clone())].clone();
        match &c.literal {
            Some(serde_json::Value::String(s)) => {
                let _ = writeln!(header, "pub const {name}: &str = {s:?};");
                return;
            }
            Some(serde_json::Value::Number(n)) => {
                let value = n.as_f64().unwrap_or(f64::NAN);
                let _ = writeln!(header, "pub const {name}: f64 = {value:?};");
                return;
            }
            Some(serde_json::Value::Bool(b)) => {
                let _ = writeln!(header, "pub const {name}: bool = {b};");
                return;
            }
            _ => {}
        }
        // A constant holding a function is that function.
        let function_type = match &c.ty {
            Type::Function { params, returns } => Some((params.clone(), (**returns).clone())),
            _ => None,
        };
        if let Some((params, returns)) = function_type {
            let f = ir::Function {
                name: c.name.clone(),
                exported: c.exported,
                type_params: vec![],
                params,
                returns,
                generator: false,
                is_async: false,
                arrow: true,
                throws: false,
                snippet: c.snippet.clone(),
                raises: vec![],
                throws_because: vec![],
                observed_returns: vec![],
                decorators: vec![],
            };
            let slot =
                self.function_slot(module, rust_mod, None, &name, &f, SlotKind::Function, None);
            self.slots.push(slot);
            return;
        }
        let hint = names::pascal(&c.name);
        // Read through a function, a constant that code changes would
        // start over at every read; it is kept in a thread-local instead,
        // which the function only fills. Without a Rust type the model
        // writes the function, and the thread-local follows its return
        // type ([`Skeleton::render`]).
        let kind = if c.mutated {
            self.shared.insert(
                (module.file.clone(), c.name.clone()),
                shared_state_name(&c.name),
            );
            SlotKind::SharedConstant
        } else {
            SlotKind::Constant
        };
        let (signature, unmapped) = match self.types.value(&c.ty, &module.file, rust_mod, &hint) {
            Ok(ty) => {
                if c.mutated {
                    header.push('\n');
                    header.push_str(&shared_state_decl(&c.name, &name, &ty.owned()));
                    header.push('\n');
                }
                (Some(format!("pub fn {name}() -> {}", ty.owned())), None)
            }
            Err(reason) => (None, Some(reason)),
        };
        if let Some(reason) = &unmapped {
            self.notes.push(format!(
                "{}: 상수 {}의 타입을 정하지 못해 모델이 함수 전체를 씁니다: {reason}",
                module.file, c.name
            ));
        }
        self.slots.push(Slot {
            id: format!("{rust_mod}::{name}"),
            module: rust_mod.to_string(),
            ts_file: module.file.clone(),
            owner: None,
            name,
            ts_name: c.name.clone(),
            kind,
            signature,
            unmapped,
            ts_source: c.snippet.source.clone(),
            writes_files: false,
            rule_body: None,
        });
    }

    fn class(&mut self, module: &ir::Module, rust_mod: &str, class: &ir::Class) {
        let key = (module.file.clone(), class.name.clone());
        let Some(declared) = self.types.declared.get(&key).cloned() else {
            return;
        };
        let owner = declared.name.clone();
        let failed = matches!(declared.result, Some(Err(_)));
        if failed {
            // The note was taken when the types were declared.
            return;
        }
        if !class.type_params.is_empty() {
            self.impl_generics.insert(
                (rust_mod.to_string(), owner.clone()),
                class.type_params.clone(),
            );
        }
        let self_ty = RTy::Named {
            path: owner.clone(),
            copy: false,
            plain: true,
            hashable: false,
            class: true,
        };
        match &class.constructor {
            Some(ctor) => {
                let slot = self.function_slot(
                    module,
                    rust_mod,
                    Some(&owner),
                    "new",
                    ctor,
                    SlotKind::Constructor,
                    Some(&self_ty),
                );
                self.slots.push(slot);
            }
            None => self.default_constructor(module, rust_mod, &owner, class),
        }
        for method in &class.methods {
            let name = names::snake(&method.function.name);
            let mut slot = self.method_slot(module, rust_mod, &owner, &name, method);
            slot.ts_name = format!("{}.{}", class.name, method.function.name);
            self.slots.push(slot);
        }
    }

    /// `new()` for a class without a constructor: the field initializers,
    /// written by rules when each one is a plain literal.
    fn default_constructor(
        &mut self,
        module: &ir::Module,
        rust_mod: &str,
        owner: &str,
        class: &ir::Class,
    ) {
        let fields = self
            .types
            .class_fields
            .get(&(rust_mod.to_string(), owner.to_string()))
            .cloned()
            .unwrap_or_default();
        let error = !class.error_chain.is_empty();
        let mut inits = Vec::new();
        let mut all_rules = true;
        for (rust_name, ty, init, builtin) in &fields {
            let value = if error && *builtin {
                if rust_name == "name" {
                    Some("\"Error\".to_string()".to_string())
                } else {
                    Some("message.to_string()".to_string())
                }
            } else {
                rule_initializer(ty, init.as_deref())
            };
            match value {
                Some(v) => inits.push(format!("{rust_name}: {v}")),
                None => all_rules = false,
            }
        }
        let signature = if error {
            "pub fn new(message: &str) -> Self".to_string()
        } else {
            "pub fn new() -> Self".to_string()
        };
        let rule_body = all_rules.then(|| {
            if inits.is_empty() {
                format!("{{\n    {owner} {{}}\n}}")
            } else {
                format!(
                    "{{\n    {owner} {{\n        {},\n    }}\n}}",
                    inits.join(",\n        ")
                )
            }
        });
        self.slots.push(Slot {
            id: format!("{rust_mod}::{owner}::new"),
            module: rust_mod.to_string(),
            ts_file: module.file.clone(),
            owner: Some(owner.to_string()),
            name: "new".into(),
            ts_name: format!("{} (field initializers)", class.name),
            kind: SlotKind::Constructor,
            signature: Some(signature),
            unmapped: None,
            ts_source: class.snippet.source.clone(),
            writes_files: false,
            rule_body,
        });
    }

    fn method_slot(
        &mut self,
        module: &ir::Module,
        rust_mod: &str,
        owner: &str,
        name: &str,
        method: &ir::Method,
    ) -> Slot {
        let receiver = if method.is_static {
            None
        } else if method.mutates_this {
            Some("&mut self")
        } else {
            Some("&self")
        };
        let mut slot = self.function_slot(
            module,
            rust_mod,
            Some(owner),
            name,
            &method.function,
            SlotKind::Method,
            None,
        );
        if let (Some(sig), Some(receiver)) = (&slot.signature, receiver) {
            let open = sig.find('(').expect("signatures have parameters");
            let rest = &sig[open + 1..];
            let joined = if rest.starts_with(')') {
                format!("{}({receiver}{rest}", &sig[..open])
            } else {
                format!("{}({receiver}, {rest}", &sig[..open])
            };
            // A changing method that returns a project class instance hands
            // out the stored one, as JavaScript does (`getOrCreate`).
            let class_return = returns_class(self.program, &method.function.returns);
            slot.signature = Some(if method.mutates_this && class_return {
                mutable_return(&joined)
            } else {
                joined
            });
        }
        slot
    }

    #[allow(clippy::too_many_arguments)]
    fn function_slot(
        &mut self,
        module: &ir::Module,
        rust_mod: &str,
        owner: Option<&str>,
        name: &str,
        f: &ir::Function,
        kind: SlotKind,
        constructs: Option<&RTy>,
    ) -> Slot {
        let id = match owner {
            Some(o) => format!("{rust_mod}::{o}::{name}"),
            None => format!("{rust_mod}::{name}"),
        };
        let (signature, unmapped) = match self.signature(module, rust_mod, name, f, constructs) {
            Ok(sig) => (Some(sig), None),
            Err(reason) => {
                self.notes.push(format!(
                    "{}: {}의 시그니처를 규칙으로 정하지 못해 모델이 함수 전체를 씁니다: {reason}",
                    module.file, f.name
                ));
                (None, Some(reason))
            }
        };
        Slot {
            id,
            module: rust_mod.to_string(),
            ts_file: module.file.clone(),
            owner: owner.map(str::to_string),
            name: name.to_string(),
            ts_name: f.name.clone(),
            kind,
            signature,
            unmapped,
            writes_files: writes_files(&f.snippet.source),
            ts_source: f.snippet.source.clone(),
            rule_body: None,
        }
    }

    /// `pub fn name(params) -> ret` (without a receiver).
    fn signature(
        &mut self,
        module: &ir::Module,
        rust_mod: &str,
        name: &str,
        f: &ir::Function,
        constructs: Option<&RTy>,
    ) -> Result<String, String> {
        if !f.type_params.is_empty() {
            return Err(format!(
                "제네릭 함수(타입 매개변수 {}의 제약은 중간 표현에 없음)",
                f.type_params.join(", ")
            ));
        }
        if f.is_async {
            return Err("async 함수".into());
        }
        let hint = names::pascal(&f.name);
        let mut params = Vec::new();
        let mut seen = BTreeSet::new();
        for p in &f.params {
            let ty = if p.rest {
                match &p.ty {
                    Type::Array { element } => {
                        let elem = self.types.value(element, &module.file, rust_mod, &hint)?;
                        format!("&[{}]", elem.owned())
                    }
                    other => {
                        return Err(format!(
                            "배열이 아닌 나머지 매개변수({})",
                            types::describe(other)
                        ));
                    }
                }
            } else {
                let mapped = self
                    .types
                    .value(
                        &p.ty,
                        &module.file,
                        rust_mod,
                        &format!("{hint}{}", names::pascal(&p.name)),
                    )
                    .map_err(|e| format!("매개변수 {}: {e}", p.name))?;
                let param = match &mapped {
                    RTy::Json => "&impl serde::Serialize".to_string(),
                    other => other.param(p.mutated),
                };
                if (p.optional || p.default.is_some()) && !matches!(mapped, RTy::Option(..)) {
                    format!("Option<{param}>")
                } else {
                    param
                }
            };
            let pname = names::unique(names::snake(&p.name), |n| seen.contains(n));
            seen.insert(pname.clone());
            params.push(format!("{pname}: {ty}"));
        }
        let ret = match constructs {
            Some(_) => "Self".to_string(),
            None => {
                let mapped = self
                    .types
                    .value(&f.returns, &module.file, rust_mod, &hint)
                    .map_err(|e| format!("반환 타입: {e}"))?;
                if matches!(mapped, RTy::Json) {
                    return Err("반환 타입이 unknown/any".into());
                }
                mapped.owned()
            }
        };
        let ret = if f.throws {
            format!(" -> Result<{ret}, Exception>")
        } else if ret == "()" {
            String::new()
        } else {
            format!(" -> {ret}")
        };
        Ok(format!("pub fn {name}({}){ret}", params.join(", ")))
    }

    /// `src/thrown.rs`: the `Exception` enum.
    fn thrown(&self) -> String {
        let mut code = String::from(
            "//! Everything a converted function can throw: one variant per error\n//! class of the program, and `Error` for runtime errors.\n\n",
        );
        let mut variants: Vec<(String, String)> = Vec::new();
        for (module, name) in &self.types.error_classes {
            let variant = names::unique(name.clone(), |n| {
                n == "Error" || variants.iter().any(|(v, _)| v == n)
            });
            variants.push((variant, format!("crate::{module}::{name}")));
        }
        code.push_str("#[derive(Debug, Clone)]\npub enum Exception {\n");
        for (variant, path) in &variants {
            let _ = writeln!(code, "    {variant}({path}),");
        }
        code.push_str("    /// A runtime error (`Error`, `TypeError`, a failed system call).\n    Error(crate::js::JsError),\n}\n\n");
        code.push_str("impl Exception {\n    /// `err.message`.\n    pub fn message(&self) -> String {\n        match self {\n");
        for (variant, _) in &variants {
            let _ = writeln!(
                code,
                "            Exception::{variant}(e) => e.message.clone(),"
            );
        }
        code.push_str(
            "            Exception::Error(e) => e.message.clone(),\n        }\n    }\n\n",
        );
        code.push_str(
            "    /// `err.name`.\n    pub fn name(&self) -> String {\n        match self {\n",
        );
        for (variant, _) in &variants {
            let _ = writeln!(
                code,
                "            Exception::{variant}(e) => e.name.clone(),"
            );
        }
        code.push_str(
            "            Exception::Error(e) => e.name.clone(),\n        }\n    }\n}\n\n",
        );
        for (variant, path) in &variants {
            let _ = writeln!(
                code,
                "impl From<{path}> for Exception {{\n    fn from(e: {path}) -> Exception {{\n        Exception::{variant}(e)\n    }}\n}}\n"
            );
        }
        code.push_str("impl From<crate::js::JsError> for Exception {\n    fn from(e: crate::js::JsError) -> Exception {\n        Exception::Error(e)\n    }\n}\n\n");
        code.push_str("impl From<std::io::Error> for Exception {\n    fn from(e: std::io::Error) -> Exception {\n        Exception::Error(crate::js::JsError::new(\"Error\", &e.to_string()))\n    }\n}\n\n");
        code.push_str("impl std::fmt::Display for Exception {\n    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {\n        write!(f, \"{}: {}\", self.name(), self.message())\n    }\n}\n");
        code
    }
}

/// Whether `ty` is a project class (not an error class), maybe with
/// `null`/`undefined`.
fn returns_class(program: &Program, ty: &Type) -> bool {
    let is_class = |t: &Type| match t {
        Type::Named { name, file, .. } => {
            matches!(program.item(file, name), Some(Item::Class(c)) if c.error_chain.is_empty())
        }
        _ => false,
    };
    match ty {
        Type::Union { types } => {
            let rest: Vec<&Type> = types
                .iter()
                .filter(|t| !matches!(t, Type::Null | Type::Undefined))
                .collect();
            rest.len() == 1 && is_class(rest[0])
        }
        other => is_class(other),
    }
}

/// `-> T` becomes `-> &mut T` (also inside `Option`).
fn mutable_return(sig: &str) -> String {
    let Some(at) = sig.rfind(" -> ") else {
        return sig.to_string();
    };
    let (head, ret) = sig.split_at(at + 4);
    let simple = |t: &str| {
        t.chars().next().is_some_and(char::is_uppercase)
            && t.chars().all(|c| c.is_alphanumeric() || c == '_')
            && !matches!(t, "String" | "Self")
    };
    let wrapped = if simple(ret) {
        format!("&mut {ret}")
    } else if let Some(inner) = ret
        .strip_prefix("Option<")
        .and_then(|r| r.strip_suffix('>'))
        && simple(inner)
    {
        format!("Option<&mut {inner}>")
    } else {
        return sig.to_string();
    };
    format!("{head}{wrapped}")
}

/// A field initializer the rules can write, or `None`.
fn rule_initializer(ty: &RTy, init: Option<&str>) -> Option<String> {
    let init = init.map(str::trim);
    match (ty, init) {
        (RTy::Option(..), None | Some("null" | "undefined")) => Some("None".into()),
        (RTy::Vec(_), Some("[]")) => Some("Vec::new()".into()),
        (RTy::Map(..), Some(i)) if i.starts_with("new Map") && i.ends_with("()") => {
            Some("IndexMap::new()".into())
        }
        (RTy::Set(_), Some(i)) if i.starts_with("new Set") && i.ends_with("()") => {
            Some("IndexSet::new()".into())
        }
        (RTy::F64, Some("Infinity" | "Number.POSITIVE_INFINITY")) => Some("f64::INFINITY".into()),
        (RTy::F64, Some("-Infinity" | "Number.NEGATIVE_INFINITY")) => {
            Some("f64::NEG_INFINITY".into())
        }
        (RTy::F64, Some("NaN" | "Number.NaN")) => Some("f64::NAN".into()),
        // Rust's parser also reads "inf" and "nan", which `{:?}` prints back
        // as names that do not exist; only finite numbers are literals.
        (RTy::F64, Some(i)) => i
            .replace('_', "")
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite())
            .map(|v| format!("{v:?}")),
        (RTy::Bool, Some(i @ ("true" | "false"))) => Some(i.to_string()),
        (RTy::Str, Some(i)) => {
            let inner = i
                .strip_prefix('"')
                .and_then(|s| s.strip_suffix('"'))
                .or_else(|| i.strip_prefix('\'').and_then(|s| s.strip_suffix('\'')))?;
            if inner.contains('\\') || inner.contains('"') || inner.contains('\'') {
                return None;
            }
            Some(if inner.is_empty() {
                "String::new()".into()
            } else {
                format!("{inner:?}.to_string()")
            })
        }
        _ => None,
    }
}

impl Skeleton {
    /// Whether `owner` in `module` is a generic class (its methods go in
    /// an `impl<T: ...> Owner<T>` block).
    pub fn generic_owner(&self, module: &str, owner: &str) -> bool {
        self.impl_generics
            .contains_key(&(module.to_string(), owner.to_string()))
    }

    /// `impl Owner`, or for a generic class `impl<T: Clone + PartialEq +
    /// std::fmt::Debug> Owner<T>`: the bounds its derived traits use, so
    /// methods can clone and compare values of `T`.
    fn impl_head(&self, module: &str, owner: &str) -> String {
        match self
            .impl_generics
            .get(&(module.to_string(), owner.to_string()))
        {
            Some(params) => format!(
                "impl<{}> {owner}<{}>",
                params
                    .iter()
                    .map(|p| format!("{p}: Clone + PartialEq + std::fmt::Debug"))
                    .collect::<Vec<_>>()
                    .join(", "),
                params.join(", ")
            ),
            None => format!("impl {owner}"),
        }
    }

    pub fn slot(&self, id: &str) -> Option<&Slot> {
        self.slots.iter().find(|s| s.id == id)
    }

    /// Slots of a module in declaration order.
    pub fn module_slots(&self, module: &str) -> Vec<&Slot> {
        self.slots.iter().filter(|s| s.module == module).collect()
    }

    /// `Cargo.toml`.
    pub fn cargo_toml(&self) -> String {
        format!(
            "[package]\nname = \"{}\"\nversion = \"0.1.0\"\nedition = \"2021\"\npublish = false\n\n[dependencies]\n{CARGO_DEPENDENCIES}",
            self.package
        )
    }

    /// `src/main.rs`: the modules and `main`, which runs the modules'
    /// top-level statements in import order and exits with
    /// `process.exitCode`.
    pub fn main_rs(&self) -> String {
        let mut code = String::from(
            "//! Converted from TypeScript by rustport.\n\n#![forbid(unsafe_code)]\n#![allow(\n    dead_code,\n    unused_imports,\n    unused_variables,\n    unused_mut,\n    unreachable_code,\n    non_snake_case,\n    clippy::all\n)]\n\nmod js;\nmod thrown;\n",
        );
        let mut names: Vec<&str> = self.modules.iter().map(|m| m.name.as_str()).collect();
        names.sort();
        for name in names {
            let _ = writeln!(code, "mod {name};");
        }
        code.push_str("\nfn main() {\n");
        for module in self.modules.iter().filter(|m| m.has_init) {
            let _ = writeln!(code, "    {}::module_init();", module.name);
        }
        code.push_str("    js::exit(js::exit_code());\n}\n");
        code
    }

    /// The skeleton alone, for `--skeleton-only` and the check after a
    /// build error in code the model did not write: every slot `todo!()`,
    /// and a placeholder `pub fn name() { todo!() }` for each free function
    /// or constant whose signature the model decides (a generic function),
    /// so that another module's `use crate::a::{name}` resolves. Prompts
    /// never show this rendering.
    pub fn render_alone(&self) -> Rendered {
        let mut filled = Filled::default();
        for slot in &self.slots {
            if slot.owner.is_none() && slot.signature.is_none() && slot.rule_body.is_none() {
                filled.functions.insert(
                    slot.id.clone(),
                    format!(
                        "/// Placeholder: the model writes this function and its signature.\npub fn {}() {{\n    todo!()\n}}",
                        slot.name
                    ),
                );
            }
        }
        self.render(&filled)
    }

    /// Every file of the crate with the filled functions in place (slots
    /// not filled keep `todo!()`; model-written signatures not filled yet
    /// are left out).
    pub fn render(&self, filled: &Filled) -> Rendered {
        let mut files = BTreeMap::new();
        let mut placed = Vec::new();
        files.insert("Cargo.toml".to_string(), self.cargo_toml());
        files.insert("src/main.rs".to_string(), self.main_rs());
        files.insert("src/js.rs".to_string(), RUNTIME_JS.to_string());
        files.insert("src/thrown.rs".to_string(), self.thrown.clone());
        for module in &self.modules {
            let file = format!("src/{}.rs", module.name);
            let mut text = module.header.clone();
            if !text.ends_with('\n') {
                text.push('\n');
            }
            if let Some(uses) = filled.uses.get(&module.name) {
                for line in uses {
                    text.push_str(line);
                    text.push('\n');
                    let at = text.lines().count();
                    // The model's `use` lines are placed too: an error in
                    // one removes that line.
                    placed.push(Placed {
                        id: format!("{}::{USE_ID}", module.name),
                        file: file.clone(),
                        first_line: at,
                        last_line: at,
                    });
                }
            }
            let mut line = text.lines().count() + 1;
            let mut push =
                |text: &mut String, line: &mut usize, id: &str, code: &str, indent: &str| {
                    text.push('\n');
                    *line += 1;
                    let first = *line;
                    for l in code.lines() {
                        if l.is_empty() {
                            text.push('\n');
                        } else {
                            text.push_str(indent);
                            text.push_str(l);
                            text.push('\n');
                        }
                        *line += 1;
                    }
                    placed.push(Placed {
                        id: id.to_string(),
                        file: file.clone(),
                        first_line: first,
                        last_line: *line - 1,
                    });
                };
            let slots = self.module_slots(&module.name);
            for slot in slots.iter().filter(|s| s.owner.is_none()) {
                if let Some(mut code) = filled
                    .functions
                    .get(&slot.id)
                    .cloned()
                    .or_else(|| slot.stub())
                {
                    // Placed with the function: an error in the
                    // thread-local comes from the return type the model
                    // chose, which a fix of the function can change.
                    if let Some(state) = slot.state_after(&code) {
                        code.push_str("\n\n");
                        code.push_str(&state);
                    }
                    push(&mut text, &mut line, &slot.id, &code, "");
                }
            }
            if let Some(items) = filled.items.get(&module.name) {
                for (key, code) in items {
                    push(
                        &mut text,
                        &mut line,
                        &format!("{}::{key}", module.name),
                        code,
                        "",
                    );
                }
            }
            let mut owners: Vec<String> = Vec::new();
            for slot in &slots {
                if let Some(owner) = &slot.owner
                    && !owners.contains(owner)
                {
                    owners.push(owner.clone());
                }
            }
            for (m, owner) in filled.methods.keys() {
                if *m == module.name && !owners.contains(owner) {
                    owners.push(owner.clone());
                }
            }
            for owner in owners {
                let head = self.impl_head(&module.name, &owner);
                text.push_str(&format!("\n{head} {{\n"));
                line += 2;
                for slot in slots.iter().filter(|s| s.owner.as_ref() == Some(&owner)) {
                    if let Some(code) = filled
                        .functions
                        .get(&slot.id)
                        .cloned()
                        .or_else(|| slot.stub())
                    {
                        push(&mut text, &mut line, &slot.id, &code, "    ");
                    }
                }
                if let Some(methods) = filled.methods.get(&(module.name.clone(), owner.clone())) {
                    for (name, code) in methods {
                        push(
                            &mut text,
                            &mut line,
                            &format!("{}::{owner}::{name}", module.name),
                            code,
                            "    ",
                        );
                    }
                }
                text.push_str("}\n");
                line += 1;
            }
            files.insert(file, text);
        }
        Rendered { files, placed }
    }

    /// The whole crate as one text for prompts: every module's types and
    /// constants, and each function's signature (bodies elided).
    pub fn outline(&self, filled: &Filled) -> String {
        let mut out = String::new();
        for module in &self.modules {
            let _ = writeln!(
                out,
                "// ===== src/{}.rs (from {}) =====",
                module.name, module.ts_file
            );
            out.push_str(&module.header);
            for slot in self.module_slots(&module.name) {
                let sig = slot.signature.clone().or_else(|| {
                    filled
                        .functions
                        .get(&slot.id)
                        .and_then(|code| signature_of(code))
                });
                let place = match &slot.owner {
                    Some(owner) => format!("{} {{ ", self.impl_head(&module.name, owner)),
                    None => String::new(),
                };
                let close = if slot.owner.is_some() { " }" } else { "" };
                match sig {
                    Some(sig) => {
                        let _ = writeln!(out, "{place}{sig} {{ ... }}{close}");
                    }
                    None => {
                        let _ = writeln!(
                            out,
                            "{place}/* {} (TypeScript `{}`): signature not written yet */{close}",
                            slot.name, slot.ts_name
                        );
                    }
                }
                if slot.kind == SlotKind::SharedConstant && slot.signature.is_none() {
                    match filled
                        .functions
                        .get(&slot.id)
                        .and_then(|code| slot.state_after(code))
                    {
                        Some(state) => {
                            let _ = writeln!(out, "{state}");
                        }
                        None => {
                            let _ = writeln!(
                                out,
                                "/* thread_local {}: std::cell::RefCell<the return type of {}()>, declared once {}() is written */",
                                shared_state_name(&slot.ts_name),
                                slot.name,
                                slot.name
                            );
                        }
                    }
                }
            }
            if let Some(uses) = filled.uses.get(&module.name) {
                for line in uses {
                    let _ = writeln!(out, "{line}");
                }
            }
            if let Some(items) = filled.items.get(&module.name) {
                for (key, code) in items {
                    match signature_of(code) {
                        Some(sig) => {
                            let _ = writeln!(out, "{sig} {{ ... }}");
                        }
                        None if key.starts_with("impl ") => {
                            let _ = writeln!(out, "{key} {{ ... }}");
                        }
                        None => {
                            let _ = writeln!(out, "{code}");
                        }
                    }
                }
            }
            for ((m, owner), methods) in &filled.methods {
                if *m != module.name {
                    continue;
                }
                for (_, code) in methods {
                    if let Some(sig) = signature_of(code) {
                        let _ = writeln!(out, "impl {owner} {{ {sig} {{ ... }} }}");
                    }
                }
            }
            out.push('\n');
        }
        out
    }
}

/// The text of a function before its body, `pub fn a(x: f64) -> f64`, as
/// written (attributes and doc comments left out).
pub fn signature_of(code: &str) -> Option<String> {
    let file: syn::File = syn::parse_str(code).ok()?;
    let syn::Item::Fn(f) = file.items.first()? else {
        return None;
    };
    let start = match &f.vis {
        syn::Visibility::Inherited => f.sig.span_start(),
        vis => syn::spanned::Spanned::span(vis).start(),
    };
    let end = f.block.brace_token.span.open().start();
    let text = slice_lines(code, start, end)?;
    Some(text.split_whitespace().collect::<Vec<_>>().join(" "))
}

/// Token text (`proc_macro2`'s `to_string`) with the spaces Rust code does
/// not write removed, for messages: `& mut self` becomes `&mut self`.
pub fn squash(tokens: &str) -> String {
    let mut out = tokens.trim().to_string();
    for (from, to) in [
        (" :: ", "::"),
        (":: ", "::"),
        (" ::", "::"),
        ("& ", "&"),
        (" ,", ","),
        ("( ", "("),
        (" )", ")"),
        (" <", "<"),
        ("< ", "<"),
        (" >", ">"),
        (" :", ":"),
        ("[ ", "["),
        (" ]", "]"),
        ("' ", "'"),
        ("? ", "?"),
    ] {
        while out.contains(from) {
            out = out.replace(from, to);
        }
    }
    // `name (` and `Fn (` lose the space; `-> (A, B)` keeps it.
    let mut tidy = String::with_capacity(out.len());
    let chars: Vec<char> = out.chars().collect();
    for (i, &c) in chars.iter().enumerate() {
        if c == ' '
            && chars.get(i + 1) == Some(&'(')
            && i > 0
            && (chars[i - 1].is_alphanumeric() || chars[i - 1] == '_' || chars[i - 1] == '>')
            && !(chars[i - 1] == '>' && i > 1 && chars[i - 2] == '-')
        {
            continue;
        }
        tidy.push(c);
    }
    tidy
}

trait SpanStart {
    fn span_start(&self) -> proc_macro2::LineColumn;
}

impl SpanStart for syn::Signature {
    fn span_start(&self) -> proc_macro2::LineColumn {
        match (&self.constness, &self.unsafety) {
            (Some(c), _) => c.span.start(),
            (None, Some(u)) => u.span.start(),
            _ => self.fn_token.span.start(),
        }
    }
}

/// Byte offset of a span position (1-based line, 0-based column in
/// characters) in `text`.
pub fn offset(text: &str, at: proc_macro2::LineColumn) -> Option<usize> {
    let mut line_start = 0;
    for _ in 1..at.line {
        line_start += text[line_start..].find('\n')? + 1;
    }
    let line = &text[line_start..];
    let column = line
        .char_indices()
        .nth(at.column)
        .map_or(line.len(), |(i, _)| i);
    Some(line_start + column)
}

/// The text between two span positions.
pub fn slice_lines(
    text: &str,
    from: proc_macro2::LineColumn,
    to: proc_macro2::LineColumn,
) -> Option<&str> {
    let (a, b) = (offset(text, from)?, offset(text, to)?);
    text.get(a..b)
}

#[cfg(test)]
mod tests;

/// Compiled only in rustport's own tests, to test the runtime's behavior.
#[cfg(test)]
#[path = "runtime_js.rs"]
mod runtime_js_tests;

/// The Python runtime, compiled the same way, and its tests against the
/// output CPython recorded (`runtime_py/expected.rs`).
#[cfg(test)]
#[path = "runtime_py/mod.rs"]
mod runtime_py_tests;

#[cfg(test)]
#[path = "runtime_py/tests.rs"]
mod runtime_py_cpython;
