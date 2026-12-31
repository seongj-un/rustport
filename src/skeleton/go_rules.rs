//! The skeleton rules for Go (stage 4 decision 4, `docs/convert-go.md`).
//!
//! - One Rust module per Go package (the files of a package share their
//!   names), named after the package folder (`internal/stock` is `stock`;
//!   the root `package main` is `main_go`). Model code names other
//!   packages as Go does (`stock::new_ledger()`); the rules' signatures
//!   use full paths (`crate::stock::Item`).
//! - `int` is `i64`, `byte` `u8`, `rune` `i32`, `float64` `f64`, `string`
//!   `String`, `[]T` `Vec<T>`, `[N]T` `[T; N]`, `map[K]V` `HashMap<K, V>`,
//!   `error` `go::Error`.
//! - Parameters: a string the function does not keep is `&str`; a slice
//!   or map is `&[T]` / `&HashMap` when the function only reads it, `&mut`
//!   when it changes elements, and by value when it appends to, returns,
//!   stores or rebinds it (the frontend's `owned`); a struct is `&T`
//!   unless the function changes or keeps it; a pointer `*T` is `&mut T`
//!   when the function changes the value, else `&T`, and the model's when
//!   the body compares it with nil. Parameters are `mut`, as Go's are.
//! - `(T, error)` returns `Result<T, go::Error>`, `error` alone
//!   `Result<(), go::Error>` (`Unwrap() error` gives `Option<go::Error>`);
//!   a pointer return is the owned value when the function makes it on
//!   the spot (`return &T{...}`), else the model's.
//! - A struct whose fields the rules can type is declared; value
//!   receivers are `&self`, pointer receivers `&mut self`, except
//!   `Error`, `String`, `Unwrap` and `Is`, which implement the runtime's
//!   traits and take `&self`. A defined type (`type Op int`) is a newtype
//!   `Op(pub i64)`. The rules write `go::Value` (how `fmt` prints it,
//!   through `String()` or `Error()` with a value receiver) and, for a
//!   type with `Error() string`, `go::errors::ErrorValue`.
//! - A project interface is a trait; the types whose methods match it by
//!   name and types implement it in an `impl Trait for T` block of their
//!   own. A trait method takes `&mut self` when an implementing type has
//!   it with a pointer receiver, else `&self`. Its values are
//!   `Box<dyn Trait>`; a parameter is `&dyn Trait` (`&mut dyn` when a
//!   method of it takes `&mut self`), and the value itself when the
//!   function keeps it.
//! - An interface whose values a package variable may hold (issue #104,
//!   the frontend's `shared`): `var registry = map[string]Handler{..}`. A
//!   copy of a Go interface value is the same value, so its values are
//!   `Rc<dyn Trait>`, and every method of the trait takes `&self`. The
//!   model writes the methods in `impl T`, `&mut self` only when the
//!   method writes what its receiver shares, and the rules implement the
//!   trait: for `T` when all its methods have value receivers, and for
//!   `go::Ptr<T>`, what Go stores for `&T{..}`, which borrows the value for
//!   the length of the call. A method that may have one of the same value
//!   called while it runs takes the pointer instead (`this: &go::Ptr<T>`)
//!   and borrows it for each use. The variable's cell keeps one `Rc` of
//!   the whole value. An interface the rules cannot write is an enum the
//!   model writes, named in the cell all the same.
//! - A function that gives back a pointer it put somewhere else too (issue
//!   #245, the frontend's `returns_kept`) returns a `go::Ptr<T>`, not a
//!   `T`; `T`, the interfaces in it and the ones it implements are held as
//!   if a package variable were a `*T`. A method of such a type that puts
//!   its receiver somewhere (`keeps_receiver`) takes the pointer itself.
//! - A constant with a literal value is written by the rules; `var ErrX =
//!   errors.New("...")` is a function returning the runtime's sentinel,
//!   the same value every time, so `errors.Is` finds it; any other
//!   package variable is the model's.
//! - `func main` is `pub fn main()`; `src/main.rs` runs every package's
//!   `init` functions (imported packages first, all of a file's in order),
//!   then `main`, then exits with 0.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use super::types::RESERVED_TYPE_NAMES;
use super::{
    GoEntry, RESERVED_MODULES, RustModule, Skeleton, Slot, SlotKind, names, shared_state_name,
};
use crate::ir::{self, Item, Method, Param, Program, Type};
use crate::text::escape_controls;

/// Methods that implement the runtime's traits (`fmt`'s printing,
/// `errors`) take `&self` whatever their receiver.
const SHARED_RECEIVER: &[&str] = &["Error", "String", "Unwrap", "Is"];

#[derive(Debug, Clone, PartialEq)]
enum Kind {
    Struct,
    /// A defined type (`type Op int`): a newtype over the Rust type.
    Defined(String),
    /// `type A = B`.
    Alias(String),
    /// A trait; whether one of its methods takes `&mut self`.
    Trait(bool),
    /// The model writes it.
    Model(String),
}

#[derive(Debug, Clone)]
struct TypeInfo {
    /// The package folder.
    pkg: String,
    rust: String,
    /// `stock.Item`, as `%T` writes it.
    go_name: String,
    kind: Kind,
    copy: bool,
    default: bool,
    printable: bool,
    /// Has a trait object field (no derives).
    dynamic: bool,
    /// Its trait objects are all shared handles: it derives `Clone`.
    clone: bool,
    /// An interface whose values a package variable may hold (issue
    /// #104).
    shared: bool,
}

struct Pkg {
    module: String,
    name: String,
    path: String,
}

type Key = (String, String);

struct Gen<'p> {
    program: &'p Program,
    /// Package folder to its package.
    pkgs: BTreeMap<String, Pkg>,
    /// Source file to package folder.
    file_pkg: BTreeMap<String, String>,
    /// (declaring file, Go name) of every project type.
    types: BTreeMap<Key, TypeInfo>,
    /// The declarations of [`Gen::types`].
    items: BTreeMap<Key, &'p Item>,
    /// The types whose values hold a value of a shared interface.
    holders: BTreeSet<Key>,
    /// (package folder, Go name) to the Rust name of functions and
    /// package-level constants and variables.
    values: BTreeMap<Key, String>,
    /// The Rust names of the methods of a type the model writes, which are
    /// free functions, in the order of its methods.
    model_methods: BTreeMap<Key, Vec<String>>,
    /// Type to the interfaces it implements.
    impls: BTreeMap<Key, Vec<Key>>,
    /// The types that implement a shared interface.
    in_shared: BTreeSet<Key>,
    /// The types a function gives back a pointer to while something else
    /// holds it too (`returns_kept` of the IR, issue #245).
    kept: BTreeSet<Key>,
    /// The types whose methods' receivers follow what the method does
    /// (`by_effect` of the IR): the ones of `in_shared`, and the ones that
    /// hold a shared interface's values and are a package variable
    /// themselves (`var commands = &Registry{..}`), in `kept`, or in a
    /// value of one of all these (`app.commands`), also of one the model
    /// writes (`help.reg`).
    by_effect: BTreeSet<Key>,
    /// The types whose values are behind a `go::Ptr` that others may have
    /// too: the ones of `in_shared` and `kept`, and the ones a package
    /// variable is a pointer to ([`Gen::find_registries`]).
    pointed: BTreeSet<Key>,
    /// The types of [`Gen::by_effect`] whose methods may be called again
    /// while one runs that reads or writes the value
    /// ([`Gen::lends_itself`]), which are behind a pointer wherever they
    /// are. The frontend stops the others that need it (`inplace.go`).
    lent: BTreeSet<Key>,
    /// The types that implement more than [`MAX_SHARED`] shared
    /// interfaces, whose trait blocks are not written.
    crowded: BTreeSet<Key>,
    /// Trait to the methods that take `&mut self` in it.
    trait_mut: BTreeMap<Key, BTreeSet<String>>,
    /// The types the model writes that implement a shared interface, by
    /// the interface.
    model_impls: BTreeMap<Key, Vec<String>>,
    /// The types the model writes that a cell may name: the shared
    /// interfaces the rules cannot write, and the structs and defined
    /// types only those keep the rules from writing ([`Gen::name_models`]).
    named: BTreeSet<Key>,
    notes: Vec<String>,
}

/// What a Go construct outside v1 is called when a package variable's
/// initial value calls a function but the rules cannot write its type
/// (an interface, a function value): Go computes it before `main`, which
/// a lazily computed value the model writes would not, so a side effect
/// like a flag registration would silently move (issue #55, unknown
/// stops).
pub const UNCOMPUTED_PACKAGE_VARIABLE: &str =
    "package variable computed before main whose type the rules cannot write";

/// The package variables of [`UNCOMPUTED_PACKAGE_VARIABLE`], as entries
/// the frontend adds to the program's `unsupported` list. Decided with the
/// same type mapping as the cells `generate` writes.
/// A type that implements more shared interfaces than [`MAX_SHARED`] is
/// one too.
pub(super) fn uncomputed_package_variables(program: &Program) -> Vec<ir::Unsupported> {
    let mut g = Gen::new(program);
    g.declare_types();
    g.find_holders();
    g.name_models();
    g.match_interfaces();
    g.name_values();
    let entry = |snippet: &ir::Snippet, module: &ir::Module, construct: String| {
        let first = snippet.source.lines().next().unwrap_or("").trim();
        ir::Unsupported {
            file: snippet.file.clone().unwrap_or_else(|| module.file.clone()),
            line: snippet.span.line,
            column: snippet.span.column,
            construct,
            excerpt: first.chars().take(120).collect(),
        }
    };
    let mut found = Vec::new();
    for dir in g.package_order() {
        for module in g.files_of(&dir) {
            for item in &module.items {
                let stop = match item {
                    Item::Const(c) if c.before_main() => g.cell_ty(c, &dir).err().map(|why| {
                        let why = format!("{UNCOMPUTED_PACKAGE_VARIABLE} ({}: {why})", c.name);
                        (&c.snippet, why)
                    }),
                    Item::Class(_) | Item::TypeAlias(_) => {
                        let key = (module.file.clone(), item.name().to_string());
                        let snippet = match item {
                            Item::Class(c) => &c.snippet,
                            Item::TypeAlias(t) => &t.snippet,
                            _ => continue,
                        };
                        g.crowded
                            .contains(&key)
                            .then(|| (snippet, CROWDED_TYPE.to_string()))
                    }
                    _ => None,
                };
                if let Some((snippet, construct)) = stop {
                    found.push(entry(snippet, module, construct));
                }
            }
        }
    }
    found
}

/// The most shared interfaces the rules implement for one type: each takes
/// a block of its own, and no program that is not generated has a type
/// with more.
const MAX_SHARED: usize = 32;

/// What such a type is called in the `unsupported` list.
const CROWDED_TYPE: &str =
    "type that implements more than 32 interfaces whose values package variables hold";

pub(super) fn generate(program: &Program, package: &str) -> Skeleton {
    let mut g = Gen::new(program);
    g.declare_types();
    g.find_holders();
    g.name_models();
    g.match_interfaces();
    g.name_values();
    let order = g.package_order();
    let mut modules = Vec::new();
    let mut slots = Vec::new();
    for dir in &order {
        let (module, module_slots) = g.package(dir);
        modules.push(module);
        slots.extend(module_slots);
    }
    for u in &program.unsupported {
        g.notes.push(format!(
            "{}:{}: 지원하지 않는 구문({}): {}",
            u.file, u.line, u.construct, u.excerpt
        ));
    }
    let mut inits = Vec::new();
    for dir in &order {
        // Package variables Go computes before `main` (every one with an
        // initial value that is not plain: issue #64), in Go's
        // initialization order, before the package's `init` functions; the
        // rules wrote them as cells or, changed by the code, as states
        // (`constant_slot`).
        let mut vars: Vec<(u32, String)> = Vec::new();
        for module in g.files_of(dir) {
            for item in &module.items {
                if let Item::Const(c) = item
                    && c.before_main()
                    && let Some(order) = c.init_order
                {
                    // One the rules cannot type is outside v1 (the
                    // frontend listed it: `uncomputed_package_variables`).
                    let rust = &g.values[&(dir.clone(), c.name.clone())];
                    let module = &g.pkgs[dir].module;
                    if g.cell_ty(c, dir).is_ok() {
                        vars.push((
                            order,
                            if c.mutated {
                                format!("{module}::{}.with(|_| ())", shared_state_name(&c.name))
                            } else {
                                format!("{module}::{rust}()")
                            },
                        ));
                    }
                }
            }
        }
        vars.sort();
        inits.extend(vars.into_iter().map(|(_, path)| path));
        for module in g.files_of(dir) {
            for item in &module.items {
                if let Item::Function(f) = item
                    && let Some(key) = init_key(&module.file, &f.name)
                {
                    let rust = &g.values[&(dir.clone(), key)];
                    inits.push(format!("{}::{rust}()", g.pkgs[dir].module));
                }
            }
        }
    }
    let entry = program.entry.as_ref().and_then(|file| {
        let dir = g.file_pkg.get(file)?;
        let has_main = g.files_of(dir).iter().any(|m| {
            m.items
                .iter()
                .any(|i| matches!(i, Item::Function(f) if f.name == "main"))
        });
        has_main.then(|| g.pkgs[dir].module.clone())
    });
    if entry.is_none() {
        g.notes.push(
            "package main의 main 함수가 없습니다: src/main.rs는 아무것도 하지 않고 끝납니다".into(),
        );
    }
    let includes = package_files(&g, &order);
    let model_types = g
        .named
        .iter()
        .map(|key| {
            let info = &g.types[key];
            (g.pkgs[&info.pkg].module.clone(), info.rust.clone())
        })
        .collect();
    Skeleton {
        package: package.to_string(),
        modules,
        slots,
        notes: super::one_line_each(g.notes),
        thrown: String::new(),
        impl_generics: BTreeMap::new(),
        python: None,
        script: None,
        c: None,
        go: Some(GoEntry {
            module: entry,
            inits,
            scans: !program.library_calls.is_empty(),
        }),
        java: None,
        references: BTreeMap::new(),
        includes,
        mode_caps: super::mode_caps(program),
        mode_caps_widened: Vec::new(),
        json_reads: Default::default(),
        model_types,
        classes: BTreeMap::new(),
        above: Default::default(),
        recursion_limit: String::new(),
    }
}

/// Go: the files of each package after its first (a module's `ts_file`),
/// by Rust module, so that a prompt about the package shows all of them.
fn package_files(g: &Gen<'_>, order: &[String]) -> BTreeMap<String, Vec<String>> {
    let mut out = BTreeMap::new();
    for dir in order {
        let rest: Vec<String> = g
            .files_of(dir)
            .iter()
            .skip(1)
            .map(|m| m.file.clone())
            .collect();
        if !rest.is_empty() {
            out.insert(g.pkgs[dir].module.clone(), rest);
        }
    }
    out
}

/// The project types a value of `ty` holds values of, by themselves or in
/// slices, arrays, maps, pointers and structs without a name.
fn named_in(ty: &Type) -> Vec<Key> {
    let mut found = Vec::new();
    let mut todo = vec![ty];
    while let Some(ty) = todo.pop() {
        match ty {
            Type::GoSlice { element } | Type::GoArray { element, .. } => todo.push(element),
            Type::GoMap { key, value } => todo.extend([&**key, &**value]),
            Type::GoPointer { target } => todo.push(target),
            Type::Object { fields } => todo.extend(fields.iter().map(|f| &f.ty)),
            Type::Named { name, file, .. } => found.push((file.clone(), name.clone())),
            _ => {}
        }
    }
    found
}

/// The name in [`Gen::values`] of an `init` function: each file may have
/// several, which the frontend calls `init`, `init#2`, `init#3`.
fn init_key(file: &str, name: &str) -> Option<String> {
    let nth = name.strip_prefix("init")?;
    (nth.is_empty() || nth.starts_with('#')).then(|| format!("init@{file}{nth}"))
}

/// The names of the cell of the package variable `rust` and of the function
/// that gives its initial value, `r#as` as `as`.
fn cell_names(rust: &str) -> (String, String) {
    let name = names::bare(rust);
    (
        format!("{}_CELL", name.to_uppercase()),
        format!("init_value_of_{name}"),
    )
}

/// `int` is `i64`, `uint8` `u8`, `rune` `i32` (linux/amd64 widths).
fn int_name(bits: u8, signed: bool) -> String {
    format!("{}{bits}", if signed { "i" } else { "u" })
}

/// The runtime's type for a standard library type.
fn runtime_ty(name: &str) -> Option<&'static str> {
    Some(match name {
        "os.FileMode" | "io/fs.FileMode" => "go::os::FileMode",
        "os.File" => "go::os::File",
        "strings.Builder" => "go::strings::Builder",
        "strings.Reader" => "go::strings::Reader",
        _ => return None,
    })
}

impl<'p> Gen<'p> {
    fn new(program: &'p Program) -> Gen<'p> {
        let mut pkgs = BTreeMap::new();
        let mut file_pkg = BTreeMap::new();
        let mut used = BTreeSet::new();
        for module in &program.modules {
            let Some(p) = &module.package else { continue };
            file_pkg.insert(module.file.clone(), p.dir.clone());
            if pkgs.contains_key(&p.dir) {
                continue;
            }
            let base = if p.dir == "." {
                p.name.clone()
            } else {
                p.dir.rsplit('/').next().unwrap_or(&p.dir).to_string()
            };
            let mut name = names::module(&base);
            if RESERVED_MODULES.contains(&name.as_str())
                || crate::crate_check::CoreRuntime::Go.reserves(&name)
                || !names::is_plain_ident(&name)
            {
                name = format!("{name}_go");
            }
            let name = names::unique(name, |n| used.contains(n));
            used.insert(name.clone());
            pkgs.insert(
                p.dir.clone(),
                Pkg {
                    module: name,
                    name: p.name.clone(),
                    path: p.path.clone(),
                },
            );
        }
        Gen {
            program,
            pkgs,
            file_pkg,
            types: BTreeMap::new(),
            items: BTreeMap::new(),
            holders: BTreeSet::new(),
            values: BTreeMap::new(),
            model_methods: BTreeMap::new(),
            impls: BTreeMap::new(),
            in_shared: BTreeSet::new(),
            kept: BTreeSet::new(),
            by_effect: BTreeSet::new(),
            pointed: BTreeSet::new(),
            lent: BTreeSet::new(),
            crowded: BTreeSet::new(),
            trait_mut: BTreeMap::new(),
            model_impls: BTreeMap::new(),
            named: BTreeSet::new(),
            notes: Vec::new(),
        }
    }

    fn files_of(&self, dir: &str) -> Vec<&'p ir::Module> {
        self.program
            .modules
            .iter()
            .filter(|m| self.file_pkg.get(&m.file).map(String::as_str) == Some(dir))
            .collect()
    }

    /// The package folders in Go's package initialization order (issue
    /// #60): the frontend's `init_rank`, which follows the standard
    /// packages and what has something to initialize as Go 1.27.5 does.
    /// IR without ranks gets the spec's rule over the project's own
    /// packages: of those sorted by import path, each step takes the
    /// first one not yet taken whose imports all are.
    fn package_order(&self) -> Vec<String> {
        let package = |dir: &str| {
            self.files_of(dir)
                .into_iter()
                .find_map(|m| m.package.as_ref())
        };
        let mut dirs: Vec<String> = self.pkgs.keys().cloned().collect();
        if dirs
            .iter()
            .all(|d| package(d).and_then(|p| p.init_rank).is_some())
        {
            dirs.sort_by_key(|d| package(d).and_then(|p| p.init_rank));
            return dirs;
        }
        dirs.sort_by_key(|d| package(d).map(|p| p.path.clone()).unwrap_or_default());
        let imports = |dir: &str| -> BTreeSet<String> {
            self.files_of(dir)
                .iter()
                .flat_map(|m| m.imports.iter())
                .filter_map(|i| i.file.clone())
                .filter(|dep| dep != dir && self.pkgs.contains_key(dep))
                .collect()
        };
        let mut done: Vec<String> = Vec::new();
        while done.len() < dirs.len() {
            let next = dirs
                .iter()
                .find(|d| !done.contains(d) && imports(d).iter().all(|dep| done.contains(dep)));
            match next {
                Some(d) => done.push(d.clone()),
                // An import cycle, which Go refuses: the rest as sorted.
                None => {
                    let rest: Vec<String> =
                        dirs.iter().filter(|d| !done.contains(d)).cloned().collect();
                    done.extend(rest);
                }
            }
        }
        done
    }

    /// A project type's Rust path from package `here`.
    fn path(&self, info: &TypeInfo, here: &str) -> String {
        if info.pkg == here {
            info.rust.clone()
        } else {
            format!("crate::{}::{}", self.pkgs[&info.pkg].module, info.rust)
        }
    }

    fn info(&self, ty: &Type) -> Option<&TypeInfo> {
        match ty {
            Type::Named { name, file, args } if args.is_empty() => {
                self.types.get(&(file.clone(), name.clone()))
            }
            _ => None,
        }
    }

    /// The Rust type of a value of the interface `info`.
    fn trait_value(&self, info: &TypeInfo, here: &str) -> String {
        let pointer = if info.shared { "std::rc::Rc" } else { "Box" };
        format!("{pointer}<dyn {}>", self.path(info, here))
    }

    /// The Rust type of a value of `ty` (a field, an element, a return).
    fn value_ty(&self, ty: &Type, here: &str) -> Result<String, String> {
        self.typed(ty, here, false)
    }

    /// The Rust type of `ty` in a package variable's cell or state, where
    /// the types of [`Gen::name_models`] go by the names the model writes
    /// them under.
    fn cell_value_ty(&self, ty: &Type, here: &str) -> Result<String, String> {
        self.typed(ty, here, true)
    }

    fn typed(&self, ty: &Type, here: &str, named: bool) -> Result<String, String> {
        match ty {
            Type::GoInt { bits, signed, .. } => Ok(int_name(*bits, *signed)),
            Type::GoFloat { bits } => Ok(if *bits == 32 { "f32" } else { "f64" }.into()),
            Type::Boolean => Ok("bool".into()),
            Type::String => Ok("String".into()),
            Type::Error => Ok("go::Error".into()),
            Type::GoSlice { element } => Ok(format!("Vec<{}>", self.typed(element, here, named)?)),
            Type::GoArray { element, len } => {
                Ok(format!("[{}; {len}]", self.typed(element, here, named)?))
            }
            Type::GoMap { key, value } => {
                if !self.hashable(key) {
                    return Err(
                        "정수, 문자열, bool이 아닌 키의 map(Rust에서 해시할 수 없음)".into(),
                    );
                }
                Ok(format!(
                    "HashMap<{}, {}>",
                    self.typed(key, here, named)?,
                    self.typed(value, here, named)?
                ))
            }
            Type::Named { name, args, file } => {
                if !args.is_empty() {
                    return Err(format!("제네릭 타입 {name}"));
                }
                let info = self
                    .info(ty)
                    .ok_or_else(|| format!("알 수 없는 타입 {name}"))?;
                match &info.kind {
                    Kind::Trait(_) => Ok(self.trait_value(info, here)),
                    Kind::Model(_)
                        if named && self.named.contains(&(file.clone(), name.clone())) =>
                    {
                        Ok(self.path(info, here))
                    }
                    Kind::Model(_) => Err(format!("모델이 정하는 타입 {}", info.go_name)),
                    _ => Ok(self.path(info, here)),
                }
            }
            Type::Runtime { name, .. } => runtime_ty(name)
                .map(str::to_string)
                .ok_or_else(|| format!("런타임에 없는 표준 타입 {name}")),
            Type::GoPointer { .. } => Err("포인터 값: 소유권을 모델이 정합니다".into()),
            Type::Any => Err("interface{}(any)".into()),
            Type::Function { .. } => Err("함수 값".into()),
            Type::TypeParam { .. } => Err("타입 매개변수".into()),
            other => Err(format!("규칙으로 옮기지 못하는 타입({other:?})")),
        }
    }

    /// A parameter's Rust type (see the module comment).
    fn param_ty(&self, p: &Param, here: &str) -> Result<String, String> {
        let ty = &p.ty;
        match ty {
            Type::String => Ok(if p.owned { "String" } else { "&str" }.into()),
            Type::GoSlice { element } => {
                let e = self.value_ty(element, here)?;
                Ok(if p.owned {
                    format!("Vec<{e}>")
                } else if p.mutated {
                    format!("&mut [{e}]")
                } else {
                    format!("&[{e}]")
                })
            }
            Type::GoMap { .. } => {
                let m = self.value_ty(ty, here)?;
                Ok(if p.owned {
                    m
                } else if p.mutated {
                    format!("&mut {m}")
                } else {
                    format!("&{m}")
                })
            }
            Type::GoPointer { target } => {
                if p.null_checked {
                    return Err("본문이 nil과 비교하므로 없을 수 있습니다(`Option`)".into());
                }
                match target.as_ref() {
                    Type::Runtime { name, .. } if name == "os.File" => {
                        Ok("&mut go::os::File".into())
                    }
                    Type::Named { .. } => {
                        let info = self.info(target).ok_or("알 수 없는 타입")?;
                        if matches!(info.kind, Kind::Trait(_)) {
                            return Err("인터페이스의 포인터".into());
                        }
                        let inner = self.value_ty(target, here)?;
                        Ok(if p.mutated {
                            format!("&mut {inner}")
                        } else {
                            format!("&{inner}")
                        })
                    }
                    _ => Err("기본 타입이나 포인터를 가리키는 포인터: 모델이 정합니다".into()),
                }
            }
            Type::Named { .. } => {
                let info = self.info(ty).ok_or("제네릭이거나 알 수 없는 타입")?;
                match &info.kind {
                    Kind::Trait(_) if p.owned => Ok(self.trait_value(info, here)),
                    Kind::Trait(mutates) => Ok(format!(
                        "&{}dyn {}",
                        if *mutates { "mut " } else { "" },
                        self.path(info, here)
                    )),
                    Kind::Model(_) => Err(format!("모델이 정하는 타입 {}", info.go_name)),
                    // A map or slice of its own type (`type registry
                    // map[string]Handler`) is shared with the caller like
                    // a plain one.
                    Kind::Defined(inner)
                        if p.mutated
                            && !p.owned
                            && (inner.starts_with("HashMap<") || inner.starts_with("Vec<")) =>
                    {
                        Ok(format!("&mut {}", self.path(info, here)))
                    }
                    _ => {
                        let v = self.path(info, here);
                        Ok(if info.copy || p.owned || p.mutated {
                            v
                        } else {
                            format!("&{v}")
                        })
                    }
                }
            }
            Type::Runtime { name, .. } if name == "io.Writer" => {
                Ok("&mut dyn go::io::Writer".into())
            }
            Type::Runtime { name, .. } if name == "io.Reader" => {
                Ok("&mut dyn go::io::Reader".into())
            }
            Type::Error => Ok(if p.null_checked {
                "Option<go::Error>"
            } else {
                "&go::Error"
            }
            .into()),
            _ => self.value_ty(ty, here),
        }
    }

    /// ` -> T` of a function (empty for none).
    fn returns(
        &self,
        f: &ir::Function,
        here: &str,
        method: Option<&str>,
    ) -> Result<String, String> {
        let one = |t: &Type| -> Result<String, String> {
            match t {
                Type::GoPointer { target } if f.returns_fresh => self.value_ty(target, here),
                Type::GoPointer { target } if f.returns_kept => self
                    .value_ty(target, here)
                    .map(|ty| format!("go::Ptr<{ty}>"))
                    .map_err(|why| {
                        format!(
                            "돌려주는 포인터를 다른 곳도 가지고 있어 `go::Ptr`로 함께 씁니다({why})"
                        )
                    }),
                Type::GoPointer { .. } => {
                    Err("포인터를 돌려주는 함수: 소유권을 모델이 정합니다".into())
                }
                _ => self.value_ty(t, here),
            }
        };
        Ok(match &f.returns {
            Type::Void => String::new(),
            Type::Error if method == Some("Unwrap") => " -> Option<go::Error>".into(),
            Type::Error => " -> Result<(), go::Error>".into(),
            Type::Tuple { elements } => {
                let Some((last, rest)) = elements.split_last() else {
                    return Ok(String::new());
                };
                if matches!(last, Type::Error) {
                    let parts = rest.iter().map(one).collect::<Result<Vec<_>, _>>()?;
                    let ok = match parts.as_slice() {
                        [] => "()".to_string(),
                        [one] => one.clone(),
                        many => format!("({})", many.join(", ")),
                    };
                    format!(" -> Result<{ok}, go::Error>")
                } else {
                    let parts = elements.iter().map(one).collect::<Result<Vec<_>, _>>()?;
                    format!(" -> ({})", parts.join(", "))
                }
            }
            t => format!(" -> {}", one(t)?),
        })
    }

    /// The Rust names of a function's parameters.
    fn param_names(f: &ir::Function) -> Vec<String> {
        let mut names = Vec::new();
        let mut used = BTreeSet::new();
        for (i, p) in f.params.iter().enumerate() {
            let name = if p.name.is_empty() || p.name == "_" {
                format!("_arg{i}")
            } else {
                names::value(names::snake(&p.name))
            };
            let name = names::unique(name, |n| used.contains(n));
            used.insert(name.clone());
            names.push(name);
        }
        names
    }

    /// A function's signature: `{vis}fn name(receiver, params) -> ret`.
    fn signature(
        &self,
        f: &ir::Function,
        rust: &str,
        here: &str,
        receiver: Option<&str>,
        vis: &str,
    ) -> Result<String, String> {
        if !f.type_params.is_empty() {
            return Err("제네릭 함수: 시그니처를 모델이 정합니다".into());
        }
        if f.may_be_nil {
            return Err("돌려주는 인터페이스 값이 nil일 수 있습니다(`Option`)".into());
        }
        let mut params: Vec<String> = receiver.map(str::to_string).into_iter().collect();
        for (p, name) in f.params.iter().zip(Self::param_names(f)) {
            let ty = match self.handle_ty(f, p, here) {
                Some(handle) => handle,
                None => self
                    .param_ty(p, here)
                    .map_err(|why| format!("매개변수 {}: {why}", p.name))?,
            };
            // `this` is taken where a method gets the pointer.
            let taken = name == "this" && receiver.is_some_and(|r| r.starts_with("this:"));
            params.push(format!("mut {name}{}: {ty}", if taken { "_" } else { "" }));
        }
        let method = receiver.map(|_| f.name.as_str());
        let ret = self
            .returns(f, here, method)
            .map_err(|why| format!("반환 타입: {why}"))?;
        Ok(format!("{vis}fn {rust}({}){ret}", params.join(", ")))
    }

    /// A pointer parameter to a type of [`Gen::pointed`], when the function
    /// gives the pointer on (`registry[name] = h`) or may have a method
    /// called on the value it points at while it runs (see [`Gen::lent`]):
    /// the pointer itself, for a reference to the value would give on a
    /// copy of it, or stay borrowed over the call.
    fn handle_ty(&self, f: &ir::Function, p: &Param, here: &str) -> Option<String> {
        let Type::GoPointer { target } = &p.ty else {
            return None;
        };
        let Type::Named { name, file, .. } = target.as_ref() else {
            return None;
        };
        let key = (file.clone(), name.clone());
        let handle =
            p.owned && self.pointed.contains(&key) || f.reentrant && self.lent.contains(&key);
        (handle && !p.null_checked)
            .then(|| self.value_ty(target, here).ok())
            .flatten()
            .map(|ty| format!("&go::Ptr<{ty}>"))
    }

    /// A method's receiver: `&mut self` for a pointer receiver, `&self`
    /// for a value receiver. In a type of [`Gen::by_effect`], whose
    /// `go::Ptr` is borrowed for each call, what the method does decides
    /// instead: `&self` when it only reads (a command that lists the
    /// registry it is in borrows both again), `&mut self` when it writes,
    /// through a value receiver too (a map its copies share), and the
    /// pointer itself for a type in [`Gen::lent`]. A method that puts its
    /// receiver somewhere takes the pointer too, for a `go::Ptr` it made of
    /// `self` would hold a copy.
    fn receiver(&self, key: &Key, m: &Method) -> Cow<'static, str> {
        let changes = if self.by_effect.contains(key) {
            m.writes_receiver
        } else {
            m.mutates_this
        };
        if m.function.reentrant && m.mutates_this && self.lent.contains(key)
            || self.keeps_itself(key, m)
        {
            format!("this: &go::Ptr<{}>", self.types[key].rust).into()
        } else if changes && !SHARED_RECEIVER.contains(&m.function.name.as_str()) {
            "&mut self".into()
        } else {
            "&self".into()
        }
    }

    /// The method leaves the pointer it is called on somewhere.
    fn keeps_itself(&self, key: &Key, m: &Method) -> bool {
        m.keeps_receiver
            && self.pointed.contains(key)
            && !SHARED_RECEIVER.contains(&m.function.name.as_str())
    }

    /// Fills [`Gen::kept`].
    fn find_kept(&mut self) {
        for module in &self.program.modules {
            for item in &module.items {
                let methods = Self::methods_of(item).iter().map(|m| &m.function);
                let function = match item {
                    Item::Function(f) => Some(f),
                    _ => None,
                };
                for f in function.into_iter().chain(methods) {
                    let result = match &f.returns {
                        Type::Tuple { elements } => elements.first(),
                        ty => Some(ty),
                    };
                    if f.returns_kept
                        && let Some(Type::GoPointer { target }) = result
                        && let Type::Named { name, file, .. } = target.as_ref()
                    {
                        self.kept.insert((file.clone(), name.clone()));
                    }
                }
            }
        }
    }

    /// The types of [`Gen::by_effect`] that a package variable is by
    /// itself, and whether by a pointer only. A type of [`Gen::kept`] is one
    /// behind a pointer. One that is only in a value of those, or of a type
    /// of [`Gen::in_shared`], is borrowed with that value: there is no
    /// pointer to it alone (issue #231).
    fn find_registries(&self) -> BTreeMap<Key, bool> {
        let registry = |key: &Key| self.by_effect.contains(key) && self.holders.contains(key);
        let mut found: BTreeMap<Key, bool> = self
            .kept
            .iter()
            .filter(|key| registry(key))
            .map(|key| (key.clone(), true))
            .collect();
        for module in &self.program.modules {
            for item in &module.items {
                let Item::Const(c) = item else { continue };
                let (ty, pointer) = match &c.ty {
                    Type::GoPointer { target } => (target.as_ref(), true),
                    ty => (ty, false),
                };
                if let Type::Named { name, file, .. } = ty {
                    let key = (file.clone(), name.clone());
                    if registry(&key) {
                        *found.entry(key).or_insert(true) &= pointer;
                    }
                }
            }
        }
        found
    }

    /// While a method of this type runs, one of the same value may be
    /// called (`help -l` changes `h.long` and asks every command for its
    /// help, its own too), and one of the two writes the value: Go lets
    /// both have the pointer, a `RefCell` borrowed for a whole call does
    /// not. Those methods take the pointer and borrow it for each use. Not
    /// for a type with such a method that the runtime (`String`) or a
    /// trait that is not shared calls on the value itself.
    fn lends_itself(&self, key: &Key, traits: &[Key]) -> bool {
        let methods = self.items.get(key).map_or(&[][..], |i| Self::methods_of(i));
        let mut reentrant = methods
            .iter()
            .filter(|m| m.function.reentrant && m.mutates_this)
            .peekable();
        reentrant.peek().is_some()
            && methods.iter().any(|m| m.writes_receiver)
            && reentrant.all(|m| {
                let name = m.function.name.as_str();
                !SHARED_RECEIVER.contains(&name)
                    && !traits.iter().any(|t| {
                        !self.types[t].shared
                            && matches!(self.items.get(t), Some(Item::Interface(i))
                                if i.methods.iter().any(|w| w.function.name == name))
                    })
            })
    }

    /// Every project type, then which the rules can declare (until no
    /// more can be added), then which print and default.
    fn declare_types(&mut self) {
        let program = self.program;
        let mut taken: BTreeMap<String, names::Given> = BTreeMap::new();
        for module in &program.modules {
            let Some(dir) = self.file_pkg.get(&module.file).cloned() else {
                continue;
            };
            for item in &module.items {
                if !matches!(
                    item,
                    Item::Class(_) | Item::TypeAlias(_) | Item::Interface(_)
                ) {
                    continue;
                }
                // Not `Result` or `Vec`, nor the `HashMap` the header of the
                // module imports: the rules write those for Rust's own
                // (issue #326).
                let used = taken.entry(dir.clone()).or_insert_with(|| {
                    let mut used = names::Given::default();
                    for name in RESERVED_TYPE_NAMES.iter().chain(&["HashMap"]) {
                        used.reserve(name.to_string());
                    }
                    used
                });
                let rust = used.give(names::pascal(item.name()), |_| vec![]);
                let key = (module.file.clone(), item.name().to_string());
                self.items.insert(key.clone(), item);
                self.types.insert(
                    key,
                    TypeInfo {
                        pkg: dir.clone(),
                        rust,
                        go_name: format!("{}.{}", self.pkgs[&dir].name, item.name()),
                        kind: Kind::Model(String::new()),
                        copy: false,
                        default: false,
                        printable: false,
                        dynamic: false,
                        clone: true,
                        shared: matches!(item, Item::Interface(i) if i.shared),
                    },
                );
            }
        }
        loop {
            let mut added = false;
            for module in &program.modules {
                for item in &module.items {
                    let key = (module.file.clone(), item.name().to_string());
                    let Some(info) = self.types.get(&key) else {
                        continue;
                    };
                    if !matches!(info.kind, Kind::Model(_)) {
                        continue;
                    }
                    let here = info.pkg.clone();
                    let kind = match item {
                        Item::Class(c) if c.type_params.is_empty() => c
                            .fields
                            .iter()
                            .all(|f| self.value_ty(&f.ty, &here).is_ok())
                            .then_some(Kind::Struct),
                        Item::TypeAlias(t) if t.type_params.is_empty() => {
                            self.value_ty(&t.ty, &here).ok().map(|rust| {
                                if t.defined {
                                    Kind::Defined(rust)
                                } else {
                                    Kind::Alias(rust)
                                }
                            })
                        }
                        Item::Interface(i) if i.type_params.is_empty() && !i.methods.is_empty() => {
                            i.methods
                                .iter()
                                .all(|m| {
                                    self.signature(&m.function, "m", &here, Some("&self"), "")
                                        .is_ok()
                                })
                                .then_some(Kind::Trait(false))
                        }
                        _ => None,
                    };
                    if let Some(kind) = kind {
                        let copy = matches!(item, Item::TypeAlias(t) if t.defined
                            && matches!(t.ty, Type::GoInt { .. } | Type::GoFloat { .. } | Type::Boolean));
                        let info = self.types.get_mut(&key).expect("listed above");
                        info.kind = kind;
                        info.copy = copy;
                        added = true;
                    }
                }
            }
            if !added {
                break;
            }
        }
        // Printing, `Default` and trait object fields, to a fixed point.
        loop {
            let mut changed = false;
            for module in &program.modules {
                for item in &module.items {
                    let key = (module.file.clone(), item.name().to_string());
                    let Some(info) = self.types.get(&key) else {
                        continue;
                    };
                    let tys: Vec<&Type> = match (item, &info.kind) {
                        (Item::Class(c), Kind::Struct) => c.fields.iter().map(|f| &f.ty).collect(),
                        (Item::TypeAlias(t), Kind::Defined(_) | Kind::Alias(_)) => vec![&t.ty],
                        _ => continue,
                    };
                    let printable = tys.iter().all(|t| self.printable(t));
                    let default = tys.iter().all(|t| self.defaults(t));
                    let dynamic = tys.iter().any(|t| self.dynamic(t));
                    let clone = tys.iter().all(|t| self.clones(t));
                    let info = self.types.get_mut(&key).expect("listed above");
                    let found = (printable, default, dynamic, clone);
                    if (info.printable, info.default, info.dynamic, info.clone) != found {
                        (info.printable, info.default, info.dynamic, info.clone) = found;
                        changed = true;
                    }
                }
            }
            if !changed {
                break;
            }
        }
        for module in &program.modules {
            for item in &module.items {
                let key = (module.file.clone(), item.name().to_string());
                let Some(info) = self.types.get(&key) else {
                    continue;
                };
                if !matches!(info.kind, Kind::Model(_)) {
                    continue;
                }
                let why = match item {
                    Item::Class(c) if !c.type_params.is_empty() => "제네릭 구조체".to_string(),
                    Item::Class(c) => {
                        let fields: Vec<String> = c
                            .fields
                            .iter()
                            .filter_map(|f| {
                                self.value_ty(&f.ty, &info.pkg)
                                    .err()
                                    .map(|why| format!("{}: {why}", f.name))
                            })
                            .collect();
                        format!("규칙으로 옮기지 못하는 필드({})", fields.join(", "))
                    }
                    Item::Interface(i) if i.methods.is_empty() => "메서드가 없는 인터페이스".into(),
                    Item::Interface(_) => "규칙으로 옮기지 못하는 메서드가 있는 인터페이스".into(),
                    _ => "규칙으로 옮기지 못하는 타입".into(),
                };
                self.notes.push(format!(
                    "{}: {} (Rust {})는 모델이 정합니다: {why}",
                    module.file,
                    item.name(),
                    info.rust
                ));
                self.types.get_mut(&key).expect("listed above").kind = Kind::Model(why);
            }
        }
    }

    /// A map key the rules can write: the derives of a defined type over
    /// an integer, string or bool include `Eq` and `Hash`.
    fn hashable(&self, ty: &Type) -> bool {
        match ty {
            Type::GoInt { .. } | Type::String | Type::Boolean => true,
            Type::Named { .. } => self.info(ty).is_some_and(|i| match &i.kind {
                Kind::Defined(inner) | Kind::Alias(inner) => {
                    inner == "String" || inner == "bool" || inner.starts_with(['i', 'u'])
                }
                _ => false,
            }),
            _ => false,
        }
    }

    fn printable(&self, ty: &Type) -> bool {
        match ty {
            Type::GoInt { .. }
            | Type::GoFloat { .. }
            | Type::Boolean
            | Type::String
            | Type::Error => true,
            Type::GoSlice { element } | Type::GoArray { element, .. } => self.printable(element),
            Type::GoMap { key, value } => self.printable(key) && self.printable(value),
            Type::Named { .. } => self.info(ty).is_some_and(|i| i.printable),
            _ => false,
        }
    }

    fn defaults(&self, ty: &Type) -> bool {
        match ty {
            Type::GoInt { .. }
            | Type::GoFloat { .. }
            | Type::Boolean
            | Type::String
            | Type::GoSlice { .. }
            | Type::GoMap { .. } => true,
            Type::GoArray { element, len } => *len <= 32 && self.defaults(element),
            Type::Named { .. } => self
                .info(ty)
                .is_some_and(|i| i.default && !matches!(i.kind, Kind::Trait(_))),
            Type::Runtime { name, .. } => name == "strings.Builder" || name == "os.FileMode",
            _ => false,
        }
    }

    fn dynamic(&self, ty: &Type) -> bool {
        match ty {
            Type::GoSlice { element } | Type::GoArray { element, .. } => self.dynamic(element),
            Type::GoMap { key, value } => self.dynamic(key) || self.dynamic(value),
            Type::Named { .. } => self
                .info(ty)
                .is_some_and(|i| i.dynamic || matches!(i.kind, Kind::Trait(_))),
            Type::Runtime { name, .. } => name == "os.File",
            _ => false,
        }
    }

    /// A value of `ty` is cloned as a Go copy of it: no trait object but
    /// shared handles, no file.
    fn clones(&self, ty: &Type) -> bool {
        match ty {
            Type::GoSlice { element } | Type::GoArray { element, .. } => self.clones(element),
            Type::GoMap { key, value } => self.clones(key) && self.clones(value),
            Type::Named { .. } => self.info(ty).is_some_and(|i| match i.kind {
                Kind::Trait(_) => i.shared,
                _ => i.clone,
            }),
            Type::Runtime { name, .. } => name != "os.File",
            _ => true,
        }
    }

    /// Whether a value of `ty` holds a value of a shared interface.
    fn holds_shared(&self, ty: &Type) -> bool {
        named_in(ty).iter().any(|key| self.holders.contains(key))
    }

    /// Fills [`Gen::holders`]: the shared interfaces, and every type a
    /// value of one is in.
    fn find_holders(&mut self) {
        let mut held_in: BTreeMap<Key, Vec<Key>> = BTreeMap::new();
        let mut todo = Vec::new();
        for (key, info) in &self.types {
            if info.shared {
                todo.push(key.clone());
            }
            for part in self.parts_of(key).into_iter().flat_map(named_in) {
                held_in.entry(part).or_default().push(key.clone());
            }
        }
        while let Some(key) = todo.pop() {
            if self.holders.insert(key.clone()) {
                todo.extend(held_in.remove(&key).unwrap_or_default());
            }
        }
    }

    /// The types of a struct's fields, or the type a defined type is over.
    fn parts_of(&self, key: &Key) -> Vec<&'p Type> {
        match self.items.get(key) {
            Some(Item::Class(c)) => c.fields.iter().map(|f| &f.ty).collect(),
            Some(Item::TypeAlias(t)) => vec![&t.ty],
            _ => Vec::new(),
        }
    }

    /// Which types the model writes a cell may name (issue #104): the
    /// shared interfaces the rules cannot write (a method takes a type
    /// they leave to the model), then what holds them and is otherwise
    /// typed, for the variables computed before `main`.
    fn name_models(&mut self) {
        let program = self.program;
        let mut candidates: Vec<(Key, String, Vec<&Type>)> = Vec::new();
        for module in &program.modules {
            for item in &module.items {
                let key = (module.file.clone(), item.name().to_string());
                let Some(info) = self.types.get(&key) else {
                    continue;
                };
                if !matches!(info.kind, Kind::Model(_)) {
                    continue;
                }
                match item {
                    Item::Interface(i)
                        if i.shared && i.type_params.is_empty() && !i.methods.is_empty() =>
                    {
                        self.named.insert(key);
                    }
                    Item::Class(c) if c.type_params.is_empty() => {
                        let parts = c.fields.iter().map(|f| &f.ty).collect();
                        candidates.push((key, info.pkg.clone(), parts));
                    }
                    Item::TypeAlias(t) if t.type_params.is_empty() => {
                        candidates.push((key, info.pkg.clone(), vec![&t.ty]));
                    }
                    _ => {}
                }
            }
        }
        if self.named.is_empty() {
            return;
        }
        loop {
            let before = candidates.len();
            candidates.retain(|(key, here, parts)| {
                let typed = parts.iter().all(|t| self.cell_value_ty(t, here).is_ok());
                if typed {
                    self.named.insert(key.clone());
                }
                !typed
            });
            if candidates.len() == before {
                break;
            }
        }
        // Only what a cell or a state names is asked of the model so.
        let mut reached = BTreeSet::new();
        let mut todo: Vec<Key> = Vec::new();
        for module in &program.modules {
            for item in &module.items {
                if let Item::Const(c) = item
                    && c.before_main()
                {
                    todo.extend(named_in(&c.ty));
                }
            }
        }
        while let Some(key) = todo.pop() {
            if reached.insert(key.clone()) {
                todo.extend(self.parts_of(&key).into_iter().flat_map(named_in));
            }
        }
        self.named.retain(|key| reached.contains(key));
    }

    /// The methods of a project type.
    fn methods_of(item: &Item) -> &[Method] {
        match item {
            Item::Class(c) => &c.methods,
            Item::TypeAlias(t) => &t.methods,
            _ => &[],
        }
    }

    /// Which declared types implement which traits: every method of the
    /// interface is there with the same parameter and result types. A type
    /// the model writes is noted for a shared interface only, whose
    /// trait's comment names it.
    fn match_interfaces(&mut self) {
        let program = self.program;
        let mut traits: Vec<(Key, &ir::Interface, bool)> = Vec::new();
        for module in &program.modules {
            for item in &module.items {
                if let Item::Interface(i) = item {
                    let key = (module.file.clone(), i.name.clone());
                    if let Some(info) = self.types.get(&key)
                        && matches!(info.kind, Kind::Trait(_))
                    {
                        traits.push((key, i, info.shared));
                    }
                }
            }
        }
        for module in &program.modules {
            for item in &module.items {
                let key = (module.file.clone(), item.name().to_string());
                let Some(info) = self.types.get(&key) else {
                    continue;
                };
                let declared = matches!(info.kind, Kind::Struct | Kind::Defined(_));
                if !declared && !matches!(info.kind, Kind::Model(_)) {
                    continue;
                }
                let rust = info.rust.clone();
                let methods = Self::methods_of(item);
                for (trait_key, iface, shared) in &traits {
                    if !declared && !shared {
                        continue;
                    }
                    let all = iface.methods.iter().all(|want| {
                        methods.iter().any(|m| {
                            m.function.name == want.function.name
                                && m.function.returns == want.function.returns
                                && m.function.params.len() == want.function.params.len()
                                && m.function
                                    .params
                                    .iter()
                                    .zip(&want.function.params)
                                    .all(|(a, b)| a.ty == b.ty)
                        })
                    });
                    if !all {
                        continue;
                    }
                    if declared {
                        self.impls
                            .entry(key.clone())
                            .or_default()
                            .push(trait_key.clone());
                    } else {
                        self.model_impls
                            .entry(trait_key.clone())
                            .or_default()
                            .push(rust.clone());
                    }
                }
            }
        }
        for (key, traits) in &self.impls {
            let shared = traits.iter().filter(|t| self.types[*t].shared).count();
            if shared > 0 {
                self.in_shared.insert(key.clone());
            }
            if shared > MAX_SHARED {
                self.crowded.insert(key.clone());
            }
        }
        self.find_kept();
        for (key, info) in &self.types {
            let by_effect = match self.items.get(key) {
                Some(Item::Class(c)) => c.by_effect,
                Some(Item::TypeAlias(t)) => t.by_effect,
                _ => false,
            };
            if by_effect && matches!(info.kind, Kind::Struct | Kind::Defined(_)) {
                self.by_effect.insert(key.clone());
            }
        }
        let registries = self.find_registries();
        self.pointed = self.in_shared.union(&self.kept).cloned().collect();
        self.pointed.extend(
            registries
                .iter()
                .filter(|(_, pointer)| **pointer)
                .map(|(key, _)| key.clone()),
        );
        for key in &self.by_effect {
            // A variable or a field that is the value itself has no pointer
            // to give.
            let in_place = match self.items.get(key) {
                Some(Item::Class(c)) => c.in_place,
                Some(Item::TypeAlias(t)) => t.in_place,
                _ => false,
            };
            let pointer = !in_place
                && registries
                    .get(key)
                    .copied()
                    .unwrap_or_else(|| self.in_shared.contains(key));
            let traits = self.impls.get(key).map_or(&[][..], Vec::as_slice);
            if pointer && !self.crowded.contains(key) && self.lends_itself(key, traits) {
                self.lent.insert(key.clone());
            }
        }
        // The receivers of a trait's methods, once every type's traits are
        // known (`receiver` reads them).
        let wanted: BTreeMap<&Key, BTreeSet<&str>> = traits
            .iter()
            .filter(|(_, _, shared)| !shared)
            .map(|(key, iface, _)| {
                let names = iface.methods.iter().map(|w| w.function.name.as_str());
                (key, names.collect())
            })
            .collect();
        let mut trait_mut: BTreeMap<Key, BTreeSet<String>> = BTreeMap::new();
        for (key, trait_keys) in &self.impls {
            let methods = self.items.get(key).map_or(&[][..], |i| Self::methods_of(i));
            for trait_key in trait_keys {
                let Some(names) = wanted.get(trait_key) else {
                    continue;
                };
                for m in methods {
                    if names.contains(m.function.name.as_str())
                        && self.receiver(key, m) == "&mut self"
                    {
                        trait_mut
                            .entry(trait_key.clone())
                            .or_default()
                            .insert(m.function.name.clone());
                    }
                }
            }
        }
        for key in trait_mut.keys() {
            if let Some(info) = self.types.get_mut(key) {
                info.kind = Kind::Trait(true);
            }
        }
        self.trait_mut = trait_mut;
    }

    /// A trait method's receiver: `&mut self` when the method has a
    /// pointer receiver in a type that implements the trait.
    fn trait_receiver(&self, trait_key: &Key, method: &str) -> &'static str {
        if self
            .trait_mut
            .get(trait_key)
            .is_some_and(|names| names.contains(method))
        {
            "&mut self"
        } else {
            "&self"
        }
    }

    /// Rust names of functions, constants and variables, per package, then
    /// of the methods that become functions beside them: `store_type` for
    /// `store.Type`, whose `r#type` is no part of a longer name
    /// (issue #241). A variable's cell, the function that gives its first
    /// value and its state are names of the package as well (issue #274), and
    /// so is a type over another one: `pub struct N(pub i64)` is a function
    /// too, which `pub const N` cannot stand beside (issue #326).
    fn name_values(&mut self) {
        let mut used: BTreeMap<String, names::Given> = BTreeMap::new();
        for module in &self.program.modules {
            let Some(dir) = self.file_pkg.get(&module.file) else {
                continue;
            };
            let used = used.entry(dir.clone()).or_default();
            for item in &module.items {
                if let Item::Const(c) = item
                    && c.mutated
                {
                    used.reserve(super::shared_state_name(&c.name));
                }
                // The model may write its types that way as well.
                let key = (module.file.clone(), item.name().to_string());
                if let Some(info) = self.types.get(&key)
                    && matches!(info.kind, Kind::Defined(_) | Kind::Model(_))
                {
                    used.reserve(info.rust.clone());
                }
            }
        }
        for module in &self.program.modules {
            let Some(dir) = self.file_pkg.get(&module.file).cloned() else {
                continue;
            };
            let used = used.entry(dir.clone()).or_default();
            for item in &module.items {
                let (key, rust) = match item {
                    Item::Function(f) => match init_key(&module.file, &f.name) {
                        Some(key) => (key, "init".to_string()),
                        None => (f.name.clone(), names::value(names::snake(&f.name))),
                    },
                    Item::Const(c) if Self::rule_constant(c) => {
                        (c.name.clone(), names::screaming(&c.name))
                    }
                    Item::Const(c) => (c.name.clone(), names::value(names::snake(&c.name))),
                    _ => continue,
                };
                let in_cell = matches!(item, Item::Const(c) if Self::in_cell(c));
                let rust = used.give(rust, |n| {
                    let (cell, value) = cell_names(n);
                    if in_cell { vec![cell, value] } else { vec![] }
                });
                self.values.insert((dir.clone(), key), rust);
            }
        }
        for module in &self.program.modules {
            let Some(used) = (self.file_pkg.get(&module.file)).and_then(|dir| used.get_mut(dir))
            else {
                continue;
            };
            for item in &module.items {
                let key = (module.file.clone(), item.name().to_string());
                let Some(info) = self.types.get(&key) else {
                    continue;
                };
                if !matches!(info.kind, Kind::Model(_)) {
                    continue;
                }
                let ty = names::snake_plain(&info.rust);
                let mut methods = Vec::new();
                for m in Self::methods_of(item) {
                    let method = names::snake_plain(&m.function.name);
                    let rust = names::value(format!("{ty}_{method}"));
                    methods.push(used.give(rust, |_| vec![]));
                }
                self.model_methods.insert(key, methods);
            }
        }
    }

    /// A constant the rules may write as a Rust `const` (a literal value
    /// no code changes).
    fn rule_constant(c: &ir::Const) -> bool {
        !c.mutated && !c.flag_target && c.literal.is_some()
    }

    /// A variable whose value may be kept in a cell ([`cell_names`]).
    fn in_cell(c: &ir::Const) -> bool {
        c.flag_target || c.before_main() && !c.mutated && c.error_text.is_none()
    }

    /// The Rust type and value of a literal constant.
    fn constant(&self, c: &ir::Const, here: &str) -> Option<(String, String)> {
        let literal = c.literal.as_ref()?;
        match (&c.ty, literal) {
            (Type::String, serde_json::Value::String(s)) => Some(("&str".into(), format!("{s:?}"))),
            (Type::Boolean, serde_json::Value::Bool(b)) => Some(("bool".into(), b.to_string())),
            (Type::GoFloat { .. }, serde_json::Value::Number(n)) => {
                let ty = self.value_ty(&c.ty, here).ok()?;
                Some((ty, format!("{:?}", n.as_f64()?)))
            }
            (Type::GoInt { bits, signed, .. }, serde_json::Value::Number(n)) => {
                let fits = match (bits, signed) {
                    (64, true) => n.as_i64().is_some(),
                    (64, false) => n.as_u64().is_some(),
                    (b, true) => n.as_i64().is_some_and(|v| v.unsigned_abs() < 1 << (b - 1)),
                    (b, false) => n.as_u64().is_some_and(|v| v < 1 << b),
                };
                fits.then(|| (int_name(*bits, *signed), n.to_string()))
            }
            (Type::Named { .. }, serde_json::Value::Number(n)) => {
                let info = self.info(&c.ty)?;
                match &info.kind {
                    Kind::Defined(inner) if info.copy && inner.starts_with('i') => Some((
                        self.path(info, here),
                        format!("{}({})", self.path(info, here), n.as_i64()?),
                    )),
                    Kind::Defined(inner) if info.copy && inner.starts_with('f') => Some((
                        self.path(info, here),
                        format!("{}({:?})", self.path(info, here), n.as_f64()?),
                    )),
                    _ => None,
                }
            }
            _ => None,
        }
    }
}

/// What one package's module is made of while it is written.
struct Out {
    header: String,
    slots: Vec<Slot>,
}

impl Gen<'_> {
    #[allow(clippy::too_many_arguments)]
    fn slot(
        &self,
        module: &str,
        file: &ir::Module,
        owner: Option<(String, String)>,
        rust: String,
        go_name: String,
        kind: SlotKind,
        signature: Result<String, String>,
        snippet: &ir::Snippet,
        f: Option<&ir::Function>,
        rule_body: Option<String>,
    ) -> Slot {
        let id = match &owner {
            Some((ty, _)) => format!("{module}::{ty}::{rust}"),
            None => format!("{module}::{rust}"),
        };
        let file_modes = f.map(|f| f.file_modes.clone()).unwrap_or_default();
        let (signature, unmapped) = match signature {
            Ok(s) => (Some(s), None),
            Err(why) => (None, Some(why)),
        };
        Slot {
            state: None,
            id,
            module: module.to_string(),
            ts_file: snippet.file.clone().unwrap_or_else(|| file.file.clone()),
            owner: owner.map(|(_, block)| block),
            name: rust,
            ts_name: go_name,
            kind,
            signature,
            unmapped,
            ts_source: snippet.source.clone(),
            writes_files: !file_modes.is_empty(),
            file_modes,
            rule_body,
            regex_helper: false,
            hints: Vec::new(),
        }
    }

    /// The Rust module of a Go package and its slots.
    fn package(&self, dir: &str) -> (RustModule, Vec<Slot>) {
        let pkg = &self.pkgs[dir];
        let files = self.files_of(dir);
        let names: Vec<&str> = files.iter().map(|m| m.file.as_str()).collect();
        let mut header = format!(
            "//! Converted from Go package `{}` ({}) by rustport.\n\nuse std::collections::HashMap;\n\nuse crate::go;\n",
            escape_controls(&pkg.path),
            escape_controls(&names.join(", "))
        );
        let mut imported = BTreeSet::new();
        for module in &files {
            for import in &module.imports {
                if let Some(dep) = &import.file
                    && dep != dir
                    && let Some(p) = self.pkgs.get(dep)
                {
                    imported.insert(p.module.clone());
                }
            }
        }
        for m in imported {
            let _ = writeln!(header, "use crate::{m};");
        }
        let mut out = Out {
            header,
            slots: Vec::new(),
        };
        for module in &files {
            for item in &module.items {
                self.item(dir, module, item, &mut out);
            }
        }
        (
            RustModule {
                name: pkg.module.clone(),
                ts_file: files.first().map(|m| m.file.clone()).unwrap_or_default(),
                header: out.header,
                inits: Vec::new(),
            },
            out.slots,
        )
    }

    fn item(&self, dir: &str, module: &ir::Module, item: &Item, out: &mut Out) {
        let rust_mod = self.pkgs[dir].module.clone();
        let key = (module.file.clone(), item.name().to_string());
        match item {
            Item::Function(f) => {
                let init = init_key(&module.file, &f.name);
                let plain = init.is_some() || (f.name == "main" && self.pkgs[dir].name == "main");
                let lookup = init.unwrap_or_else(|| f.name.clone());
                let rust = self.values[&(dir.to_string(), lookup)].clone();
                let signature = if plain {
                    Ok(format!("pub fn {rust}()"))
                } else {
                    self.signature(f, &rust, dir, None, "pub ")
                };
                out.slots.push(self.slot(
                    &rust_mod,
                    module,
                    None,
                    rust,
                    f.name.clone(),
                    SlotKind::Function,
                    signature,
                    &f.snippet,
                    Some(f),
                    None,
                ));
            }
            Item::Const(c) => self.constant_item(dir, module, c, out),
            Item::Class(_) | Item::TypeAlias(_) | Item::Interface(_) => {
                let info = &self.types[&key];
                match &info.kind {
                    Kind::Model(why) => {
                        let _ = write!(
                            out.header,
                            "\n// Go `type {}` (Rust `{}`) is written with the functions: {}\n",
                            escape_controls(item.name()),
                            info.rust,
                            escape_controls(why)
                        );
                        if self.named.contains(&key) {
                            out.header.push_str(&self.named_model(&info.rust, item));
                        }
                        // Its methods are the model's too, as free slots.
                        for (m, rust) in
                            Self::methods_of(item).iter().zip(&self.model_methods[&key])
                        {
                            out.slots.push(self.slot(
                                &rust_mod,
                                module,
                                None,
                                rust.clone(),
                                format!("{}.{}", item.name(), m.function.name),
                                SlotKind::Method,
                                Err(format!("모델이 정하는 타입 {}의 메서드", item.name())),
                                &m.function.snippet,
                                Some(&m.function),
                                None,
                            ));
                        }
                    }
                    Kind::Trait(_) => self.trait_decl(dir, &key, item, &info.rust, out),
                    Kind::Alias(rust) => {
                        let _ = write!(
                            out.header,
                            "\n/// Go `type {} = ...`.\npub type {} = {rust};\n",
                            escape_controls(item.name()),
                            info.rust
                        );
                    }
                    Kind::Struct | Kind::Defined(_) => {
                        self.type_decl(dir, module, item, &key, out);
                    }
                }
            }
            Item::Enum(_) => {}
        }
    }

    /// The slots of a package variable carry the file writes its initial
    /// value makes (`var save = func(..) error { return os.WriteFile(..) }`,
    /// the frontend's `file_modes` of the spec): without them the answer
    /// check would refuse the right `rt_write_file` and skip the mode
    /// check (issue #55, like TypeScript #43).
    fn constant_item(&self, dir: &str, module: &ir::Module, c: &ir::Const, out: &mut Out) {
        let slots_before = out.slots.len();
        self.constant_slot(dir, module, c, out);
        for slot in &mut out.slots[slots_before..] {
            slot.writes_files = !c.file_modes.is_empty();
            slot.file_modes = c.file_modes.clone();
        }
    }

    /// The type of a package variable computed once before `main`: its
    /// value type, and a pointer (`var verbose = flag.Bool(..)`) is the
    /// runtime's shared `go::Ptr`, which the runtime's `flag` functions
    /// return. Other types the rules cannot name stay the model's, with a
    /// note (`generate`).
    fn cell_ty(&self, c: &ir::Const, dir: &str) -> Result<String, String> {
        if c.flag_target {
            return self.value_ty(&c.ty, dir).map(|t| format!("go::Ptr<{t}>"));
        }
        match &c.ty {
            Type::GoPointer { target } => self
                .cell_value_ty(target, dir)
                .map(|t| format!("go::Ptr<{t}>")),
            ty => self.cell_value_ty(ty, dir),
        }
    }

    /// What the cell of `c`, computed before `main` as a `ty`, keeps and
    /// gives, and how it starts. One that holds values of a shared
    /// interface keeps one `Rc` of the whole value: a trait object's map is
    /// not copied at every read.
    fn cell_value(&self, c: &ir::Const, ty: String, value: &str) -> (String, String) {
        let handle = matches!(&c.ty, Type::Named { name, file, .. }
            if self.types.get(&(file.clone(), name.clone())).is_some_and(|i| i.shared));
        if handle || matches!(c.ty, Type::GoPointer { .. }) || !self.holds_shared(&c.ty) {
            (ty, value.to_string())
        } else {
            (
                format!("std::rc::Rc<{ty}>"),
                format!("|| std::rc::Rc::new({value}())"),
            )
        }
    }

    /// What holds the values of shared interfaces, for the model.
    fn holders_text(&self) -> &'static str {
        if self.kept.is_empty() {
            "Package variables"
        } else {
            "Package variables or what a returned pointer points at"
        }
    }

    /// What the model is told about a type of [`Gen::name_models`] it
    /// writes, after the line that names it.
    fn named_model(&self, rust: &str, item: &Item) -> String {
        let holders = self.holders_text();
        match item {
            Item::Interface(_) => format!(
                "// {holders} hold its values: write it as a `pub enum {rust}` that derives\n// `Clone`, a variant for each type that implements the interface, and the interface's\n// methods in `impl {rust}`. A copied Go interface value is the same value: a variant for\n// a pointer (`&T{{..}}`) holds a `go::Ptr<T>`, whose clones share it.\n"
            ),
            _ => format!(
                "// {holders} hold its values: write it as `pub struct {rust}` with `pub` fields,\n// deriving `Clone`.\n"
            ),
        }
    }

    fn constant_slot(&self, dir: &str, module: &ir::Module, c: &ir::Const, out: &mut Out) {
        let rust_mod = self.pkgs[dir].module.clone();
        let rust = self.values[&(dir.to_string(), c.name.clone())].clone();
        // `var name string` whose address only goes to `flag.StringVar(&name,
        // ..)` (issue #67): one shared pointer in a cell, which the flag
        // functions write and every read and assignment goes through. With
        // no initial value (Go's zero value) or a literal one the rules
        // write it; otherwise the model does.
        if c.flag_target
            && let Ok(ty) = self.cell_ty(c, dir)
        {
            let (cell, value) = cell_names(&rust);
            let _ = write!(
                out.header,
                "\nthread_local! {{\n    static {cell}: std::cell::OnceCell<{ty}> = const {{ std::cell::OnceCell::new() }};\n}}\n\n/// Go `var {name}`, the destination of a `flag.*Var(&{name}, ..)`: one shared pointer, which the flag functions write. `&{name}` given to flag is `&{rust}()`, reading `{name}` is `{rust}().get()`, assigning is `{rust}().set(v)`.\npub fn {rust}() -> {ty} {{\n    {cell}.with(|cell| cell.get_or_init({value}).clone())\n}}\n",
                name = escape_controls(&c.name)
            );
            let body = if c.init_order.is_none() {
                Some("go::Ptr::new(Default::default())".to_string())
            } else {
                self.constant(c, dir).map(|(ty, v)| match ty.as_str() {
                    "&str" => format!("go::Ptr::new({v}.to_string())"),
                    _ => format!("go::Ptr::new({v})"),
                })
            }
            .map(|b| format!("{{\n    {b}\n}}"));
            out.slots.push(self.slot(
                &rust_mod,
                module,
                None,
                value.clone(),
                c.name.clone(),
                SlotKind::Constant,
                Ok(format!("pub fn {value}() -> {ty}")),
                &c.snippet,
                None,
                body,
            ));
            return;
        }
        if Self::rule_constant(c)
            && let Some((ty, value)) = self.constant(c, dir)
        {
            let _ = write!(
                out.header,
                "\n/// Go `{} {}`.\npub const {rust}: {ty} = {value};\n",
                if c.variable { "var" } else { "const" },
                escape_controls(&c.name)
            );
            return;
        }
        let go_name = c.name.clone();
        // A variable the code changes with an initial value Go computes
        // before `main` (issue #64): the rules type its state, so that
        // `main.rs` can fill it in Go's order (`generate`). One they cannot
        // type is outside v1 (`uncomputed_package_variables`).
        if c.mutated
            && c.before_main()
            && let Ok(ty) = self.cell_ty(c, dir)
        {
            let _ = write!(
                out.header,
                "\n{}\n",
                super::shared_state_decl(&c.name, &shared_state_name(&c.name), &rust, &ty)
            );
            out.slots.push(self.slot(
                &rust_mod,
                module,
                None,
                rust.clone(),
                go_name,
                SlotKind::SharedConstant,
                Ok(format!("pub fn {rust}() -> {ty}")),
                &c.snippet,
                None,
                None,
            ));
            return;
        }
        if c.mutated {
            out.slots.push(self.slot(
                &rust_mod,
                module,
                None,
                rust,
                go_name,
                SlotKind::SharedConstant,
                Err("코드가 바꾸는 패키지 변수".into()),
                &c.snippet,
                None,
                None,
            ));
            return;
        }
        // `var ErrX = errors.New("...")` and nothing else (the frontend
        // reads the initial value, review of PR #66): the same error value
        // each time. A wrapped or formatted error is computed like any
        // other variable.
        if c.ty == Type::Error
            && let Some(text) = &c.error_text
        {
            let key = format!("{}.{}", self.pkgs[dir].path, c.name);
            let body = format!("{{\n    go::errors::sentinel({key:?}, {text:?})\n}}");
            out.slots.push(self.slot(
                &rust_mod,
                module,
                None,
                rust.clone(),
                go_name,
                SlotKind::Constant,
                Ok(format!("pub fn {rust}() -> go::Error")),
                &c.snippet,
                None,
                Some(body),
            ));
            return;
        }
        // Every other variable with an initial value that is not plain
        // (`var verbose = flag.Bool(..)`, `var warnAt = *maxItems * 8 /
        // 10`): Go computes it once, before `main`. The rules keep the
        // value in a cell and `main.rs` computes it in Go's initialization
        // order (issues #55, #60, #64); the model writes the value.
        if c.before_main()
            && let Ok(ty) = self.cell_ty(c, dir)
        {
            let (cell, value) = cell_names(&rust);
            let (kept, start) = self.cell_value(c, ty.clone(), &value);
            let _ = write!(
                out.header,
                "\nthread_local! {{\n    static {cell}: std::cell::OnceCell<{kept}> = const {{ std::cell::OnceCell::new() }};\n}}\n\n/// Go `var {}`: computed once, before `init` and `main` (`src/main.rs`).\npub fn {rust}() -> {kept} {{\n    {cell}.with(|cell| cell.get_or_init({start}).clone())\n}}\n",
                escape_controls(&c.name)
            );
            out.slots.push(self.slot(
                &rust_mod,
                module,
                None,
                value.clone(),
                go_name,
                SlotKind::Constant,
                Ok(format!("pub fn {value}() -> {ty}")),
                &c.snippet,
                None,
                None,
            ));
            return;
        }
        let signature = self
            .value_ty(&c.ty, dir)
            .map(|ty| format!("pub fn {rust}() -> {ty}"));
        out.slots.push(self.slot(
            &rust_mod,
            module,
            None,
            rust,
            go_name,
            SlotKind::Constant,
            signature,
            &c.snippet,
            None,
            None,
        ));
    }

    fn trait_decl(&self, dir: &str, key: &Key, item: &Item, rust: &str, out: &mut Out) {
        let Item::Interface(i) = item else { return };
        let _ = write!(
            out.header,
            "\n/// Go `type {} interface`.\n",
            escape_controls(&i.name)
        );
        if self.types[key].shared {
            let holders = self.holders_text();
            let _ = write!(
                out.header,
                "/// {holders} hold its values. A value of it is an `Rc<dyn {rust}>`, whose clones\n/// are the same value, as in Go: `Rc::new(T {{ .. }})` for a Go `T{{..}}`,\n/// `Rc::new(go::Ptr::new(T {{ .. }}))` for a Go `&T{{..}}` and for a `T` with no\n/// `impl {rust} for T` below (a method of it changes what its copies share). Clone it out\n/// of a map or a `_STATE` before calling a method, which may read or change the same\n/// variable. The rules implement it for the types they declare.\n"
            );
            for name in self.model_impls.get(key).into_iter().flatten() {
                let _ = writeln!(
                    out.header,
                    "/// `{name}`, which you write, needs an `impl {rust} for {name}` of yours."
                );
            }
        }
        let _ = writeln!(out.header, "pub trait {rust} {{");
        let mut used = BTreeSet::new();
        for m in &i.methods {
            let name = names::unique(names::value(names::snake(&m.function.name)), |n| {
                used.contains(n)
            });
            used.insert(name.clone());
            let receiver = self.trait_receiver(key, &m.function.name);
            if let Ok(sig) = self.signature(&m.function, &name, dir, Some(receiver), "") {
                // A method without a body takes no `mut` patterns.
                let sig = sig.replace("(mut ", "(").replace(", mut ", ", ");
                let _ = writeln!(out.header, "    {sig};");
            }
        }
        out.header.push_str("}\n");
    }

    /// The trait blocks of a type that implements a shared interface: each
    /// method calls the one of the same name in `impl T`. A shared
    /// interface is implemented for `T` when every method of it has a value
    /// receiver that writes nothing shared, and always for `go::Ptr<T>`,
    /// the pointer Go stores for `&T{..}`.
    fn shared_impls(&self, dir: &str, key: &Key, item: &Item, traits: &[Key], out: &mut Out) {
        let ty = &self.types[key].rust;
        let methods = Self::methods_of(item);
        let mut used = BTreeSet::new();
        let mut names: BTreeMap<&str, (String, &Method)> = BTreeMap::new();
        for m in methods {
            let name = names::unique(names::value(names::snake(&m.function.name)), |n| {
                used.contains(n)
            });
            used.insert(name.clone());
            names.insert(&m.function.name, (name, m));
        }
        for tk in traits {
            let (Some(Item::Interface(i)), tinfo) = (self.items.get(tk), &self.types[tk]) else {
                continue;
            };
            let by_value = i.methods.iter().all(|w| {
                names
                    .get(w.function.name.as_str())
                    .is_some_and(|(_, m)| !m.mutates_this && !m.writes_receiver)
            });
            let path = self.path(tinfo, dir);
            let mut blocks = Vec::new();
            if !tinfo.shared || by_value {
                blocks.push((ty.clone(), false));
            }
            if tinfo.shared {
                blocks.push((format!("go::Ptr<{ty}>"), true));
            }
            for (target, pointer) in blocks {
                let _ = write!(out.header, "\nimpl {path} for {target} {{");
                let mut used = BTreeSet::new();
                for w in &i.methods {
                    let of_trait =
                        names::unique(names::value(names::snake(&w.function.name)), |n| {
                            used.contains(n)
                        });
                    used.insert(of_trait.clone());
                    let Some((own, m)) = names.get(w.function.name.as_str()) else {
                        continue;
                    };
                    let receiver = self.trait_receiver(tk, &w.function.name);
                    let Ok(sig) = self.signature(&w.function, &of_trait, dir, Some(receiver), "")
                    else {
                        continue;
                    };
                    let mut args = vec![
                        match (pointer, self.receiver(key, m).as_ref()) {
                            (false, _) => "self",
                            (true, "&self") => "&self.borrow()",
                            (true, "&mut self") => "&mut self.borrow_mut()",
                            (true, _) => "self", // the pointer itself
                        }
                        .to_string(),
                    ];
                    args.extend(Self::param_names(&w.function));
                    let _ = write!(
                        out.header,
                        "\n    {} {{\n        {ty}::{own}({})\n    }}\n",
                        sig.replace("(mut ", "(").replace(", mut ", ", "),
                        args.join(", ")
                    );
                }
                out.header.push_str("}\n");
            }
        }
    }

    fn type_decl(&self, dir: &str, module: &ir::Module, item: &Item, key: &Key, out: &mut Out) {
        let info = &self.types[key];
        let rust = info.rust.clone();
        let rust_mod = self.pkgs[dir].module.clone();
        let methods = Self::methods_of(item);
        let mut fields: Vec<(String, String, bool)> = Vec::new();
        match (item, &info.kind) {
            (Item::Class(c), Kind::Struct) => {
                let derive = if info.dynamic && info.clone {
                    "#[derive(Clone)]\n".to_string()
                } else if info.dynamic {
                    String::new()
                } else if info.default {
                    "#[derive(Debug, Clone, Default, PartialEq)]\n".to_string()
                } else {
                    "#[derive(Debug, Clone, PartialEq)]\n".to_string()
                };
                let _ = write!(
                    out.header,
                    "\n/// Go `type {} struct` ({}).\n{derive}pub struct {rust} {{\n",
                    escape_controls(&c.name),
                    escape_controls(&module.file)
                );
                let mut used = BTreeSet::new();
                for f in &c.fields {
                    let name =
                        names::unique(names::value(names::snake(&f.name)), |n| used.contains(n));
                    used.insert(name.clone());
                    let ty = self
                        .value_ty(&f.ty, dir)
                        .expect("declared structs have rule fields");
                    let _ = writeln!(out.header, "    pub {name}: {ty},");
                    let exported = f.name.chars().next().is_some_and(char::is_uppercase);
                    fields.push((f.name.clone(), name, exported));
                }
                out.header.push_str("}\n");
            }
            (Item::TypeAlias(t), Kind::Defined(inner)) => {
                let derive = match &t.ty {
                    Type::GoInt { .. } => {
                        "Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash"
                    }
                    Type::GoFloat { .. } => "Debug, Clone, Copy, Default, PartialEq, PartialOrd",
                    Type::Boolean => "Debug, Clone, Copy, Default, PartialEq, Eq, Hash",
                    Type::String => "Debug, Clone, Default, PartialEq, Eq, PartialOrd, Ord, Hash",
                    _ if info.dynamic && info.clone => "Clone",
                    _ if info.dynamic => "",
                    _ if info.default => "Debug, Clone, Default, PartialEq",
                    _ => "Debug, Clone, PartialEq",
                };
                let derive = if derive.is_empty() {
                    String::new()
                } else {
                    format!("#[derive({derive})]\n")
                };
                let _ = write!(
                    out.header,
                    "\n/// Go `type {} ...` ({}): a type of its own over its underlying type.\n{derive}pub struct {rust}(pub {inner});\n",
                    escape_controls(&t.name),
                    escape_controls(&module.file)
                );
            }
            _ => return,
        }
        if self.lent.contains(key) {
            let _ = write!(
                out.header,
                "\n// A method of `{rust}` that takes `this` may have one of the same value called: borrow it\n// only to read or write a field (`this.borrow().n`, `this.borrow_mut().n = 1`), never over\n// a call. Call such a method as `{rust}::name(&pointer, ..)`.\n"
            );
        }
        let keep: Vec<String> = methods
            .iter()
            .filter(|m| self.keeps_itself(key, m))
            .map(|m| format!("`{}`", escape_controls(&m.function.name)))
            .collect();
        if !keep.is_empty() {
            let _ = write!(
                out.header,
                "\n// {} of `{rust}` may put the pointer it is called on somewhere, so it takes `this`:\n// `this.clone()` is the same value, a new `go::Ptr` would be a copy. Call it as\n// `{rust}::name(&pointer, ..)`.\n",
                keep.join(", ")
            );
        }
        for m in Self::methods_of(item) {
            if !m.mutates_this && self.receiver(key, m) == "&mut self" {
                let _ = write!(
                    out.header,
                    "\n// Go's `{}` of `{rust}` has a value receiver: what it assigns in the value itself is its own\n// copy's (`t.n++` is `let mut n = self.n; n += 1;`). It changes only the slice or map its\n// copies share through `self`.\n",
                    escape_controls(&m.function.name)
                );
            }
        }
        // How `fmt` prints it: through `Error()` or `String()` when the
        // value has the method (a value receiver), else its fields.
        let has = |name: &str, value_receiver: bool| {
            methods.iter().any(|m| {
                m.function.name == name
                    && m.function.params.is_empty()
                    && (!value_receiver || !m.mutates_this)
            })
        };
        if info.printable {
            let inner = if matches!(info.kind, Kind::Struct) {
                let parts: Vec<String> = fields
                    .iter()
                    .map(|(go, rust, exported)| {
                        if *exported {
                            format!("({go:?}, go::v(&self.{rust}))")
                        } else {
                            format!("({go:?}, go::Value::plain(&self.{rust}))")
                        }
                    })
                    .collect();
                format!(
                    "go::V::strukt({:?}, vec![{}])",
                    info.go_name,
                    parts.join(", ")
                )
            } else {
                "go::v(&self.0)".to_string()
            };
            let value = if has("Error", true) {
                format!(
                    "go::V::stringer({:?}, {rust}::error(self), {inner})",
                    info.go_name
                )
            } else if has("String", true) {
                format!(
                    "go::V::stringer({:?}, {rust}::string(self), {inner})",
                    info.go_name
                )
            } else if matches!(info.kind, Kind::Struct) {
                inner
            } else {
                format!("go::V::named({:?}, {inner})", info.go_name)
            };
            let _ = write!(
                out.header,
                "\nimpl go::Value for {rust} {{\n    fn value(&self) -> go::V {{\n        {value}\n    }}\n\n    fn go_type() -> String {{\n        {:?}.into()\n    }}\n}}\n",
                info.go_name
            );
        }
        if has("Error", false) {
            let pointer = methods
                .iter()
                .any(|m| m.function.name == "Error" && m.mutates_this);
            let mut code = format!(
                "\nimpl go::errors::ErrorValue for {rust} {{\n    fn error(&self) -> String {{\n        {rust}::error(self)\n    }}\n"
            );
            if let Some(m) = methods.iter().find(|m| m.function.name == "Unwrap") {
                match m.function.returns {
                    Type::Error => {
                        let _ = write!(
                            code,
                            "\n    fn unwrap(&self) -> Option<go::Error> {{\n        {rust}::unwrap(self)\n    }}\n"
                        );
                    }
                    Type::GoSlice { .. } => {
                        let _ = write!(
                            code,
                            "\n    fn unwrap_all(&self) -> Vec<go::Error> {{\n        {rust}::unwrap(self)\n    }}\n"
                        );
                    }
                    _ => {}
                }
            }
            let _ = write!(
                code,
                "\n    fn type_name(&self) -> String {{\n        {:?}.into()\n    }}\n}}\n",
                format!("{}{}", if pointer { "*" } else { "" }, info.go_name)
            );
            out.header.push_str(&code);
        }
        // Methods: those of a trait the type implements in that trait's
        // block, with the trait's signature; the rest in `impl T`.
        let traits = self.impls.get(key).cloned().unwrap_or_default();
        // One that implements a shared interface has them all in `impl T`,
        // and the rules write its trait blocks (issue #104).
        let in_shared = self.in_shared.contains(key);
        if in_shared && !self.crowded.contains(key) {
            self.shared_impls(dir, key, item, &traits, out);
        }
        let mut used = BTreeSet::new();
        for m in methods {
            let name = names::unique(names::value(names::snake(&m.function.name)), |n| {
                used.contains(n)
            });
            used.insert(name.clone());
            let in_trait = traits.iter().find_map(|tk| {
                let Some(Item::Interface(i)) = self.items.get(tk) else {
                    return None;
                };
                let want = i
                    .methods
                    .iter()
                    .find(|w| w.function.name == m.function.name)?;
                let tinfo = &self.types[tk];
                if !matches!(tinfo.kind, Kind::Trait(_)) {
                    return None;
                }
                if in_shared {
                    let receiver = self.receiver(key, m);
                    let sig = self.signature(&want.function, &name, dir, Some(&receiver), "pub ");
                    return Some((rust.clone(), sig));
                }
                let receiver = self.trait_receiver(tk, &m.function.name);
                let sig = self.signature(&want.function, &name, dir, Some(receiver), "");
                Some((format!("{} for {rust}", self.path(tinfo, dir)), sig))
            });
            let (block, signature) = match in_trait {
                Some((block, sig)) => (block, sig),
                None => (
                    rust.clone(),
                    self.signature(
                        &m.function,
                        &name,
                        dir,
                        Some(&self.receiver(key, m)),
                        "pub ",
                    ),
                ),
            };
            out.slots.push(self.slot(
                &rust_mod,
                module,
                Some((rust.clone(), block)),
                name,
                format!("{}.{}", item.name(), m.function.name),
                SlotKind::Method,
                signature,
                &m.function.snippet,
                Some(&m.function),
                None,
            ));
        }
    }
}
