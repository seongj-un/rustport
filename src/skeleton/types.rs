//! TypeScript types to Rust types (`docs/convert.md` has the table).
//!
//! [`Types`] declares a Rust type for every interface, class and type alias
//! of the program, plus a named struct for every anonymous object type a
//! declaration or signature needs, and maps any [`ir::Type`] to Rust text in
//! one of three positions: an owned value (fields, returns), a parameter
//! (borrowed where the value is not `Copy`), or an argument of a function
//! type. A type it cannot map comes back as `Err(reason)`; the function
//! that needs it is then written whole by the model.

use std::cell::{RefCell, RefMut};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;
use std::task::{Context, Poll, Waker};

use super::json_reads::JsonTypes;
use super::names;
use crate::ir::{self, Item, Program, Type};
use crate::text::{cut, escape_controls};

mod circles;
mod refused;
mod traits;
pub use traits::FunctionForm;
mod unused;
#[cfg(test)]
pub(super) use circles::OWNED_NOTE;

/// A Rust type and what the code around it needs to know.
#[derive(Debug, Clone, PartialEq)]
pub enum RTy {
    F64,
    Bool,
    Str,
    Unit,
    Vec(Box<RTy>),
    /// `skip`: absent rather than `null` in JSON (`undefined`).
    Option(Box<RTy>, bool),
    /// `Box<T>`: a field that would otherwise hold its own type by value
    /// ([`Types::close_circles`]).
    Boxed(Box<RTy>),
    Map(Box<RTy>, Box<RTy>),
    Set(Box<RTy>),
    Tuple(Vec<RTy>),
    Named {
        path: String,
        /// The type arguments, which `path` has as text.
        args: Vec<RTy>,
        copy: bool,
        plain: bool,
        hashable: bool,
        /// A project class (a reference in JavaScript).
        class: bool,
    },
    /// An anonymous function type: argument types (already in argument
    /// form) and the owned return type.
    Fn(Vec<String>, String),
    /// An object of a class by an interface (`types/traits.rs`): `Rc<dyn
    /// Sink>`, with a `RefCell` when using it by the interface may change
    /// it.
    Trait {
        path: String,
        mutable: bool,
    },
    Regex,
    Json,
    Exception,
    /// A type parameter. It can be a key: a declaration that uses one so
    /// asks for a hashed type ([`Types::keyed`]).
    Param(String),
    /// Python `int`.
    I64,
    /// A Python number that is sometimes an `int`, sometimes a `float`:
    /// `py::Num`.
    Num,
    /// A Python value of mixed JSON-like kinds: `py::Value`.
    PyValue,
    /// `collections.Counter`: `py::Counter<K, V>`.
    Counter(Box<RTy>, Box<RTy>),
    /// `collections.defaultdict`: `py::DefaultDict<K, V>`.
    DefaultDict(Box<RTy>, Box<RTy>),
    /// A type of the Python runtime (`py::Path`, `py::csv::DictReader`).
    Runtime {
        path: String,
        copy: bool,
        plain: bool,
        hashable: bool,
        /// Reading it changes it (a reader): a parameter is `&mut`.
        stateful: bool,
    },
}

impl RTy {
    /// The owned form: struct fields, return values, collection elements.
    pub fn owned(&self) -> String {
        match self {
            RTy::I64 => "i64".into(),
            RTy::Num => "py::Num".into(),
            RTy::PyValue => "py::Value".into(),
            RTy::Counter(k, v) => format!("py::Counter<{}, {}>", k.owned(), v.owned()),
            RTy::DefaultDict(k, v) => format!("py::DefaultDict<{}, {}>", k.owned(), v.owned()),
            RTy::Runtime { path, .. } => path.clone(),
            RTy::F64 => "f64".into(),
            RTy::Bool => "bool".into(),
            RTy::Str => "String".into(),
            RTy::Unit => "()".into(),
            RTy::Vec(t) => format!("Vec<{}>", t.owned()),
            RTy::Option(t, _) => format!("Option<{}>", t.owned()),
            RTy::Boxed(t) => format!("Box<{}>", t.owned()),
            RTy::Map(k, v) => format!("IndexMap<{}, {}>", k.owned(), v.owned()),
            RTy::Set(t) => format!("IndexSet<{}>", t.owned()),
            RTy::Tuple(ts) => tuple(ts.iter().map(RTy::owned)),
            RTy::Named { path, .. } => path.clone(),
            RTy::Fn(args, ret) => format!("Rc<dyn Fn({}){}>", args.join(", "), arrow(ret)),
            RTy::Trait {
                path,
                mutable: false,
            } => format!("Rc<dyn {path}>"),
            RTy::Trait { path, .. } => format!("Rc<std::cell::RefCell<dyn {path}>>"),
            RTy::Regex => "regex::Regex".into(),
            RTy::Json => "serde_json::Value".into(),
            RTy::Exception => "Exception".into(),
            RTy::Param(name) => name.clone(),
        }
    }

    /// The parameter form: `Copy` values by value, the rest borrowed
    /// (`&mut` when the function changes it).
    pub fn param(&self, mutated: bool) -> String {
        if self.is_copy() {
            return self.owned();
        }
        match self {
            RTy::Runtime { path, stateful, .. } if *stateful => format!("&mut {path}"),
            RTy::Str if !mutated => "&str".into(),
            RTy::Vec(t) if !mutated => format!("&[{}]", t.owned()),
            RTy::Option(t, _) => format!("Option<{}>", t.param(mutated)),
            RTy::Boxed(t) => t.param(mutated),
            RTy::Fn(args, ret) => format!("&dyn Fn({}){}", args.join(", "), arrow(ret)),
            RTy::Trait { path, mutable } if mutated && *mutable => format!("&mut dyn {path}"),
            RTy::Trait { path, .. } => format!("&dyn {path}"),
            other if mutated => format!("&mut {}", other.owned()),
            other => format!("&{}", other.owned()),
        }
    }

    /// The form inside a function type: like a parameter.
    pub fn fn_arg(&self, mutated: bool) -> String {
        match self {
            RTy::Fn(..) | RTy::Trait { .. } => format!("&{}", self.owned()),
            other => other.param(mutated),
        }
    }

    pub fn is_copy(&self) -> bool {
        match self {
            RTy::F64 | RTy::Bool | RTy::Unit | RTy::I64 | RTy::Num => true,
            RTy::Named { copy, .. } | RTy::Runtime { copy, .. } => *copy,
            RTy::Option(t, _) => t.is_copy(),
            _ => false,
        }
    }

    /// Debug, PartialEq and Serialize can be derived for it.
    pub fn is_plain(&self) -> bool {
        match self {
            RTy::Fn(..)
            | RTy::Trait { .. }
            | RTy::Regex
            | RTy::Exception
            | RTy::DefaultDict(..) => false,
            RTy::Named { plain, args, .. } => *plain && args.iter().all(RTy::is_plain),
            RTy::Runtime { plain, .. } => *plain,
            RTy::Vec(t) | RTy::Set(t) | RTy::Option(t, _) | RTy::Boxed(t) => t.is_plain(),
            RTy::Map(k, v) | RTy::Counter(k, v) => k.is_plain() && v.is_plain(),
            RTy::Tuple(ts) => ts.iter().all(RTy::is_plain),
            _ => true,
        }
    }

    /// Usable as a map key or set element (Hash + Eq).
    pub fn is_hashable(&self) -> bool {
        match self {
            RTy::Str | RTy::Bool | RTy::I64 | RTy::Param(_) => true,
            RTy::Named { hashable, .. } | RTy::Runtime { hashable, .. } => *hashable,
            RTy::Tuple(ts) => ts.iter().all(RTy::is_hashable),
            _ => false,
        }
    }
}

fn tuple(parts: impl Iterator<Item = String>) -> String {
    let parts: Vec<String> = parts.collect();
    if parts.len() == 1 {
        format!("({},)", parts[0])
    } else {
        format!("({})", parts.join(", "))
    }
}

pub(super) fn arrow(ret: &str) -> String {
    if ret == "()" {
        String::new()
    } else {
        format!(" -> {ret}")
    }
}

/// What kind of Rust type a declaration became.
#[derive(Debug, Clone, PartialEq)]
pub enum DeclKind {
    /// A union of string literals: a `Copy` enum with `as_str`.
    LiteralEnum(Vec<String>),
    Struct,
    /// An interface that stands for objects of classes.
    Trait,
    /// A union of object types told apart by a literal field.
    Tagged,
    Alias,
    Class,
    ErrorClass,
    /// A Python `Enum`: a `Copy` enum with `name()` and, when every value
    /// is known, `value()`.
    Enum,
}

#[derive(Debug, Clone)]
pub struct Declared {
    pub module: String,
    pub name: String,
    pub kind: Option<DeclKind>,
    pub result: Option<Result<RTy, String>>,
}

/// A field of an object type after flattening intersections and named
/// interfaces. Its type is the program's own (or the caller's, in
/// [`Types::value`]), borrowed.
#[derive(Debug, Clone)]
struct FlatField<'a> {
    name: String,
    ty: &'a Type,
    optional: bool,
}

/// One struct field ready to print.
pub struct FieldCode {
    pub ts_name: String,
    pub rust_name: String,
    pub ty: RTy,
    /// `None` becomes an absent property rather than `null`.
    pub skip_none: bool,
    /// Left out of JSON (`#private` class fields).
    pub skip: bool,
}

/// A declaration of a module's header, printed by [`Decl::code`] once
/// every type is declared: which fields hold their own type, and what a
/// type on such a circle can derive, is known only then
/// ([`Types::close_circles`]).
pub struct Decl {
    /// The Rust name; empty for code that declares no type.
    name: String,
    type_params: Vec<String>,
    /// See [`Params::bounded`].
    bounded: Vec<String>,
    /// Debug, PartialEq and Serialize are derived.
    plain: bool,
    /// Deserialize is derived with them: JSON can give it ([`JsonTypes`]).
    reads: bool,
    body: DeclBody,
}

enum DeclBody {
    /// Code that nothing found later changes.
    Text(String),
    /// `pub type`.
    Alias(RTy),
    /// An alias that names itself: a struct around its type.
    Wrapper {
        /// The name in the program.
        of: String,
        ty: RTy,
    },
    Struct {
        fields: Vec<FieldCode>,
        /// See [`struct_code`].
        sequence: bool,
        /// A variant of `Exception` holds it.
        error: bool,
    },
    Tagged {
        tag: String,
        variants: Vec<Variant>,
        tag_enum: Option<LiteralEnum>,
    },
}

/// A variant of a tagged union.
struct Variant {
    name: String,
    /// The tag's value: all strings, all booleans or all numbers.
    value: serde_json::Value,
    /// How many of the fields come before the tag in the source.
    tag_at: usize,
    fields: Vec<FieldCode>,
}

/// A declared string-literal enum, as another declaration names it.
struct LiteralEnum {
    path: String,
    /// The variant of each value (see [`literal_variants`]).
    variants: BTreeMap<String, String>,
}

impl Decl {
    /// The Rust code; `python`: the program is Python.
    pub fn code(&self, python: bool) -> String {
        let (bounded, generics) = (generics(&self.bounded), generics(&self.type_params));
        let params = (bounded.as_str(), generics.as_str());
        let derived = (self.plain, self.reads);
        match &self.body {
            DeclBody::Text(code) => code.clone(),
            DeclBody::Alias(target) => {
                format!("pub type {}{generics} = {};\n", self.name, target.owned())
            }
            DeclBody::Wrapper { of, ty } => {
                wrapper_code(&self.name, params, of, ty, derived, python)
            }
            DeclBody::Struct {
                fields,
                sequence,
                error,
            } => struct_code(
                &self.name,
                params,
                &self.type_params,
                fields,
                derived,
                python || *error,
                *sequence,
            ),
            DeclBody::Tagged {
                tag,
                variants,
                tag_enum,
            } => tagged_code(
                &self.name,
                params,
                &self.type_params,
                tag,
                variants,
                derived,
                tag_enum.as_ref(),
            ),
        }
    }
}

/// The type parameters something uses, in the order they were met, and
/// whether each is a key there.
type Met = Vec<(String, bool)>;

/// What a declaration asks of the type parameter `name`.
fn bounded(name: &str, keyed: bool) -> String {
    match keyed {
        true => format!("{name}: Eq + std::hash::Hash"),
        false => name.to_string(),
    }
}

/// The type parameters of a declaration in Rust.
#[derive(Default)]
struct Params {
    names: Vec<String>,
    /// With what the declaration asks of each (`K: Eq + std::hash::Hash`).
    bounded: Vec<String>,
}

/// `<K, V>`, or nothing without type parameters.
fn generics(params: &[String]) -> String {
    if params.is_empty() {
        String::new()
    } else {
        format!("<{}>", params.join(", "))
    }
}

pub struct Types<'p> {
    program: &'p Program,
    /// [`Program::items_by_name`].
    items: BTreeMap<(&'p str, &'p str), (&'p str, &'p Item)>,
    /// Where the chain of aliases an alias starts ends, by (file, name):
    /// filled by [`Pass::alias_end`], one walk for a whole chain.
    alias_ends: BTreeMap<(&'p str, &'p str), AliasEnd<'p>>,
    /// The aliases, by (file, name), whose type names the alias again
    /// with no struct or enum in between
    /// ([`circles::aliases_of_themselves`]).
    of_themselves: BTreeSet<(&'p str, &'p str)>,
    /// The program is Python (`py::` runtime types, `int` as `i64`).
    pub python: bool,
    /// A `JSON.parse` result becomes one of the program's types: which of
    /// them derive `Deserialize` (issue #189).
    pub(super) json: Option<Rc<JsonTypes<'p>>>,
    /// The reads it leaves out for a reason of the rules' own, for the notes.
    pub json_notes: Vec<String>,
    /// TypeScript file to Rust module.
    pub modules: BTreeMap<String, String>,
    /// (file, TypeScript name) of every interface, class and type alias.
    pub declared: BTreeMap<(String, String), Declared>,
    /// Type declarations to print, per Rust module, in creation order.
    pub decls: BTreeMap<String, Vec<Decl>>,
    /// Rust type names in use, per module.
    taken: BTreeSet<(String, String)>,
    /// The numbers given to the type names of each Rust module.
    numbers: names::Numbers<String>,
    /// Anonymous object and union types already declared: module and key
    /// to path, with the type parameters each uses.
    anon: BTreeMap<(String, String), (RTy, Met)>,
    /// What they took of `unnamed_most`.
    unnamed_bytes: usize,
    /// The bytes they may take: [`UNNAMED_BYTES`] unless nothing is built.
    pub unnamed_most: usize,
    /// The bytes of what they are made of and the names of their places
    /// ([`UNNAMED_TEXT`]), the refused ones included.
    unnamed_text: usize,
    /// The bytes that may take: [`UNNAMED_TEXT`] but in a test.
    pub(super) unnamed_text_most: usize,
    /// Why one did not fit: no other is written after it.
    unnamed_full: Option<String>,
    /// The types in the members of the traits: a trait is refused with each
    /// ([`Types::refused_to_take_back`]).
    trait_names: Vec<traits::TraitName>,
    /// What the inherited fields took of [`INHERITED_BYTES`].
    inherited_bytes: usize,
    /// What the struct of an error class is without, by (module, Rust
    /// name): one field above it that the rules cannot type does not refuse
    /// the class (issue #388).
    pub left_out: BTreeMap<(String, String), LeftOut>,
    /// A refused declaration named an unnamed type of its own first
    /// ([`Types::refused_to_take_back`]).
    left_behind: bool,
    /// Error classes: (module, Rust name), in program order.
    pub error_classes: Vec<(String, String)>,
    /// Fields of every class struct, for constructors written by rules.
    pub class_fields: BTreeMap<(String, String), Vec<ClassField>>,
    /// Python classes that extend a runtime class: (module, Rust name) to
    /// the runtime type in their `base` field.
    pub runtime_bases: BTreeMap<(String, String), RTy>,
    /// A partial conversion's core: field names in ASCII
    /// ([`names::ascii`]).
    pub ascii_fields: bool,
    /// The structs with type parameters no field uses: (module, Rust name)
    /// to the name of the `PhantomData` field for them
    /// ([`Types::close_unused_params`]).
    pub phantoms: BTreeMap<(String, String), String>,
    /// The type parameters used as keys ([`keyed_params`]).
    keyed: BTreeSet<TypeParamOf<'p>>,
    /// The type parameters whose Rust name is another one, by (Rust
    /// module, name in the source) ([`Types::name_params`]).
    param_names: BTreeMap<(String, String), String>,
    /// Every type parameter, by (Rust module, name in the source).
    params: BTreeSet<(String, String)>,
    /// The types that hold themselves and the fields that got a `Box` for
    /// it, one line per circle, for the notes.
    pub boxed: Vec<String>,
    /// How many types the deepest value has inside each other
    /// ([`circles::Held::depth`]).
    pub depth: usize,
}

/// A type parameter of a generic type: (file, item, parameter).
type TypeParamOf<'p> = (&'p str, &'p str, &'p str);

/// The type parameters whose values are keys of a map or elements of a
/// set somewhere in their class (a field, or the signature of a method),
/// interface or alias: `K` of `class Cache(Generic[K, V])` with a `dict[K,
/// V]` in it, `K` of `class Registry<K>` with a `Map<K, number>`, and `A`
/// of a class that holds a `Cache[A, int]`. Rust hashes those, so the
/// struct and its `impl` ask for `Eq + Hash`.
fn keyed_params(program: &Program) -> BTreeSet<TypeParamOf<'_>> {
    /// What one type says about its own parameters.
    #[derive(Default)]
    struct Uses<'p> {
        keys: BTreeSet<&'p str>,
        /// (file, item, position) of another item's parameter that one of
        /// these stands for.
        passed: BTreeSet<((&'p str, &'p str, usize), &'p str)>,
    }
    /// Adds what `ty` says to `uses` and gives the parameters that are
    /// hashed where `ty` itself is. Each type is read once: read once more
    /// as a key, every level of `Cell[Cell[Cell[T]]]` doubled the work.
    fn walk<'p>(ty: &'p Type, uses: &mut Uses<'p>) -> BTreeSet<&'p str> {
        match ty {
            Type::TypeParam { name } => return BTreeSet::from([name.as_str()]),
            Type::Tuple { elements } => {
                return elements.iter().flat_map(|t| walk(t, uses)).collect();
            }
            Type::Map { key, value }
            | Type::Record { key, value }
            | Type::Counter { key, value }
            | Type::DefaultDict { key, value } => {
                let keys = walk(key, uses);
                uses.keys.extend(keys);
                walk(value, uses);
            }
            Type::Set { element } => {
                let keys = walk(element, uses);
                uses.keys.extend(keys);
            }
            Type::Array { element } | Type::Generator { element } => {
                walk(element, uses);
            }
            Type::Union { types } | Type::Intersection { types } => {
                for t in types {
                    walk(t, uses);
                }
            }
            Type::Object { fields } => {
                for f in fields {
                    walk(&f.ty, uses);
                }
            }
            Type::Function {
                params, returns, ..
            } => {
                for p in params {
                    walk(&p.ty, uses);
                }
                walk(returns, uses);
            }
            Type::Named { name, file, args } => {
                let mut inside = BTreeSet::new();
                for (i, arg) in args.iter().enumerate() {
                    let target = (file.as_str(), name.as_str(), i);
                    let params = walk(arg, uses);
                    uses.passed.extend(params.iter().map(|p| (target, *p)));
                    inside.extend(params);
                }
                return inside;
            }
            _ => {}
        }
        BTreeSet::new()
    }
    // The place of each parameter, by its item.
    let mut params: BTreeMap<(&str, &str), BTreeMap<&str, usize>> = BTreeMap::new();
    let mut passed: BTreeMap<(&str, &str, usize), Vec<TypeParamOf>> = BTreeMap::new();
    let mut work: Vec<TypeParamOf> = Vec::new();
    for module in &program.modules {
        for item in &module.items {
            let (names, types): (&[String], Vec<&Type>) = match item {
                Item::Class(c) => {
                    let functions = c.constructor.iter();
                    let functions = functions.chain(c.methods.iter().map(|m| &m.function));
                    let signatures =
                        functions.flat_map(|f| f.params.iter().map(|p| &p.ty).chain([&f.returns]));
                    let fields = c.fields.iter().map(|f| &f.ty);
                    (&c.type_params, fields.chain(signatures).collect())
                }
                Item::TypeAlias(a) => (&a.type_params, vec![&a.ty]),
                Item::Interface(i) => (&i.type_params, i.fields.iter().map(|f| &f.ty).collect()),
                _ => continue,
            };
            if names.is_empty() {
                continue;
            }
            let owner = (module.file.as_str(), item.name());
            let places = params.entry(owner).or_default();
            for (i, name) in names.iter().enumerate() {
                places.entry(name).or_insert(i);
            }
            let mut uses = Uses::default();
            for ty in types {
                walk(ty, &mut uses);
            }
            work.extend(uses.keys.iter().map(|p| (owner.0, owner.1, *p)));
            for (target, p) in uses.passed {
                let own = (owner.0, owner.1, p);
                passed.entry(target).or_default().push(own);
            }
        }
    }
    let mut keyed = BTreeSet::new();
    while let Some(param) = work.pop() {
        let (file, item, name) = param;
        let position = params
            .get(&(file, item))
            .and_then(|places| places.get(name).copied());
        // A method's own type parameter is not its class's.
        let Some(position) = position else { continue };
        if keyed.insert(param) {
            work.extend(passed.remove(&(file, item, position)).unwrap_or_default());
        }
    }
    keyed
}

/// A class field for constructors the rules write.
#[derive(Debug, Clone)]
pub struct ClassField {
    /// The name in the source.
    pub ts_name: String,
    pub rust_name: String,
    pub ty: RTy,
    pub first: FirstValue,
    /// One of the `name` and `message` fields an error class inherits.
    pub builtin: bool,
    /// Only a project class above says it ([`Types::left_out`]).
    pub above: bool,
}

/// What gives a field its first value in a class without a constructor.
#[derive(Debug, Clone)]
pub enum FirstValue {
    /// The initializer as written.
    Written(Option<String>),
    /// The constructor an error class inherits (issue #388).
    Above,
    /// Classes of one line say the field differently, and which of the
    /// values it has is not known here.
    Unclear,
}

/// The project classes the error class `class` extends, the nearest first,
/// each with its file. `item` finds an item by its file and name.
pub(super) fn classes_above<'a>(
    class: &'a ir::Class,
    item: impl Fn(&str, &str) -> Option<&'a Item>,
) -> Vec<(&'a str, &'a ir::Class)> {
    let mut above: Vec<(&str, &ir::Class)> = Vec::new();
    // A class cannot extend itself; the count ends a broken input.
    while above.len() < class.error_chain.len() {
        let below = above.last().map_or(class, |(_, c)| c);
        let Some(Type::Named { name, file, .. }) = &below.extends else {
            break;
        };
        let Some(Item::Class(parent)) = item(file, name) else {
            break;
        };
        above.push((file, parent));
    }
    above
}

fn is_dataclass(class: &ir::Class) -> bool {
    class.decorators.iter().any(|d| d == "dataclass")
}

/// Python: whether `@dataclass` made the constructor of `class` (the
/// frontend gives it the class's own snippet).
pub(super) fn made_by_dataclass(class: &ir::Class) -> bool {
    is_dataclass(class)
        && (class.constructor.as_ref()).is_some_and(|c| c.snippet.source == class.snippet.source)
}

/// The class above the error class `class` that the program does not have,
/// when its line ends in one after the `found` ones: the core of a partial
/// conversion may leave out the module.
pub(super) fn missing_above(class: &ir::Class, found: usize) -> Option<&str> {
    // The class itself and the language's own are not among the found.
    let missing = class.error_chain.get(found + 1)?;
    (found + 2 < class.error_chain.len()).then_some(missing)
}

/// Why nobody has read what the constructor of `class` takes, one of its
/// own or the one it inherits from the classes `above` it, the nearest
/// first.
pub(super) fn constructor_unknown(
    class: &ir::Class,
    above: &[(&str, &ir::Class)],
) -> Option<String> {
    let mut line = std::iter::once(class).chain(above.iter().map(|(_, c)| *c));
    let Some(by) = line.find(|c| c.constructor.is_some()) else {
        let missing = cut(missing_above(class, above.len())?, CAUSE);
        return Some(format!("상위 클래스 {missing}을(를) 찾지 못함"));
    };
    // The generated `__init__` takes the fields of the dataclasses above it
    // first, and the IR has only its own.
    let taken = |f: &ir::ClassField| !f.is_static && !f.class_value;
    let takes = |c: &&ir::Class| is_dataclass(c) && c.fields.iter().any(taken);
    let more = made_by_dataclass(by).then(|| line.find(takes)).flatten()?;
    Some(format!(
        "dataclass {}의 __init__은 상위 dataclass {}의 필드도 받음",
        cut(&by.name, CAUSE),
        cut(&more.name, CAUSE)
    ))
}

/// Python: whether the constructor `init` of an error class calls the one
/// of a project class above it: any `X.__init__(..)` but that of `root`,
/// the exception of the standard library the line ends in.
fn calls_init_above(init: &ir::Function, root: &str) -> bool {
    let mut parts: Vec<&str> = init.snippet.source.split(".__init__(").collect();
    parts.pop();
    let named = |c: char| c.is_alphanumeric() || c == '_';
    (parts.iter()).any(|before| before.rsplit(|c| !named(c)).next() != Some(root))
}

/// Python: the fields that start as the value of a class of `line`, an
/// exception class and those above it, where a class below that one says the
/// value again (`status_code = 400`), each with the value nearest to the
/// first class.
pub(super) fn values_said_again<'a>(line: &[&'a ir::Class]) -> Vec<(&'a str, &'a str)> {
    let mut said = HashSet::new();
    let mut again = Vec::new();
    for (at, by) in line.iter().enumerate() {
        for field in &by.fields {
            let sets = |c: &&ir::Class| {
                (c.fields.iter())
                    .any(|f| f.class_value && f.name == field.name && !of_one_class(c, f, true))
            };
            if (field.is_static || field.class_value)
                && !field.mutated
                && said.insert(field.name.as_str())
                && line[at + 1..].iter().any(sets)
                && let Some(value) = &field.initializer
            {
                again.push((field.name.as_str(), value.as_str()));
            }
        }
    }
    again
}

/// Whether the field is one of `class` alone, which a class that extends it
/// may have beside its own of that name: `#code`, and Python's `__code`.
fn of_one_class(class: &ir::Class, field: &ir::ClassField, python: bool) -> bool {
    field.private
        && match python {
            true => field.name.starts_with("__") && !field.name.ends_with("__"),
            false => (class.snippet.source).contains(&format!("#{}", field.name)),
        }
}

/// The fields of the classes above it that the struct of an error class is
/// without.
#[derive(Debug, Default)]
pub struct LeftOut {
    /// The first 20, each with the reason.
    pub first: Vec<(String, String)>,
    pub count: usize,
}

impl LeftOut {
    fn add(&mut self, name: &str, reason: String) {
        self.count += 1;
        if self.first.len() < 20 {
            (self.first).push((cut(name, CAUSE), cut(&reason, CAUSE)));
        }
    }
}

/// A field of the struct of a class, with what the classes of its line say
/// of it ([`Pass::fields_of`]).
struct Given<'c> {
    /// The place in the line of the class that says it last: 0 is the class
    /// itself.
    at: usize,
    field: &'c ir::ClassField,
    /// A class below that one has another field of the name.
    hidden: bool,
    /// A class above that one has a field of the name too.
    again: bool,
}

/// Type names a declaration may not take: Rust's prelude (types, variants
/// and traits), the names every module header imports (`Rc`, `IndexMap`,
/// `IndexSet`, `Exception`) and the runtime's error type.
pub(super) const RESERVED_TYPE_NAMES: &[&str] = &[
    "Self",
    "Option",
    "Some",
    "None",
    "Result",
    "Ok",
    "Err",
    "Vec",
    "String",
    "Box",
    "Clone",
    "Copy",
    "Send",
    "Sync",
    "Sized",
    "Unpin",
    "Drop",
    "Fn",
    "FnMut",
    "FnOnce",
    "ToOwned",
    "ToString",
    "Iterator",
    "IntoIterator",
    "DoubleEndedIterator",
    "ExactSizeIterator",
    "Extend",
    "FromIterator",
    "AsRef",
    "AsMut",
    "Into",
    "From",
    "TryFrom",
    "TryInto",
    "Default",
    "Eq",
    "PartialEq",
    "Ord",
    "PartialOrd",
    "Rc",
    "IndexMap",
    "IndexSet",
    "Exception",
    "JsError",
];

/// How many bytes of code the unnamed types of a program may take in the
/// headers of a crate. They are written out at every place, so an interface
/// that holds the next one in two fields doubles them per interface: 18
/// interfaces took more than 2 GB (issue #137). What is past the limit is
/// refused with the reason.
///
/// It is what `cargo check` takes of most shapes: rustc holds up to 2 MiB
/// per KB of structs, and a build may hold 2 GiB ([`crate::sandbox`]). With
/// 8 MiB a skeleton within the limit failed there (issue #170: from about 1
/// MB on with fields of one letter). Structs read from JSON and fields of a
/// type parameter take more and can still fail within it (docs/convert.md).
pub(super) const UNNAMED_BYTES: usize = 768 << 10;

/// The same for the survey of a partial conversion, which no compiler
/// reads: the types of a whole project, of which the functions chosen later
/// take a few to their crate.
pub(super) const SURVEY_UNNAMED_BYTES: usize = 8 << 20;

/// How many bytes the texts may take that tell the unnamed types of a
/// program apart, what each is made of and the name of its place
/// ([`PLACE_HELD`]). The rules hold them while the code can be short: a
/// field of 2000 string literals is `String`. In a chain of 240 interfaces,
/// 27 KB of source, they took 2 GB (review of PR #399). What the types of
/// the largest known public program are made of is 13 MB.
pub(super) const UNNAMED_TEXT: usize = 64 << 20;

/// How often the name of a place is held while the type at it is read: in
/// its key, as the name of the type, among the names in use, in front of the
/// names of the places inside it. A chain of long names holds little else.
pub(super) const PLACE_HELD: usize = 8;

/// The least bytes a field takes in a variant of a tagged union:
/// `        x: f64,` and the end of the line, with a type parameter for the
/// type.
const VARIANT_FIELD: usize = "        x: T,\n".len();

/// How many bytes of Rust the fields that error classes inherit may take in
/// a program. Each class has all the fields of those above it: 2,000 fields
/// and as many classes below them, 74 KB, were 156 MB (issue #388). What is
/// past the limit is left out with the reason.
pub(super) const INHERITED_BYTES: usize = 4 << 20;

/// How many parts the fields of one intersection may be read from, itself
/// included.
pub(super) const INTERSECTION_PARTS: usize = 4096;

/// The tag field of a tagged union and, per member, its tag values, how
/// many fields come before the tag, and the fields without it.
type TaggedMembers<'a> = (String, Vec<TaggedMember<'a>>);
type TaggedMember<'a> = (Vec<&'a serde_json::Value>, usize, Vec<FlatField<'a>>);

/// Where a chain of aliases of aliases (`type A = B; type B = C; ...`)
/// ends.
#[derive(Clone, Copy)]
enum AliasEnd<'p> {
    /// The first type on the chain that is not the name of another alias,
    /// and the (file, name) of the alias it is the type of.
    Type(&'p Type, (&'p str, &'p str)),
    /// The chain comes back to the alias of this name.
    Circle(&'p str),
}

/// What a step of a [`Pass`] stops for: [`Pass::run`] does it and then
/// continues the step.
enum Wanted<'c> {
    /// The declaration of the item (file, name).
    Declaration(String, String),
    /// The Rust type of the item (file, name): the first step of
    /// [`Types::resolve`].
    Item(String, String),
    /// The Rust type of a type ([`Pass::value`]'s arguments), borrowed
    /// for the whole call. A copy here was held while the types
    /// inside it were found: a type nested a hundred deep was held a
    /// hundred times over, each copy with all that is inside its
    /// level (review of PR #122).
    Value {
        ty: &'c Type,
        file: String,
        module: String,
        hint: String,
    },
}

impl<'p> Types<'p> {
    /// [`classes_above`] by the names of the program.
    pub fn above(&self, class: &'p ir::Class) -> Vec<(&'p str, &'p ir::Class)> {
        classes_above(class, |file, name| {
            self.items.get(&(file, name)).map(|(_, item)| *item)
        })
    }

    pub fn new(program: &'p Program, modules: BTreeMap<String, String>) -> Types<'p> {
        let mut types = Types {
            program,
            items: program.items_by_name(),
            alias_ends: BTreeMap::new(),
            of_themselves: circles::aliases_of_themselves(program),
            python: program.lang == "python",
            json: None,
            json_notes: Vec::new(),
            modules,
            declared: BTreeMap::new(),
            decls: BTreeMap::new(),
            taken: BTreeSet::new(),
            numbers: names::Numbers::default(),
            anon: BTreeMap::new(),
            unnamed_bytes: 0,
            unnamed_most: UNNAMED_BYTES,
            unnamed_text: 0,
            unnamed_text_most: UNNAMED_TEXT,
            unnamed_full: None,
            trait_names: Vec::new(),
            inherited_bytes: 0,
            left_out: BTreeMap::new(),
            left_behind: false,
            error_classes: Vec::new(),
            class_fields: BTreeMap::new(),
            runtime_bases: BTreeMap::new(),
            ascii_fields: false,
            phantoms: BTreeMap::new(),
            keyed: keyed_params(program),
            param_names: BTreeMap::new(),
            params: BTreeSet::new(),
            boxed: Vec::new(),
            depth: 0,
        };
        for module in &program.modules {
            let rust_mod = types.modules[&module.file].clone();
            for item in &module.items {
                if !item.is_type() {
                    continue;
                }
                let name = types.claim(&rust_mod, names::pascal(item.name()));
                types.declared.insert(
                    (module.file.clone(), item.name().to_string()),
                    Declared {
                        module: rust_mod.clone(),
                        name,
                        kind: None,
                        result: None,
                    },
                );
            }
        }
        types.name_params();
        let mut notes = Vec::new();
        let json = {
            let pass = Pass::new(&mut types);
            let tag = |members: &'p [Type]| pass.other_tag(members);
            JsonTypes::of(program, &tag, &mut notes)
        };
        types.json = json.map(Rc::new);
        types.json_notes = notes;
        types
    }

    /// Finds the Rust names of the type parameters. One keeps its own name
    /// unless that is another thing in Rust: a name the generated code
    /// uses (`String = TypeVar("String")` made the `String` of every text
    /// field the parameter), the Rust name of a type the source calls
    /// something else (`T` next to `class _T`), or one in lower case,
    /// which may be a keyword, a primitive type or a crate (`type`, `str`,
    /// `serde`). A type of the same name in the source is hidden there too.
    fn name_params(&mut self) {
        let mut params: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
        // `class T[T]`: `impl<T> T<T>` would be one of the parameter.
        let mut of_itself: BTreeSet<(&str, &str)> = BTreeSet::new();
        for module in &self.program.modules {
            for item in &module.items {
                let names = match item {
                    Item::Interface(i) => &i.type_params,
                    Item::TypeAlias(a) => &a.type_params,
                    Item::Class(c) => &c.type_params,
                    Item::Enum(_) | Item::Function(_) | Item::Const(_) => continue,
                };
                let rust_mod = self.modules[&module.file].as_str();
                let of_module = params.entry(rust_mod).or_default();
                of_module.extend(names.iter().map(String::as_str));
                if names.iter().any(|name| name == item.name()) {
                    of_itself.insert((rust_mod, item.name()));
                }
            }
        }
        let renamed: BTreeSet<(&str, &str)> = (self.declared.iter())
            .filter(|((_, name), declared)| declared.name != *name)
            .map(|(_, declared)| (declared.module.as_str(), declared.name.as_str()))
            .collect();
        for (module, names) in params {
            for &name in &names {
                // Not a name: the text of an expression, whose type is
                // refused.
                if !names::is_word(name) {
                    continue;
                }
                self.params.insert((module.to_string(), name.to_string()));
                let mut rust = name.to_string();
                if RESERVED_TYPE_NAMES.contains(&name)
                    || renamed.contains(&(module, name))
                    || of_itself.contains(&(module, name))
                    || name.starts_with(char::is_lowercase)
                {
                    let wanted = names::pascal(name);
                    rust = self.numbers.unique(wanted, module.to_string(), |n| {
                        RESERVED_TYPE_NAMES.contains(&n)
                            || names.contains(n)
                            || self.taken.contains(&(module.to_string(), n.to_string()))
                    });
                    let key = (module.to_string(), name.to_string());
                    self.param_names.insert(key, rust.clone());
                }
                // No unnamed type gets the name later.
                self.taken.insert((module.to_string(), rust));
            }
        }
    }

    /// The Rust name of a type parameter in the code of `module`.
    pub fn param_name(&self, module: &str, param: &str) -> String {
        let key = (module.to_string(), param.to_string());
        self.param_names
            .get(&key)
            .cloned()
            .unwrap_or_else(|| param.to_string())
    }

    /// Reserves a type name in a module, adding a number when it is taken
    /// or when it would hide a name the generated code relies on (Rust's
    /// prelude, the module header's imports): a TypeScript `type Result`
    /// becomes `Result2`, and `Result<T, Exception>` keeps meaning Rust's.
    pub fn claim(&mut self, module: &str, name: String) -> String {
        let name = self.numbers.unique(name, module.to_string(), |n| {
            RESERVED_TYPE_NAMES.contains(&n)
                || self.taken.contains(&(module.to_string(), n.to_string()))
        });
        self.taken.insert((module.to_string(), name.clone()));
        name
    }

    /// Whether the type parameter `param` of the type `name` of `file` is a
    /// key somewhere in it, which its `impl` has to say.
    pub fn keyed(&self, file: &str, name: &str, param: &str) -> bool {
        self.keyed.contains(&(file, name, param))
    }

    /// The names of the aliases that became a struct around their type.
    pub fn wrappers(&self) -> BTreeSet<String> {
        (self.decls.values().flatten())
            .filter(|decl| matches!(decl.body, DeclBody::Wrapper { .. }))
            .map(|decl| decl.name.clone())
            .collect()
    }

    /// Declares every interface, class and alias (in program order), again
    /// without the refused ones when one of them left something behind
    /// ([`Types::refused_to_take_back`]), with a use for every type
    /// parameter ([`Types::close_unused_params`]) and the traits
    /// ([`Types::close_traits`]), then puts a `Box` where one would hold
    /// itself by value ([`Types::close_circles`]).
    pub fn declare_all(&mut self) {
        self.declare_within(refused::ROUNDS);
    }

    /// [`Types::declare_all`]; past `rounds` times again every type left is
    /// refused.
    pub(super) fn declare_within(&mut self, rounds: usize) {
        let mut ordered = Vec::new();
        for module in &self.program.modules {
            for item in &module.items {
                if item.is_type() {
                    ordered.push((module.file.clone(), item.name().to_string()));
                }
            }
        }
        for round in 0.. {
            for key in &ordered {
                let _ = self.resolve(&key.0, &key.1);
            }
            let mut written = self.close_unused_params();
            written.extend(self.close_traits());
            let Some(mut refused) = self.refused_to_take_back(written) else {
                break;
            };
            if round >= rounds {
                self.refuse_the_rest(&mut refused, rounds);
            }
            self.start_over(refused);
        }
        self.close_circles();
    }

    /// The Rust type of a declared item, declaring it on first use.
    pub fn resolve(&mut self, file: &str, name: &str) -> Result<RTy, String> {
        Pass::new(self).run(Wanted::Item(file.to_string(), name.to_string()))
    }

    /// The owned Rust type of `ty` as used in `module` (of TypeScript file
    /// `file`); `hint` names anonymous object types declared on the way.
    pub fn value<'c>(
        &mut self,
        ty: &'c Type,
        file: &str,
        module: &str,
        hint: &str,
    ) -> Result<RTy, String>
    where
        'p: 'c,
    {
        Pass::new(self).run(Wanted::Value {
            ty,
            file: file.to_string(),
            module: module.to_string(),
            hint: hint.to_string(),
        })
    }
}

/// A step of a [`Pass`] that [`Pass::run`] can put aside and continue.
type Step<'w> = Pin<Box<dyn Future<Output = ()> + 'w>>;

/// One call of [`Types::resolve`] or [`Types::value`] at work.
///
/// A declaration that names a type with no declaration yet needs that one
/// first, and that one may need a third; and the type of a field may hold
/// another type whose fields are written out in its place (an interface
/// in an intersection or a union), which holds another. A program can
/// chain thousands of types either way, so none of this may go down the
/// stack (it ran out near a thousand declarations). The functions below
/// are `async` for one reason: [`Pass::resolve`] and [`Pass::value`] stop
/// where they need a declaration or the type of a part, and
/// [`Pass::run`], a loop over the list of steps begun, does that step and
/// continues the stopped one where it was. However many types hold each
/// other, the stack holds one step; what still takes a level of stack
/// per level is going through one type as it was read (printing it,
/// for one), and the reader of the intermediate representation stops
/// at 128 levels of JSON. The order of everything a step does (names
/// claimed, declarations printed) is the order of the calls as
/// written. Nothing here waits for anything outside: no executor, no
/// I/O.
///
/// `'c` is how long the type [`Types::value`] was called with lives;
/// the program's types (`'p`) live at least as long.
struct Pass<'t, 'p, 'c> {
    types: RefCell<&'t mut Types<'p>>,
    python: bool,
    /// What the step that just stopped waits for.
    wanted: RefCell<Option<Wanted<'c>>>,
    /// The type the step that just ended found (`Wanted::Value`,
    /// `Wanted::Item`), for the step that waited for it.
    found: RefCell<Option<Result<RTy, String>>>,
    /// The unnamed types being written out, by what they are made of, to
    /// the name each was given: one map for this call and one more per
    /// declaration of a named item in progress, the innermost last. See
    /// [`Pass::unnamed`].
    unnamed: RefCell<Vec<BTreeMap<String, String>>>,
    /// Per map of `unnamed`, whether a name was claimed for an unnamed
    /// type there.
    named_one: RefCell<Vec<bool>>,
    /// The type parameters met, each once and by its Rust name: one list
    /// for this call, one more per declaration of a named item in progress
    /// and per unnamed type being written out, the innermost last. An
    /// unnamed type has no parameters in the source; in Rust it declares
    /// those its fields use ([`Pass::params_met`]).
    met: RefCell<Vec<Met>>,
}

impl<'t, 'p: 'c, 'c> Pass<'t, 'p, 'c> {
    fn new(types: &'t mut Types<'p>) -> Pass<'t, 'p, 'c> {
        Pass {
            python: types.python,
            types: RefCell::new(types),
            wanted: RefCell::new(None),
            found: RefCell::new(None),
            unnamed: RefCell::new(vec![BTreeMap::new()]),
            named_one: RefCell::new(vec![false]),
            met: RefCell::new(vec![Vec::new()]),
        }
    }

    /// The types being built. Never held across an `.await`: the
    /// step that runs in between borrows them too.
    fn t(&self) -> RefMut<'_, &'t mut Types<'p>> {
        self.types.borrow_mut()
    }

    /// The declaration a `Named` type refers to ([`Program::item`]).
    fn item(&self, file: &str, name: &str) -> Option<&'p Item> {
        self.t().items.get(&(file, name)).map(|(_, item)| *item)
    }

    /// Does `first` and everything it waits for. `open` is the work list:
    /// the steps begun and not ended, each waiting for the one after it.
    /// A chain of n types is n entries of this list, not n levels of the
    /// stack.
    fn run(&self, first: Wanted<'c>) -> Result<RTy, String> {
        let mut open: Vec<Step<'_>> = vec![self.step(first)];
        let mut context = Context::from_waker(Waker::noop());
        while let Some(step) = open.last_mut() {
            if step.as_mut().poll(&mut context).is_ready() {
                open.pop();
            } else {
                let wanted = self
                    .wanted
                    .take()
                    .expect("a step stops only in `wait`, which says what for");
                open.push(self.step(wanted));
            }
        }
        self.found.take().expect("the first step leaves a type")
    }

    /// The step that does what another one waits for.
    fn step(&self, wanted: Wanted<'c>) -> Step<'_> {
        match wanted {
            Wanted::Declaration(file, name) => Box::pin(self.declare(file, name)),
            Wanted::Item(file, name) => Box::pin(async move {
                let found = self.resolve(&file, &name).await;
                self.found.replace(Some(found));
            }),
            Wanted::Value {
                ty,
                file,
                module,
                hint,
            } => Box::pin(async move {
                let found = self.value_of(ty, &file, &module, &hint).await;
                self.found.replace(Some(found));
            }),
        }
    }

    /// Stops this step until [`Pass::run`] has done `wanted`.
    async fn wait(&self, wanted: Wanted<'c>) {
        self.wanted.replace(Some(wanted));
        let mut asked = false;
        std::future::poll_fn(|_| {
            if asked {
                Poll::Ready(())
            } else {
                asked = true;
                Poll::Pending
            }
        })
        .await;
    }

    /// The Rust type of a declared item. One that has no declaration yet
    /// (not even one in progress) is declared first, by [`Pass::run`]:
    /// this step stops here until then.
    async fn resolve(&self, file: &str, name: &str) -> Result<RTy, String> {
        let key = (file.to_string(), name.to_string());
        let declared = self.t().declared.get(&key).cloned();
        let Some(declared) = declared else {
            return Err(format!("선언을 찾지 못한 타입 {name}"));
        };
        if let Some(result) = declared.result {
            return result;
        }
        self.wait(Wanted::Declaration(key.0.clone(), key.1.clone()))
            .await;
        self.t().declared[&key]
            .result
            .clone()
            .expect("`run` declared it")
    }

    /// Whether an unnamed type made of `parts` is being written out right
    /// now in the innermost declaration of a named item in progress (or
    /// in this call, when none is): the name it was given.
    ///
    /// Such a type holds itself and cannot be written out. No declaration
    /// that began between the two is still in progress (it would have a
    /// map of its own, and through one the type does end: `interface X {
    /// f: { a: X } }` met through another `{ a: X }` is two structs, the
    /// second closing on `X`). So the way from the first to the second
    /// went only through what the type is made of, and the second is
    /// read as the first was: it gets to a third, unless a field off
    /// that way stops it before. The caller refuses it like a field of a
    /// type the rules cannot move, and the declaration with it, which then
    /// leaves nothing behind ([`Types::refused_to_take_back`]).
    fn unnamed(&self, parts: &str) -> Option<String> {
        self.unnamed
            .borrow()
            .last()
            .and_then(|begun| begun.get(parts).cloned())
    }

    /// Notes that the unnamed type made of `parts` is being written out
    /// as `name` ([`Pass::unnamed`]).
    fn begin_unnamed(&self, parts: &str, name: &str) {
        let mut all = self.unnamed.borrow_mut();
        let begun = all.last_mut().expect("one map per call");
        begun.insert(parts.to_string(), name.to_string());
        self.met.borrow_mut().push(Vec::new());
    }

    /// Notes that it is done, and gives the type parameters it uses.
    fn end_unnamed(&self, parts: &str) -> Met {
        let mut all = self.unnamed.borrow_mut();
        all.last_mut().expect("one map per call").remove(parts);
        self.met.borrow_mut().pop().expect("one list per type")
    }

    /// The type parameters of the unnamed type being written out, once its
    /// fields have been read: those they use, in the order they were met.
    /// One it left out would be a name of nothing in it (E0425), one it
    /// does not use an error of its own (E0392), and a key without what
    /// [`bounded`] asks one too (E0369).
    fn params_met(&self) -> Params {
        let all = self.met.borrow();
        let met = all.last().expect("one list per call");
        Params {
            names: met.iter().map(|(name, _)| name.clone()).collect(),
            bounded: met
                .iter()
                .map(|(name, keyed)| bounded(name, *keyed))
                .collect(),
        }
    }

    /// Notes that what is being read uses the type parameters `used`.
    fn meet_params(&self, used: &[(String, bool)]) {
        let mut all = self.met.borrow_mut();
        let met = all.last_mut().expect("one list per call");
        for (name, keyed) in used {
            match met.iter_mut().find(|(known, _)| known == name) {
                Some((_, known)) => *known |= keyed,
                None => met.push((name.clone(), *keyed)),
            }
        }
    }

    /// Notes that the type parameters in `ty`, which has been read, are
    /// hashed: `ty` is a key.
    fn meet_keys(&self, ty: &RTy) {
        let mut all = self.met.borrow_mut();
        let met = all.last_mut().expect("one list per call");
        let mut open = vec![ty];
        while let Some(ty) = open.pop() {
            match ty {
                RTy::Param(name) => {
                    if let Some((_, keyed)) = met.iter_mut().find(|(known, _)| known == name) {
                        *keyed = true;
                    }
                }
                RTy::Named { args, .. } | RTy::Tuple(args) => open.extend(args),
                _ => {}
            }
        }
    }

    /// The name of the unnamed type at the place `hint`.
    fn claim_unnamed(&self, module: &str, hint: &str) -> String {
        *self.named_one.borrow_mut().last_mut().expect("one per map") = true;
        self.t().claim(module, names::pascal(hint))
    }

    /// Whether an unnamed type of `bytes` bytes of code fits in what is left
    /// of `unnamed_most`; `Err` with the reason when not, and for every
    /// one after it. Those are not even read: each interface of a long chain
    /// went down the whole of it to find that nothing fits (issue #170).
    fn unnamed_fits(&self, bytes: usize) -> Result<(), String> {
        let mut types = self.t();
        if types.unnamed_full.is_none() && types.unnamed_bytes + bytes > types.unnamed_most {
            types.unnamed_full = Some(format!(
                "이름 없는 타입이 너무 많습니다(코드로 {}KiB까지). 타입에 이름을 지으면 한 번만 씁니다",
                types.unnamed_most >> 10
            ));
        }
        types.unnamed_full.clone().map_or(Ok(()), Err)
    }

    /// Counts the unnamed type made of `parts` at the place `hint` against
    /// [`UNNAMED_TEXT`], before what is inside it is read; `Err` with the
    /// reason when it does not fit, and for every one after it.
    fn hold_unnamed(&self, parts: &str, hint: &str) -> Result<(), String> {
        {
            let mut types = self.t();
            types.unnamed_text += parts.len() + PLACE_HELD * hint.len();
            if types.unnamed_full.is_none() && types.unnamed_text > types.unnamed_text_most {
                types.unnamed_full = Some(format!(
                    "이름 없는 타입이 너무 많습니다(구성과 자리 이름의 메모리로 {}MiB까지). 타입에 이름을 지으면 한 번만 씁니다",
                    types.unnamed_text_most >> 20
                ));
            }
        }
        self.unnamed_fits(0)
    }

    /// Why the object type `ty` at the place `hint` is refused before its
    /// fields are read: no unnamed type fits any more, and none at a place
    /// of this name was written, which `ty` could be. To read the fields of
    /// a large type at every place only to refuse it took the square of the
    /// program (review of PR #399).
    fn unnamed_left_out(&self, ty: &Type, module: &str, hint: &str) -> Option<String> {
        let types = self.t();
        let reason = types.unnamed_full.as_ref()?;
        if let Type::Intersection { types } = ty
            && !(types.iter()).all(|t| {
                matches!(
                    t,
                    Type::Object { .. } | Type::Intersection { .. } | Type::Named { .. }
                )
            })
        {
            // Not an object, which is a reason of its own.
            return None;
        }
        let place = format!("struct:{hint}:");
        let written = (types.anon)
            .range((module.to_string(), place.clone())..)
            .next()
            .is_some_and(|((m, text), _)| m == module && text.starts_with(&place));
        (!written).then(|| reason.clone())
    }

    /// Declares one item (the first time [`Pass::resolve`] meets it).
    async fn declare(&self, file: String, name: String) {
        let key = (file, name);
        let (file, name) = (key.0.as_str(), key.1.as_str());
        let declared = self.t().declared[&key].clone();
        let item = self.item(file, name).expect("declared items exist");
        // Recursive types refer to themselves while being declared: assume
        // an ordinary struct until the declaration is done.
        let provisional = RTy::Named {
            path: declared.name.clone(),
            args: Vec::new(),
            copy: false,
            plain: true,
            hashable: false,
            class: matches!(item, Item::Class(_)),
        };
        self.t().declared.get_mut(&key).expect("present").result = Some(Ok(provisional));
        self.unnamed.borrow_mut().push(BTreeMap::new());
        self.named_one.borrow_mut().push(false);
        self.met.borrow_mut().push(Vec::new());
        let module = declared.module.clone();
        let rust_name = declared.name.clone();
        let (kind, result) = match item {
            // Its parameters go into the crate as they are read, and
            // `class A(Generic["a\nb"])` gives the text of any expression.
            item if !params_are_names(item) => (
                DeclKind::Struct,
                Err("Rust 이름으로 쓸 수 없는 타입 매개변수가 있습니다".into()),
            ),
            Item::Interface(ir::Interface {
                name,
                objects: Some(objects),
                ..
            }) if objects.refused.is_some() => (
                DeclKind::Trait,
                Err(format!(
                    "interface {name}: 클래스의 객체를 담지만 규칙으로 옮길 수 없는 쓰임이 있음({})",
                    objects.refused.as_deref().unwrap_or_default()
                )),
            ),
            Item::Interface(i) if i.objects.is_some() => {
                (DeclKind::Trait, traits::value_type(i, rust_name.clone()))
            }
            Item::Interface(i) => {
                let fields = i
                    .fields
                    .iter()
                    .map(|f| FlatField {
                        name: f.name.clone(),
                        ty: &f.ty,
                        optional: f.optional,
                    })
                    .collect();
                let params = self.params(&module, file, &i.name, &i.type_params);
                let r = self
                    .declare_struct(&module, &rust_name, Some(params), fields, file)
                    .await;
                (DeclKind::Struct, r)
            }
            Item::TypeAlias(a) => self.declare_alias(&module, &rust_name, a, file).await,
            Item::Class(c) => {
                let kind = if c.error_chain.is_empty() {
                    DeclKind::Class
                } else {
                    DeclKind::ErrorClass
                };
                (kind, self.declare_class(&module, &rust_name, c, file).await)
            }
            Item::Enum(e) => (
                DeclKind::Enum,
                Ok(self.declare_enum(&module, &rust_name, e)),
            ),
            Item::Function(_) | Item::Const(_) => {
                unreachable!("not declared as types")
            }
        };
        self.unnamed.borrow_mut().pop();
        self.met.borrow_mut().pop();
        let named_one = self.named_one.borrow_mut().pop() == Some(true);
        let mut types = self.t();
        types.left_behind |= named_one && result.is_err();
        let entry = types.declared.get_mut(&key).expect("present");
        entry.kind = Some(kind);
        entry.result = Some(result);
    }

    /// Adds the declaration of an unnamed type, with the type parameters it
    /// met, to the header of `module` if its code fits ([`UNNAMED_BYTES`]).
    /// Counted as it is written, not by what the type is made of: a union of
    /// two interfaces is made of two names and writes all of their fields
    /// once per value of the tag, and an object is made of all that is
    /// inside it and writes only its own fields (issue #170).
    fn push_unnamed(
        &self,
        module: &str,
        name: &str,
        plain: bool,
        reads: bool,
        body: DeclBody,
    ) -> Result<Params, String> {
        let params = self.params_met();
        let decl = Decl {
            name: name.to_string(),
            type_params: params.names.clone(),
            bounded: params.bounded.clone(),
            plain,
            reads,
            body,
        };
        let bytes = decl.code(self.python).len();
        self.unnamed_fits(bytes)?;
        let mut types = self.t();
        types.unnamed_bytes += bytes;
        types
            .decls
            .entry(module.to_string())
            .or_default()
            .push(decl);
        Ok(params)
    }

    /// Adds a declaration to the header of `module`.
    fn push_decl(
        &self,
        module: &str,
        name: &str,
        params: &Params,
        plain: bool,
        reads: bool,
        body: DeclBody,
    ) {
        self.t()
            .decls
            .entry(module.to_string())
            .or_default()
            .push(Decl {
                name: name.to_string(),
                type_params: params.names.clone(),
                bounded: params.bounded.clone(),
                plain,
                reads,
                body,
            });
    }

    /// The type parameters of the item `name` of `file` in the code of
    /// `module`.
    fn params(&self, module: &str, file: &str, name: &str, params: &[String]) -> Params {
        let types = self.t();
        let names: Vec<String> = (params.iter())
            .map(|p| types.param_name(module, p))
            .collect();
        let bounded = (params.iter().zip(&names))
            .map(|(param, rust)| bounded(rust, types.keyed(file, name, param)))
            .collect();
        Params { names, bounded }
    }

    /// Adds code that is on no circle: an enum without data, the `impl`
    /// blocks of a class.
    fn push_text(&self, module: &str, code: String) {
        let none = Params::default();
        self.push_decl(module, "", &none, true, false, DeclBody::Text(code));
    }

    async fn declare_alias(
        &self,
        module: &str,
        rust_name: &str,
        alias: &'c ir::TypeAlias,
        file: &str,
    ) -> (DeclKind, Result<RTy, String>) {
        let params = self.params(module, file, &alias.name, &alias.type_params);
        let generics = generics(&params.names);
        let path = format!("{rust_name}{generics}");
        // A union of string literals is an enum.
        if let Some(values) = string_literals(&alias.ty) {
            let reads = self.t().json.is_some();
            let code = literal_enum_code(rust_name, &values, self.python, reads);
            self.push_text(module, code);
            return (
                DeclKind::LiteralEnum(values),
                Ok(RTy::Named {
                    path,
                    args: Vec::new(),
                    copy: true,
                    plain: true,
                    hashable: true,
                    class: false,
                }),
            );
        }
        let refused = |reason: String| {
            (
                DeclKind::Alias,
                Err(on_the_way(&format!("타입 {}", alias.name), &reason)),
            )
        };
        // An object type, or an intersection of object types, is a struct.
        match self.object_fields(&alias.ty) {
            Ok(Some(fields)) => {
                let r = self
                    .declare_struct(module, rust_name, Some(params), fields, file)
                    .await;
                return (DeclKind::Struct, r);
            }
            Ok(None) => {}
            Err(reason) => return refused(reason),
        }
        if let Type::Union { types } = &alias.ty
            && !types
                .iter()
                .any(|t| matches!(t, Type::Null | Type::Undefined))
        {
            match self.union_members(types) {
                Ok(Some(members)) => {
                    let r = self
                        .declare_tagged(module, rust_name, Some(params), members, file)
                        .await;
                    return (DeclKind::Tagged, r);
                }
                Ok(None) => {}
                Err(reason) => return refused(reason),
            }
        }
        match self.value(&alias.ty, file, module, rust_name).await {
            Ok(target) => {
                let plain = target.is_plain();
                let key = (file, alias.name.as_str());
                if self.t().of_themselves.contains(&key) {
                    let body = DeclBody::Wrapper {
                        of: alias.name.clone(),
                        ty: target,
                    };
                    let reads = self.json_holds(&alias.ty);
                    self.push_decl(module, rust_name, &params, plain, reads, body);
                    let wrapper = RTy::Named {
                        path,
                        args: Vec::new(),
                        copy: false,
                        plain,
                        hashable: false,
                        class: false,
                    };
                    return (DeclKind::Struct, Ok(wrapper));
                }
                let named = match &target {
                    RTy::Named {
                        copy,
                        hashable,
                        class,
                        ..
                    } => RTy::Named {
                        path,
                        args: Vec::new(),
                        copy: *copy,
                        plain,
                        hashable: *hashable,
                        class: *class,
                    },
                    other => RTy::Named {
                        path,
                        args: Vec::new(),
                        copy: other.is_copy(),
                        plain,
                        hashable: self.is_key(other),
                        class: false,
                    },
                };
                self.push_decl(
                    module,
                    rust_name,
                    &params,
                    plain,
                    false,
                    DeclBody::Alias(target),
                );
                (DeclKind::Alias, Ok(named))
            }
            Err(reason) => refused(reason),
        }
    }

    /// Where the chain of aliases that `alias` (the item `key`) starts
    /// ends: `type A = B; type B = C; type C = { .. }` ends for all three
    /// at C's object type. One walk answers for every alias on the chain,
    /// so a chain of n aliases is read n times in all, not n times each.
    fn alias_end(&self, key: (&'p str, &'p str), alias: &'p ir::TypeAlias) -> AliasEnd<'p> {
        let mut walked = Vec::new();
        let mut on_walk = BTreeSet::new();
        let (mut key, mut alias) = (key, alias);
        let end = loop {
            let known = self.t().alias_ends.get(&key).copied();
            if let Some(end) = known {
                break end;
            }
            if !on_walk.insert(key) {
                break AliasEnd::Circle(key.1);
            }
            walked.push(key);
            let next = match &alias.ty {
                Type::Named { name, file, args } if args.is_empty() => {
                    self.t().items.get(&(file.as_str(), name.as_str())).copied()
                }
                _ => None,
            };
            match next {
                Some((file, Item::TypeAlias(next))) if next.type_params.is_empty() => {
                    (key, alias) = ((file, next.name.as_str()), next);
                }
                _ => break AliasEnd::Type(&alias.ty, key),
            }
        };
        let mut types = self.t();
        for key in walked {
            types.alias_ends.insert(key, end);
        }
        end
    }

    /// The fields of an object type, an intersection of object types or a
    /// named interface or object alias; `None` for anything else. An
    /// alias that names itself, straight or through other aliases and
    /// intersections, has no fields to give: `Err` with the reason (the
    /// rules used to follow it until the stack ran out).
    ///
    /// A loop over the parts still to read, not a function calling itself
    /// per alias: a chain of aliases is as long as the program makes it.
    ///
    /// A field of a later part of an intersection replaces an earlier one of
    /// its name. So the parts are read from the last one, and what was met
    /// before is done: a field of that name, and a whole alias or interface.
    /// Read again at every place, `type A = B & C`, where both hold the same
    /// next alias, took twice as many parts per level (issue #137), and an
    /// interface of 1000 fields named 4000 times took 63 s (issue #170).
    fn object_fields<'a>(&self, ty: &'a Type) -> Result<Option<Vec<FlatField<'a>>>, String>
    where
        'p: 'a,
    {
        enum Part<'a, 'p> {
            Read(&'a Type),
            /// The type of this alias has been read.
            Left((&'p str, &'p str)),
        }
        // From the last to the first.
        let mut all: Vec<FlatField<'a>> = Vec::new();
        let mut names = BTreeSet::new();
        // An object type alone is taken as it is.
        let mut merging = false;
        let mut inside = BTreeSet::new();
        let mut done = BTreeSet::new();
        let mut parts = vec![Part::Read(ty)];
        let mut read = 0;
        while let Some(part) = parts.pop() {
            let ty = match part {
                Part::Read(ty) => {
                    read += 1;
                    if read > INTERSECTION_PARTS {
                        return Err(format!(
                            "교차 타입 하나가 읽는 타입이 너무 많습니다({INTERSECTION_PARTS}개까지)"
                        ));
                    }
                    ty
                }
                Part::Left(alias) => {
                    inside.remove(&alias);
                    done.insert(alias);
                    continue;
                }
            };
            let fields: &[ir::Field] = match ty {
                Type::Object { fields } => fields,
                Type::Intersection { types } => {
                    merging = true;
                    parts.extend(types.iter().map(Part::Read));
                    continue;
                }
                Type::Named { name, file, args } if args.is_empty() => {
                    let item = self.t().items.get(&(file.as_str(), name.as_str())).copied();
                    match item {
                        Some((file, Item::Interface(i)))
                            if i.type_params.is_empty() && i.objects.is_none() =>
                        {
                            if !done.insert((file, i.name.as_str())) {
                                continue;
                            }
                            &i.fields
                        }
                        Some((file, Item::TypeAlias(a))) if a.type_params.is_empty() => {
                            let circle = |name: &str| format!("자기 자신을 가리키는 별칭 {name}");
                            match self.alias_end((file, a.name.as_str()), a) {
                                AliasEnd::Circle(name) => return Err(circle(name)),
                                AliasEnd::Type(_, last) if done.contains(&last) => continue,
                                AliasEnd::Type(ty, last) => {
                                    if !inside.insert(last) {
                                        return Err(circle(last.1));
                                    }
                                    parts.push(Part::Left(last));
                                    parts.push(Part::Read(ty));
                                    continue;
                                }
                            }
                        }
                        _ => return Ok(None),
                    }
                }
                _ => return Ok(None),
            };
            for field in fields.iter().rev() {
                if merging && !names.insert(field.name.as_str()) {
                    continue;
                }
                all.push(FlatField {
                    name: field.name.clone(),
                    ty: &field.ty,
                    optional: field.optional,
                });
            }
        }
        all.reverse();
        Ok(Some(all))
    }

    /// Whether every value of a TypeScript type is a number: `number`, a
    /// literal, a union of them (an `enum` too) or an alias of one.
    fn is_number(&self, ty: &Type) -> bool {
        let mut parts = vec![ty];
        let mut seen = BTreeSet::new();
        let mut found = false;
        while let Some(part) = parts.pop() {
            match part {
                Type::Number => found = true,
                Type::Literal { value } if value.is_number() => found = true,
                Type::Union { types } => parts.extend(types),
                Type::Named { name, file, .. } => match self.item(file, name) {
                    // An alias met before has been read: `Low | Mid`, where
                    // `Mid` holds `Low` too.
                    Some(Item::TypeAlias(alias)) => {
                        if seen.insert((file, name)) {
                            parts.push(&alias.ty);
                        }
                    }
                    _ => return false,
                },
                _ => return false,
            }
        }
        found
    }

    /// The members of a union of object types with a field whose literal
    /// values tell them apart: (field, members as (values, other fields)).
    fn union_members<'a>(
        &self,
        types: impl IntoIterator<Item = &'a Type>,
    ) -> Result<Option<TaggedMembers<'a>>, String>
    where
        'p: 'a,
    {
        let mut members: Vec<Vec<FlatField<'a>>> = Vec::new();
        for ty in types {
            match self.object_fields(ty)? {
                Some(fields) => members.push(fields),
                None => return Ok(None),
            }
        }
        if members.len() < 2 {
            return Ok(None);
        }
        // A string first: next to one, `ok: true` is a field like any other.
        let kinds = [
            serde_json::Value::is_string,
            serde_json::Value::is_boolean,
            serde_json::Value::is_number,
        ];
        for kind in kinds {
            'field: for candidate in &members[0] {
                let tag = &candidate.name;
                let mut seen = BTreeSet::new();
                let mut out = Vec::new();
                for fields in &members {
                    let at = fields.iter().position(|f| f.name == *tag && !f.optional);
                    let Some(at) = at else {
                        continue 'field;
                    };
                    let Some(values) = literals(fields[at].ty, kind) else {
                        continue 'field;
                    };
                    for v in &values {
                        if !seen.insert(v.to_string()) {
                            continue 'field;
                        }
                    }
                    let rest = fields.iter().filter(|f| f.name != *tag).cloned().collect();
                    out.push((values, at, rest));
                }
                return Ok(Some((tag.clone(), out)));
            }
        }
        Ok(None)
    }

    /// The field that tells the object types of a union apart when its values
    /// are no strings: `ok` of `{ ok: true; .. } | { ok: false; .. }`.
    fn other_tag<'a>(&self, types: &'a [Type]) -> Option<String>
    where
        'p: 'a,
    {
        let there = |t: &&Type| !matches!(t, Type::Null | Type::Undefined | Type::Void);
        let (tag, members) = self.union_members(types.iter().filter(there)).ok()??;
        let mut values = members.iter().flat_map(|(values, _, _)| values);
        values.any(|value| !value.is_string()).then_some(tag)
    }

    async fn fields_code(
        &self,
        fields: &[FlatField<'c>],
        file: &str,
        module: &str,
        owner: &str,
    ) -> Result<Vec<FieldCode>, String> {
        let mut out: Vec<FieldCode> = Vec::new();
        let (mut taken, mut numbers) = (HashSet::new(), names::Numbers::default());
        for f in fields {
            let hint = format!("{owner}{}", names::pascal(&f.name));
            let ty = self
                .value(f.ty, file, module, &hint)
                .await
                .map_err(|reason| on_the_way(&format!("필드 {}", f.name), &reason))?;
            let (ty, skip_none) = match ty {
                RTy::Option(inner, skip) => {
                    (RTy::Option(inner, skip || f.optional), skip || f.optional)
                }
                other if f.optional => (RTy::Option(Box::new(other), true), true),
                other => (other, false),
            };
            // `process` gives `process_` (and a serde rename): the checks
            // read a bare `process` in a macro call as `std::process`.
            let name = names::value(names::snake(&f.name));
            let name = if self.t().ascii_fields {
                names::ascii(name)
            } else {
                name
            };
            let rust_name = numbers.unique(name, (), |n| taken.contains(n));
            taken.insert(rust_name.clone());
            out.push(FieldCode {
                ts_name: f.name.clone(),
                rust_name,
                ty,
                skip_none,
                skip: false,
            });
        }
        Ok(out)
    }

    /// `params`: those of a named item, `None` for an unnamed type
    /// ([`Pass::params_met`]).
    async fn declare_struct(
        &self,
        module: &str,
        rust_name: &str,
        params: Option<Params>,
        fields: Vec<FlatField<'c>>,
        file: &str,
    ) -> Result<RTy, String> {
        let reads = self.json_gives(&fields);
        let fields = self.fields_code(&fields, file, module, rust_name).await?;
        let plain = fields.iter().all(|f| f.ty.is_plain());
        let body = DeclBody::Struct {
            fields,
            sequence: false,
            error: false,
        };
        let params = match params {
            Some(params) => {
                self.push_decl(module, rust_name, &params, plain, reads, body);
                params
            }
            None => self.push_unnamed(module, rust_name, plain, reads, body)?,
        };
        Ok(RTy::Named {
            path: format!("{rust_name}{}", generics(&params.names)),
            args: params.names.into_iter().map(RTy::Param).collect(),
            copy: false,
            plain,
            hashable: false,
            class: false,
        })
    }

    /// `params`: see [`Pass::declare_struct`].
    async fn declare_tagged(
        &self,
        module: &str,
        rust_name: &str,
        params: Option<Params>,
        (tag, members): TaggedMembers<'c>,
        file: &str,
    ) -> Result<RTy, String> {
        if params.is_none() {
            // Every value of the tag writes the fields again, so a union far
            // past the limit is refused before it is made.
            let fields = (members.iter()).map(|(values, _, fields)| values.len() * fields.len());
            self.unnamed_fits(fields.sum::<usize>() * VARIANT_FIELD)?;
        }
        let mut variants: Vec<Variant> = Vec::new();
        for (values, tag_at, fields) in &members {
            for value in values {
                let name = names::unique(variant_name(value), |n| {
                    variants.iter().any(|v| v.name == n)
                });
                let hint = format!("{rust_name}{name}");
                let fields = self.fields_code(fields, file, module, &hint).await?;
                variants.push(Variant {
                    name,
                    value: (*value).clone(),
                    tag_at: *tag_at,
                    fields,
                });
            }
        }
        let plain = variants
            .iter()
            .all(|v| v.fields.iter().all(|f| f.ty.is_plain()));
        let reads = members.iter().all(|(_, _, fields)| self.json_gives(fields));
        // The type of a string tag: a declared string-literal enum with
        // exactly these values, else a string.
        let strings: Option<Vec<String>> = (variants.iter())
            .map(|v| v.value.as_str().map(str::to_string))
            .collect();
        let tag_enum = strings.and_then(|values| self.literal_enum_with(&values, module));
        let body = DeclBody::Tagged {
            tag,
            variants,
            tag_enum,
        };
        let params = match params {
            Some(params) => {
                self.push_decl(module, rust_name, &params, plain, reads, body);
                params
            }
            None => self.push_unnamed(module, rust_name, plain, reads, body)?,
        };
        Ok(RTy::Named {
            path: format!("{rust_name}{}", generics(&params.names)),
            args: params.names.into_iter().map(RTy::Param).collect(),
            copy: false,
            plain,
            hashable: false,
            class: false,
        })
    }

    /// Whether a struct with these fields derives `Deserialize`: the
    /// program reads JSON into its types, and JSON can give each field.
    fn json_gives<'a>(&self, fields: &[FlatField<'a>]) -> bool
    where
        'p: 'a,
    {
        let any = self.t().json.is_some();
        any && fields.iter().all(|f| self.json_holds(f.ty))
    }

    /// Whether the program reads JSON into its types, and it can give `ty`.
    fn json_holds<'a>(&self, ty: &'a Type) -> bool
    where
        'p: 'a,
    {
        // The types are not borrowed while a union is looked at.
        let json = self.t().json.clone();
        let tag = |members: &'a [Type]| self.other_tag(members);
        json.is_some_and(|json| json.holds(ty, &tag))
    }

    /// A declared string-literal enum with exactly `values`, in any order.
    fn literal_enum_with(&self, values: &[String], from_module: &str) -> Option<LiteralEnum> {
        let wanted: BTreeSet<&String> = values.iter().collect();
        let types = self.t();
        for ((file, name), declared) in &types.declared {
            let Some((_, Item::TypeAlias(alias))) =
                types.items.get(&(file.as_str(), name.as_str()))
            else {
                continue;
            };
            let Some(alias_values) = string_literals(&alias.ty) else {
                continue;
            };
            if alias.type_params.is_empty()
                && alias_values.iter().collect::<BTreeSet<_>>() == wanted
            {
                let path = if declared.module == from_module {
                    declared.name.clone()
                } else {
                    format!("crate::{}::{}", declared.module, declared.name)
                };
                let variants = literal_variants(&alias_values);
                return Some(LiteralEnum {
                    path,
                    variants: alias_values.into_iter().zip(variants).collect(),
                });
            }
        }
        None
    }

    async fn declare_class(
        &self,
        module: &str,
        rust_name: &str,
        class: &'c ir::Class,
        file: &str,
    ) -> Result<RTy, String> {
        // A Python class that extends a runtime class (`class
        // CliParser(argparse.ArgumentParser)`) wraps it: a `base` field the
        // struct derefs to.
        let mut runtime_base = None;
        if let Some(base) = &class.extends
            && class.error_chain.is_empty()
        {
            match base {
                Type::Runtime { .. } if self.python => {
                    let mapped = self
                        .value(base, file, module, rust_name)
                        .await
                        .map_err(|e| format!("클래스 {}: 상위 클래스: {e}", class.name))?;
                    runtime_base = Some(mapped);
                }
                _ => {
                    return Err(format!(
                        "클래스 {}: 오류 클래스가 아닌 클래스의 상속은 지원하지 않습니다",
                        class.name
                    ));
                }
            }
        }
        // Python class attributes with a literal value become associated
        // constants (`Shop.currency` is `Shop::CURRENCY`); TypeScript
        // static fields, and other class attributes, are refused. One the
        // program changes is state of the module (`Gen::class_state`), and
        // one that an object may have of its own is a field as well.
        let mut consts = Vec::new();
        let none = |f: &ir::ClassField| f.class_value && f.initializer.as_deref() == Some("None");
        for field in (class.fields.iter())
            .filter(|f| (f.is_static || f.class_value) && !f.mutated && !none(f))
        {
            match python_class_const(field).filter(|_| self.python) {
                Some(line) if field.class_value => consts.push(class_value(field, &line)),
                Some(line) => consts.push(line),
                None => {
                    return Err(format!(
                        "클래스 {}: 정적 필드 {}는 지원하지 않습니다",
                        class.name, field.name
                    ));
                }
            }
        }
        // `Exception` holds every error class in a variant and has no type
        // parameters of its own: `Failure(crate::a::Failure)` for a `class
        // Failure<T> extends Error` is E0107 in `src/thrown.rs`, and the
        // whole crate fails (issue #226).
        // A class that extends one has its fields and takes its arguments.
        let mut line = vec![class];
        line.extend(
            classes_above(class, |file, name| self.item(file, name))
                .iter()
                .map(|(_, c)| *c),
        );
        for above in line.iter().take(class.error_chain.len()) {
            if !above.type_params.is_empty() {
                let whose = if std::ptr::eq(*above, class) {
                    String::new()
                } else {
                    format!("상위 클래스 {}: ", above.name)
                };
                return Err(format!(
                    "클래스 {}: {whose}타입 매개변수가 있는 오류 클래스는 지원하지 않습니다",
                    class.name
                ));
            }
        }
        let mut left_out = LeftOut::default();
        let mut held = Vec::new();
        for given in self.fields_of(&line, &mut left_out) {
            let f = given.field;
            match given.at {
                0 => held.push(given),
                _ => match self.holds_above(f, file, module, rust_name).await {
                    Ok(()) => held.push(given),
                    Err(reason) => left_out.add(&f.name, reason),
                },
            }
        }
        let params = self.params(module, file, &class.name, &class.type_params);
        let (bounded, generics) = (generics(&params.bounded), generics(&params.names));
        let mut flat = Vec::new();
        // Python's `str(exc)` is the message; JavaScript errors also have
        // `name`.
        let inherited: &[&str] = if self.python {
            &["message"]
        } else {
            &["name", "message"]
        };
        let mut firsts = Vec::new();
        let inherits =
            class.constructor.is_none() && line[1..].iter().any(|c| c.constructor.is_some());
        if !class.error_chain.is_empty() {
            for &name in inherited {
                if !held.iter().any(|given| given.field.name == name) {
                    flat.push(FlatField {
                        name: name.into(),
                        ty: &Type::String,
                        optional: false,
                    });
                    firsts.push(match inherits {
                        true => FirstValue::Above,
                        false => FirstValue::Written(None),
                    });
                }
            }
        }
        for given in &held {
            let (at, f) = (given.at, given.field);
            flat.push(FlatField {
                name: f.name.clone(),
                ty: &f.ty,
                optional: f.optional,
            });
            let init = &f.initializer;
            // A class attribute of Python hides the one above it, but not
            // what an `__init__` sets. In TypeScript the value written last
            // counts, and `code: number` without one may clear the field,
            // as the program is compiled. An inherited constructor sets
            // `name` and `message` without a word of them.
            let again = given.again || inherits && inherited.contains(&f.name.as_str());
            let again = again && (init.is_none() || self.python && inherits);
            // The `message` of an exception is what it was made with, not
            // what its class says.
            let own_message = f.class_value && inherited.contains(&f.name.as_str());
            firsts.push(if given.hidden || own_message {
                FirstValue::Unclear
            } else if at > 0 && inherits {
                FirstValue::Above
            } else if again {
                FirstValue::Unclear
            } else {
                FirstValue::Written(init.clone())
            });
        }
        let mut fields = self.fields_code(&flat, file, module, rust_name).await?;
        // Only `#name` fields are private at run time; TypeScript's
        // `private` keyword is erased, and JSON.stringify prints those.
        // The IR marks both as private; the class source tells them apart.
        let builtins = fields.len() - held.len();
        for (field, given) in fields[builtins..].iter_mut().zip(&held) {
            let f = given.field;
            if given.at == 0 && none(f) && matches!(field.ty, RTy::Option(..)) {
                let name = names::screaming(&f.name);
                let line = format!("    pub const {name}: {} = None;", field.ty.owned());
                consts.push(class_value(f, &line));
            }
            field.skip =
                f.private && (line[given.at].snippet.source).contains(&format!("#{}", f.name));
        }
        let mut above: Vec<bool> = vec![false; builtins];
        above.extend(held.iter().map(|given| given.at > 0));
        if let Some(base) = &runtime_base {
            let rust_name = names::unique("base".to_string(), |n| {
                fields.iter().any(|f| f.rust_name == n)
            });
            fields.insert(
                0,
                FieldCode {
                    ts_name: "(base class)".into(),
                    rust_name,
                    ty: base.clone(),
                    skip_none: false,
                    skip: true,
                },
            );
            firsts.insert(0, FirstValue::Written(None));
            above.insert(0, false);
        }
        if left_out.count > 0 {
            (self.t().left_out).insert((module.to_string(), rust_name.to_string()), left_out);
        }
        let plain = fields.iter().all(|f| f.ty.is_plain());
        self.t().class_fields.insert(
            (module.to_string(), rust_name.to_string()),
            fields
                .iter()
                .zip(firsts)
                .zip(above)
                .map(|((f, first), above)| ClassField {
                    ts_name: f.ts_name.clone(),
                    rust_name: f.rust_name.clone(),
                    ty: f.ty.clone(),
                    first,
                    builtin: inherited.contains(&f.ts_name.as_str()),
                    above,
                })
                .collect(),
        );
        let first_field = fields.first().map(|f| f.rust_name.clone());
        let body = DeclBody::Struct {
            fields,
            sequence: class.named_tuple,
            error: !class.error_chain.is_empty(),
        };
        self.push_decl(module, rust_name, &params, plain, false, body);
        if !consts.is_empty() {
            self.push_text(
                module,
                format!(
                    "/// Class attributes of `{}`.\nimpl{bounded} {rust_name}{generics} {{\n{}\n}}\n",
                    escape_controls(&class.name),
                    consts.join("\n")
                ),
            );
        }
        if let (Some(base), Some(field)) = (&runtime_base, &first_field) {
            self.t()
                .runtime_bases
                .insert((module.to_string(), rust_name.to_string()), base.clone());
            self.push_text(
                module,
                deref_code(rust_name, ("", ""), field, &base.owned()),
            );
        }
        if !class.error_chain.is_empty() {
            self.t()
                .error_classes
                .push((module.to_string(), rust_name.to_string()));
        }
        Ok(RTy::Named {
            path: format!("{rust_name}{generics}"),
            args: Vec::new(),
            copy: false,
            plain,
            hashable: false,
            class: true,
        })
    }

    /// The fields of the first class of `line`, which holds an error class
    /// and the project classes above it, or one other class (issue #388).
    /// Those of the classes above come first, and one that is said again
    /// keeps its place, as in the original. `left_out`: those no struct can
    /// hold beside another of the name, with the reasons.
    fn fields_of(&self, line: &[&'c ir::Class], left_out: &mut LeftOut) -> Vec<Given<'c>> {
        // In Python an attribute that `__init__` sets is there once that has
        // run: above a class whose own does not call it, only class
        // attributes are left. The one of a dataclass sets the fields of the
        // dataclasses above it.
        let root = line[0].error_chain.last().map_or("", String::as_str);
        let ends = line
            .iter()
            .position(|c| {
                let init = c.constructor.as_ref().filter(|_| self.python);
                init.is_some_and(|init| !calls_init_above(init, root))
            })
            .unwrap_or(line.len());
        let generated = line.get(ends).is_some_and(|c| made_by_dataclass(c));
        let mut given: Vec<Given> = Vec::new();
        let mut places: HashMap<&str, usize> = HashMap::new();
        let mut said: HashSet<&str> = HashSet::new();
        for (at, by) in line.iter().enumerate().rev() {
            let set = at <= ends || generated && is_dataclass(by);
            for field in &by.fields {
                let place = places.get(field.name.as_str()).copied();
                if field.is_static || !set && field.initializer.is_none() {
                    if let Some(place) = place
                        && !of_one_class(by, field, self.python)
                    {
                        given[place].hidden = true;
                    }
                    continue;
                }
                let new = Given {
                    at,
                    field,
                    hidden: false,
                    again: said.contains(field.name.as_str()),
                };
                match place {
                    Some(place) if given[place].at != at => {
                        let above = &given[place];
                        if of_one_class(line[above.at], above.field, self.python)
                            || of_one_class(by, field, self.python)
                        {
                            let name = cut(&by.name, CAUSE / 2);
                            left_out.add(
                                &field.name,
                                format!("{name}에도 같은 이름이 있고 한쪽이 비공개임"),
                            );
                        }
                        given[place] = new;
                    }
                    _ => {
                        places.entry(&field.name).or_insert(given.len());
                        given.push(new);
                    }
                }
            }
            said.extend(by.fields.iter().map(|field| field.name.as_str()));
        }
        given
    }

    /// Whether the struct `owner` can have the field `f` of a class above
    /// it: a type the rules know, within [`INHERITED_BYTES`].
    async fn holds_above(
        &self,
        f: &'c ir::ClassField,
        file: &str,
        module: &str,
        owner: &str,
    ) -> Result<(), String> {
        if self.t().inherited_bytes > INHERITED_BYTES {
            return Err(format!(
                "프로그램의 물려받은 필드가 너무 많음({}MiB까지)",
                INHERITED_BYTES >> 20
            ));
        }
        let hint = format!("{owner}{}", names::pascal(&f.name));
        let ty = self.value(&f.ty, file, module, &hint).await?;
        // Its line in the struct and the one in the constructor.
        self.t().inherited_bytes += 40 + 3 * f.name.len() + ty.owned().len();
        Ok(())
    }

    /// A Python `Enum` as a `Copy` enum (`Color.RED` is `Color::Red`).
    fn declare_enum(&self, module: &str, rust_name: &str, e: &ir::EnumDecl) -> RTy {
        let mut variants: Vec<String> = Vec::new();
        for m in &e.members {
            let variant =
                names::unique(names::pascal(&m.name), |n| variants.iter().any(|v| v == n));
            variants.push(variant);
        }
        self.push_text(module, enum_code(rust_name, e, &variants));
        RTy::Named {
            path: rust_name.to_string(),
            args: Vec::new(),
            copy: true,
            plain: enum_serializes(e),
            hashable: true,
            class: false,
        }
    }

    /// The Python runtime type for a runtime type name of the IR.
    fn runtime_type(name: &str) -> Result<RTy, String> {
        let (path, copy, plain, hashable, stateful) = match name {
            "typing.TextIO" => ("py::TextIO", false, false, false, false),
            "csv.DictReader" => ("py::csv::DictReader", false, false, false, true),
            "csv.DictWriter" => ("py::csv::DictWriter", false, false, false, true),
            "csv.reader" => ("py::csv::Reader", false, false, false, true),
            "csv.writer" => ("py::csv::Writer", false, false, false, true),
            "argparse.Namespace" => ("py::argparse::Namespace", false, false, false, false),
            "argparse.ArgumentParser" => {
                ("py::argparse::ArgumentParser", false, false, false, false)
            }
            "pathlib.Path" => ("py::Path", false, false, true, false),
            "range" => ("py::Range", true, false, false, false),
            other => return Err(format!("런타임에 없는 Python 타입 {other}")),
        };
        Ok(RTy::Runtime {
            path: path.to_string(),
            copy,
            plain,
            hashable,
            stateful,
        })
    }

    /// The Python-only kinds of [`Type`].
    async fn python_value(
        &self,
        ty: &'c Type,
        file: &str,
        module: &str,
        hint: &str,
    ) -> Result<RTy, String> {
        Ok(match ty {
            Type::Int => RTy::I64,
            Type::Float => RTy::F64,
            Type::Num => RTy::Num,
            Type::Counter { key, value } | Type::DefaultDict { key, value } => {
                let k = self.value(key, file, module, &format!("{hint}Key")).await?;
                if !k.is_hashable() {
                    return Err(format!("키가 {}인 {}", k.owned(), describe(ty)));
                }
                let v = self
                    .value(value, file, module, &format!("{hint}Value"))
                    .await?;
                if matches!(ty, Type::Counter { .. }) {
                    if !matches!(v, RTy::I64 | RTy::F64 | RTy::Num) {
                        return Err(format!("값이 {}인 Counter", v.owned()));
                    }
                    RTy::Counter(Box::new(k), Box::new(v))
                } else {
                    RTy::DefaultDict(Box::new(k), Box::new(v))
                }
            }
            Type::Runtime { name, .. } => Self::runtime_type(name)?,
            other => return Err(format!("Python 타입이 아닌 {}", describe(other))),
        })
    }

    /// The type parameters of a declared class, interface or alias.
    fn type_params(&self, file: &str, name: &str) -> &'p [String] {
        match self.item(file, name) {
            Some(Item::Class(c)) => &c.type_params,
            Some(Item::Interface(i)) => &i.type_params,
            Some(Item::TypeAlias(a)) => &a.type_params,
            _ => &[],
        }
    }

    /// Python lets a hint name a generic class without its type arguments
    /// (`def show(s: Stack)`), or with fewer when the others have a
    /// default; a Rust type cannot leave them out.
    fn all_args_given(&self, file: &str, name: &str, given: usize) -> Result<(), String> {
        let params = self.type_params(file, name);
        if params.len() == given {
            return Ok(());
        }
        Err(format!(
            "타입 인자를 다 적지 않은 제네릭 {name}[{}]",
            params_shown(params)
        ))
    }

    /// The `i`th type parameter of a declared type when it is a key in it.
    fn keyed_at(&self, file: &str, name: &str, i: usize) -> Option<&'p String> {
        self.type_params(file, name)
            .get(i)
            .filter(|p| self.t().keyed(file, name, p))
    }

    /// Whether the rules make it a key. A JavaScript tuple is an array,
    /// which `Map` and `Set` tell apart by identity and Rust by its values.
    fn is_key(&self, ty: &RTy) -> bool {
        ty.is_hashable() && (self.python || !matches!(ty, RTy::Tuple(_)))
    }

    /// Path of a declared type as seen from `module`.
    fn path_from(&self, declared: &Declared, module: &str, args: &str) -> String {
        if declared.module == module {
            format!("{}{args}", declared.name)
        } else {
            format!("crate::{}::{}{args}", declared.module, declared.name)
        }
    }

    /// [`Types::value`]. The functions here call each other in circles,
    /// every circle through this one or through [`Pass::resolve`]: this
    /// step stops here, and [`Pass::run`] finds the type in a step of its
    /// own ([`Pass::value_of`]), so a type inside a type inside a type
    /// is three entries of the work list.
    async fn value(
        &self,
        ty: &'c Type,
        file: &str,
        module: &str,
        hint: &str,
    ) -> Result<RTy, String> {
        self.wait(Wanted::Value {
            ty,
            file: file.to_string(),
            module: module.to_string(),
            hint: hint.to_string(),
        })
        .await;
        self.found.take().expect("`run` found the type")
    }

    async fn value_of(
        &self,
        ty: &'c Type,
        file: &str,
        module: &str,
        hint: &str,
    ) -> Result<RTy, String> {
        Ok(match ty {
            Type::Number => RTy::F64,
            Type::String => RTy::Str,
            Type::Boolean => RTy::Bool,
            Type::Void | Type::Never => RTy::Unit,
            Type::Undefined | Type::Null => return Err("null/undefined만인 타입".into()),
            Type::Bigint => return Err("bigint".into()),
            // C and Go types go through their own rules (`c_rules.rs`,
            // `go_rules.rs`), never here.
            Type::CInt { .. }
            | Type::CFloat { .. }
            | Type::CPointer { .. }
            | Type::CArray { .. } => {
                return Err("C 타입".into());
            }
            Type::GoInt { .. }
            | Type::GoFloat { .. }
            | Type::GoSlice { .. }
            | Type::GoArray { .. }
            | Type::GoMap { .. }
            | Type::GoPointer { .. } => {
                return Err("Go 타입".into());
            }
            // The rules for Java come with its skeleton (issue #344).
            Type::JvmInt { .. }
            | Type::JvmFloat { .. }
            | Type::JvmChar
            | Type::JvmBoxed { .. }
            | Type::JvmArray { .. }
            | Type::JvmNullable { .. }
            | Type::JvmWildcard { .. } => {
                return Err("Java 타입".into());
            }
            // Python: neither a hint nor a type seen while running the
            // cases; the model decides (`docs/convert-python.md`).
            Type::Unknown | Type::Any if self.python => {
                return Err("타입 힌트도 실행 중 관찰한 타입도 없음".into());
            }
            Type::Unknown | Type::Any => RTy::Json,
            Type::Literal {
                value: serde_json::Value::Number(n),
            } if self.python => {
                if n.is_f64() {
                    RTy::F64
                } else {
                    RTy::I64
                }
            }
            Type::Literal { value } => match value {
                serde_json::Value::String(_) => RTy::Str,
                serde_json::Value::Number(_) => RTy::F64,
                serde_json::Value::Bool(_) => RTy::Bool,
                other => return Err(format!("리터럴 타입 {other}")),
            },
            Type::Array { element } => RTy::Vec(Box::new(
                self.value(element, file, module, &format!("{hint}Item"))
                    .await?,
            )),
            Type::Tuple { elements } => {
                let mut mapped = Vec::new();
                for (i, t) in elements.iter().enumerate() {
                    mapped.push(self.value(t, file, module, &format!("{hint}{i}")).await?);
                }
                RTy::Tuple(mapped)
            }
            Type::Map { key, value } | Type::Record { key, value } => {
                // A `Map<number, T>` key is `js::NumKey` (SameValueZero, as
                // `Map` compares keys); an `f64` has no `Hash`. A `Record`'s
                // number key (`Record<1 | 2, T>` too) is a property name, a
                // string.
                let k = if matches!(ty, Type::Record { .. }) && self.is_number(key) {
                    RTy::Str
                } else if matches!(ty, Type::Map { .. })
                    && matches!(**key, Type::Number)
                    && !self.python
                {
                    RTy::Runtime {
                        path: "js::NumKey".into(),
                        copy: true,
                        plain: true,
                        hashable: true,
                        stateful: false,
                    }
                } else {
                    self.value(key, file, module, &format!("{hint}Key")).await?
                };
                if !self.is_key(&k) {
                    return Err(format!("키가 {}인 Map/Record", k.owned()));
                }
                self.meet_keys(&k);
                let v = self
                    .value(value, file, module, &format!("{hint}Value"))
                    .await?;
                RTy::Map(Box::new(k), Box::new(v))
            }
            Type::Set { element } => {
                let e = self
                    .value(element, file, module, &format!("{hint}Item"))
                    .await?;
                if !self.is_key(&e) {
                    return Err(format!("원소가 {}인 Set", e.owned()));
                }
                self.meet_keys(&e);
                RTy::Set(Box::new(e))
            }
            Type::Union { types } => self.union(types, file, module, hint).await?,
            Type::Intersection { .. } | Type::Object { .. } => {
                if let Some(reason) = self.unnamed_left_out(ty, module, hint) {
                    return Err(reason);
                }
                let fields = self
                    .object_fields(ty)?
                    .ok_or_else(|| "객체가 아닌 타입의 교차 타입".to_string())?;
                self.anonymous_struct(fields, file, module, hint).await?
            }
            Type::Function {
                params,
                returns,
                throws,
            } => {
                let mut args = Vec::new();
                for p in params {
                    let t = self
                        .value(&p.ty, file, module, &format!("{hint}Arg"))
                        .await?;
                    let t = if p.optional {
                        RTy::Option(Box::new(t), true)
                    } else {
                        t
                    };
                    args.push(t.fn_arg(p.mutated));
                }
                // One that gives back nothing (`Callable[[int], None]`).
                let ret = match returns.as_ref() {
                    Type::Null | Type::Undefined => RTy::Unit,
                    ty => {
                        self.value(ty, file, module, &format!("{hint}Result"))
                            .await?
                    }
                };
                let ret = match throws {
                    true => format!("Result<{}, Exception>", ret.owned()),
                    false => ret.owned(),
                };
                RTy::Fn(args, ret)
            }
            Type::Named {
                name,
                file: decl_file,
                args,
            } => {
                let target = self.resolve(decl_file, name).await?;
                let declared = self.t().declared[&(decl_file.clone(), name.clone())].clone();
                if self.python {
                    self.all_args_given(decl_file, name, args.len())?;
                }
                // The enum of a union of string literals has no parameters:
                // its arguments are left out, and use none.
                let args = match &declared.kind {
                    Some(DeclKind::LiteralEnum(_)) => &[],
                    _ => args.as_slice(),
                };
                let mut keys = true;
                let mut mapped = Vec::new();
                for (i, a) in args.iter().enumerate() {
                    let arg = self.value(a, file, module, hint).await?;
                    let is_key = self.is_key(&arg);
                    keys &= is_key;
                    if let Some(param) = self.keyed_at(decl_file, name, i) {
                        if !is_key {
                            return Err(format!(
                                "{name}의 키 {} 자리에 온 {}",
                                param_shown(param),
                                arg.owned()
                            ));
                        }
                        self.meet_keys(&arg);
                    }
                    mapped.push(arg);
                }
                let args = generics(&mapped.iter().map(RTy::owned).collect::<Vec<_>>());
                match target {
                    RTy::Named {
                        copy,
                        plain,
                        hashable,
                        class,
                        ..
                    } => RTy::Named {
                        path: self.path_from(&declared, module, &args),
                        args: mapped,
                        copy,
                        plain,
                        hashable: hashable && keys,
                        class,
                    },
                    RTy::Trait { mutable, .. } => RTy::Trait {
                        path: self.path_from(&declared, module, ""),
                        mutable,
                    },
                    other => other,
                }
            }
            Type::TypeParam { name } => {
                let param = self.t().param_name(module, name);
                // The type `this` is one too for the TypeScript checker, by
                // the name of the type it stands in.
                let key = (module.to_string(), name.clone());
                if self.t().params.contains(&key) {
                    self.meet_params(&[(param.clone(), false)]);
                }
                RTy::Param(param)
            }
            Type::Generator { element } => {
                RTy::Vec(Box::new(self.value(element, file, module, hint).await?))
            }
            Type::Regexp => RTy::Regex,
            Type::Error => RTy::Exception,
            // The library's `Date` (a project type of that name is a
            // `Named`): the runtime's UTC `js::Date`, a `Copy` value.
            // Not `plain`: it has no `Serialize` (JSON.stringify of a
            // Date is the model's), so a struct with one derives `Clone`.
            Type::Other { text } if text == "Date" && !self.python => RTy::Runtime {
                path: "js::Date".into(),
                copy: true,
                plain: false,
                hashable: false,
                stateful: false,
            },
            Type::Other { text } => {
                return Err(format!("알 수 없는 타입 `{}`", cut(text, CAUSE)));
            }
            Type::Int
            | Type::Float
            | Type::Num
            | Type::Counter { .. }
            | Type::DefaultDict { .. }
            | Type::Runtime { .. } => self.python_value(ty, file, module, hint).await?,
        })
    }

    async fn union(
        &self,
        types: &'c [Type],
        file: &str,
        module: &str,
        hint: &str,
    ) -> Result<RTy, String> {
        let has_null = types.iter().any(|t| matches!(t, Type::Null));
        let has_undefined = types
            .iter()
            .any(|t| matches!(t, Type::Undefined | Type::Void));
        let rest: Vec<&'c Type> = types
            .iter()
            .filter(|t| !matches!(t, Type::Null | Type::Undefined | Type::Void))
            .collect();
        // Python: `py::Value` holds `None` itself (`{"top": None}`).
        if self.python && rest.len() > 1 && has_null && types.iter().all(json_like) {
            let number = rest.iter().all(|t| {
                matches!(
                    t,
                    Type::Int | Type::Float | Type::Num | Type::Literal { .. }
                )
            });
            if !number {
                return Ok(RTy::PyValue);
            }
        }
        let inner = match rest.as_slice() {
            [] => return Err("null/undefined만인 타입".into()),
            [one] => self.value(one, file, module, hint).await?,
            many => self.union_rest(many, file, module, hint).await?,
        };
        Ok(if has_null || has_undefined {
            RTy::Option(Box::new(inner), has_undefined && !has_null)
        } else {
            inner
        })
    }

    async fn union_rest(
        &self,
        types: &[&'c Type],
        file: &str,
        module: &str,
        hint: &str,
    ) -> Result<RTy, String> {
        let literal = |t: &Type, f: fn(&serde_json::Value) -> bool| matches!(t, Type::Literal { value } if f(value));
        if self.python {
            // `int | float` prints `3` or `3.0`: the runtime's number.
            let number = |t: &Type| {
                matches!(t, Type::Int | Type::Float | Type::Num) || literal(t, |v| v.is_number())
            };
            if types.iter().copied().all(number) {
                let all_int = types
                    .iter()
                    .copied()
                    .all(|t| matches!(t, Type::Int) || literal(t, |v| v.is_i64() || v.is_u64()));
                return Ok(if all_int { RTy::I64 } else { RTy::Num });
            }
            // Mixed JSON-like values (`{"count": 3, "top": "x"}`).
            if types.iter().copied().all(json_like) {
                return Ok(RTy::PyValue);
            }
        }
        if types.iter().copied().all(|t| literal(t, |v| v.is_string())) {
            let values: Vec<String> = types
                .iter()
                .filter_map(|t| match t {
                    Type::Literal {
                        value: serde_json::Value::String(s),
                    } => Some(s.clone()),
                    _ => None,
                })
                .collect();
            return Ok(match self.literal_enum_with(&values, module) {
                Some(declared) => RTy::Named {
                    path: declared.path,
                    args: Vec::new(),
                    copy: true,
                    plain: true,
                    hashable: true,
                    class: false,
                },
                None => RTy::Str,
            });
        }
        if types
            .iter()
            .copied()
            .all(|t| literal(t, |v| v.is_number()) || matches!(t, Type::Number))
        {
            return Ok(RTy::F64);
        }
        if types
            .iter()
            .copied()
            .all(|t| literal(t, |v| v.is_boolean()) || matches!(t, Type::Boolean))
        {
            return Ok(RTy::Bool);
        }
        if let Some(members) = self.union_members(types.iter().copied())? {
            let key = (module.to_string(), format!("tagged:{hint}:{types:?}"));
            let found = self.t().anon.get(&key).cloned();
            if let Some((found, used)) = found {
                self.meet_params(&used);
                return Ok(found);
            }
            let parts = format!("tagged:{file}:{module}:{types:?}");
            if let Some(name) = self.unnamed(&parts) {
                return Err(format!("자기 자신을 담는 이름 없는 유니언 {name}"));
            }
            self.hold_unnamed(&parts, hint)?;
            let name = self.claim_unnamed(module, hint);
            self.begin_unnamed(&parts, &name);
            let ty = self
                .declare_tagged(module, &name, None, members, file)
                .await;
            let used = self.end_unnamed(&parts);
            let ty = ty?;
            self.meet_params(&used);
            self.t().anon.insert(key, (ty.clone(), used));
            return Ok(ty);
        }
        Err(format!("유니언 타입 {}", members_shown(types)))
    }

    async fn anonymous_struct(
        &self,
        fields: Vec<FlatField<'c>>,
        file: &str,
        module: &str,
        hint: &str,
    ) -> Result<RTy, String> {
        let shape: Vec<String> = fields
            .iter()
            .map(|f| {
                let optional = if f.optional { "?" } else { "" };
                format!("{}{optional}:{:?}", part_name(&f.name), f.ty)
            })
            .collect();
        let shape = shape.join(",");
        let key = (module.to_string(), format!("struct:{hint}:{shape}"));
        let found = self.t().anon.get(&key).cloned();
        if let Some((found, used)) = found {
            self.meet_params(&used);
            return Ok(found);
        }
        let parts = format!("struct:{file}:{module}:{shape}");
        if let Some(name) = self.unnamed(&parts) {
            return Err(format!("자기 자신을 담는 이름 없는 객체 타입 {name}"));
        }
        self.hold_unnamed(&parts, hint)?;
        let name = self.claim_unnamed(module, hint);
        self.begin_unnamed(&parts, &name);
        let ty = self.declare_struct(module, &name, None, fields, file).await;
        let used = self.end_unnamed(&parts);
        let ty = ty?;
        self.meet_params(&used);
        self.t().anon.insert(key, (ty.clone(), used));
        Ok(ty)
    }
}

/// The name of a field in the text an unnamed object type is told apart by
/// ([`Pass::anonymous_struct`]): `name:type`, `name?:type` for an optional
/// one, with `,` between two. Those three letters in a name get a `\` in
/// front, and so does a `\`: the one field `"a:String,b": number` read as
/// the two fields `a: string; b: number`, and at a place of the same name
/// took the struct declared for them (issue #170).
fn part_name(name: &str) -> std::borrow::Cow<'_, str> {
    const MARKS: [char; 4] = [':', ',', '?', '\\'];
    if !name.contains(MARKS) {
        return name.into();
    }
    let mut escaped = String::with_capacity(name.len() + 2);
    for c in name.chars() {
        if MARKS.contains(&c) {
            escaped.push('\\');
        }
        escaped.push(c);
    }
    escaped.into()
}

/// How many bytes of the program's text a reason shows at its end, so that
/// the cause is whole in what [`on_the_way`] keeps of a long way (issue
/// #151: of a union with 250 members only the last ones were left, not
/// that it was a union).
pub(super) const CAUSE: usize = 300;

/// The members of a union the rules cannot move: the first ones that fit
/// in [`CAUSE`], and how many more there are.
fn members_shown(types: &[&Type]) -> String {
    let mut shown = cut(&describe(types[0]), CAUSE);
    for (i, ty) in types.iter().enumerate().skip(1) {
        let member = describe(ty);
        if shown.len() + " | ".len() + member.len() > CAUSE {
            return format!("{shown} 외 {}개", types.len() - i);
        }
        shown.push_str(" | ");
        shown.push_str(&member);
    }
    shown
}

/// The type parameters of a declaration for a reason: the first three and
/// how many more there are. The reason stands at every hint that names the
/// declaration, and with all of 4000 names at each of 4000 hints a source
/// of 182 KB gave a report of 108 MB (review of PR #172).
fn params_shown(params: &[String]) -> String {
    let first: Vec<String> = params.iter().take(3).map(|p| param_shown(p)).collect();
    let shown = first.join(", ");
    match params.len() - first.len() {
        0 => shown,
        rest => format!("{shown} 외 {rest}개"),
    }
}

/// The name of a type parameter for a reason, up to 40 characters of it.
fn param_shown(name: &str) -> String {
    match name.char_indices().nth(40) {
        None => name.to_string(),
        Some((end, _)) => format!("{}...", &name[..end]),
    }
}

/// `step: reason`: why a declaration or a field was refused, the reason
/// of the type it holds with its own name in front. A chain of refused
/// types adds a step per type and every type keeps its own reason, so
/// whole reasons took the square of a chain's length (review of PR
/// #122). Of a way longer than 2000 bytes the middle is left out: the
/// step, `...` and the last 500 bytes, where the type that could not be
/// moved is named.
fn on_the_way(step: &str, reason: &str) -> String {
    const MOST: usize = 2000;
    if step.len() + reason.len() <= MOST {
        return format!("{step}: {reason}");
    }
    let mut from = reason.len().saturating_sub(MOST / 4);
    while !reason.is_char_boundary(from) {
        from += 1;
    }
    let head: String = step.chars().take(100).collect();
    format!("{head}: ... {}", &reason[from..])
}

/// A Python class attribute with a literal value as an associated
/// constant line (`currency = "EUR"` gives `pub const CURRENCY: &'static
/// str = "EUR";`); `None` for any other value.
fn python_class_const(field: &ir::ClassField) -> Option<String> {
    let init = field.initializer.as_deref()?.trim();
    let name = names::screaming(&field.name);
    let numeric = init
        .chars()
        .all(|c| c.is_ascii_digit() || "+-._eE".contains(c));
    let quoted = ['"', '\''].iter().find_map(|q| {
        init.strip_prefix(*q)
            .and_then(|s| s.strip_suffix(*q))
            .filter(|s| !s.contains(*q) && !s.contains('\\'))
    });
    let (ty, value) = if let Some(s) = quoted {
        ("&'static str", rust_string(s))
    } else if init == "True" || init == "False" {
        ("bool", (init == "True").to_string())
    } else if numeric
        && !matches!(field.ty, Type::Float)
        && init.replace('_', "").parse::<i64>().is_ok()
    {
        ("i64", init.replace('_', ""))
    } else if numeric {
        let x = init
            .replace('_', "")
            .parse::<f64>()
            .ok()
            .filter(|x| x.is_finite())?;
        ("f64", format!("{x:?}"))
    } else {
        return None;
    };
    Some(format!("    pub const {name}: {ty} = {value};"))
}

/// The constant `line` of a class attribute that is a field of the objects
/// too ([`ir::ClassField::class_value`]).
fn class_value(field: &ir::ClassField, line: &str) -> String {
    format!(
        "    /// The value of the class itself, which the field `{}` of an object starts with.\n{line}",
        escape_controls(&field.name)
    )
}

/// A Python type whose values `py::Value` holds: numbers, strings, `bool`,
/// `None`, and lists and string-keyed dicts of them.
fn json_like(ty: &Type) -> bool {
    match ty {
        Type::Int
        | Type::Float
        | Type::Num
        | Type::String
        | Type::Boolean
        | Type::Null
        | Type::Literal { .. } => true,
        Type::Array { element } => json_like(element),
        Type::Map { key, value } => matches!(**key, Type::String) && json_like(value),
        Type::Union { types } => types.iter().all(json_like),
        _ => false,
    }
}

/// The values of a string literal type or a union of them.
pub fn string_literals(ty: &Type) -> Option<Vec<String>> {
    let values = literals(ty, serde_json::Value::is_string)?;
    let strings = values.into_iter().filter_map(|v| v.as_str());
    Some(strings.map(str::to_string).collect())
}

/// The values of a literal type or a union of them, all of one `kind`.
fn literals<'t>(
    ty: &'t Type,
    kind: fn(&serde_json::Value) -> bool,
) -> Option<Vec<&'t serde_json::Value>> {
    let one = |t: &'t Type| match t {
        Type::Literal { value } if kind(value) => Some(value),
        _ => None,
    };
    match ty {
        Type::Union { types } => types.iter().map(one).collect(),
        _ => one(ty).map(|value| vec![value]),
    }
}

/// The variant for a value of the tag: `Added` for `"added"`, `True`,
/// `V404`, `Minus1`, `V1Point5`.
fn variant_name(value: &serde_json::Value) -> String {
    match value.as_str() {
        Some(text) => names::pascal(text),
        None => {
            let text = value.to_string();
            names::pascal(&text.replace('-', "minus ").replace('.', " point "))
        }
    }
}

/// A short form of a type for messages.
pub fn describe(ty: &Type) -> String {
    match ty {
        Type::Named { name, .. } => name.clone(),
        Type::Literal { value } => value.to_string(),
        Type::Other { text } => text.clone(),
        other => format!("{other:?}")
            .split([' ', '{', '('])
            .next()
            .unwrap_or("?")
            .to_lowercase(),
    }
}

fn rust_string(s: &str) -> String {
    format!("{s:?}")
}

/// The variant of each value of a string-literal enum, given its values in
/// declaration order: `"+" | "-"` is `V` and `V2`. The name alone does not
/// tell a variant, so whatever writes one takes it from here (issue #244).
fn literal_variants(values: &[String]) -> Vec<String> {
    let mut variants: Vec<String> = Vec::new();
    for v in values {
        let variant = names::unique(names::pascal(v), |n| variants.iter().any(|x| x == n));
        variants.push(variant);
    }
    variants
}

fn literal_enum_code(name: &str, values: &[String], python: bool, reads: bool) -> String {
    let variants = literal_variants(values);
    let mut code = String::new();
    code.push_str(&format!(
        "#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize{})]\n",
        if reads { ", serde::Deserialize" } else { "" }
    ));
    code.push_str(&format!("pub enum {name} {{\n"));
    for (variant, value) in variants.iter().zip(values) {
        code.push_str(&format!(
            "    #[serde(rename = {})]\n    {variant},\n",
            rust_string(value)
        ));
    }
    code.push_str("}\n\n");
    code.push_str(&format!("impl {name} {{\n"));
    code.push_str(&format!(
        "    /// Every value, in declaration order.\n    pub const ALL: [{name}; {}] = [{}];\n\n",
        variants.len(),
        variants
            .iter()
            .map(|v| format!("{name}::{v}"))
            .collect::<Vec<_>>()
            .join(", ")
    ));
    code.push_str("    /// The string this value stands for.\n    pub fn as_str(self) -> &'static str {\n        match self {\n");
    for (variant, value) in variants.iter().zip(values) {
        code.push_str(&format!(
            "            {name}::{variant} => {},\n",
            rust_string(value)
        ));
    }
    code.push_str("        }\n    }\n\n");
    code.push_str(&format!(
        "    /// The value for a string, `None` when it is none of them.\n    pub fn parse(s: &str) -> Option<{name}> {{\n        match s {{\n"
    ));
    for (variant, value) in variants.iter().zip(values) {
        code.push_str(&format!(
            "            {} => Some({name}::{variant}),\n",
            rust_string(value)
        ));
    }
    code.push_str("            _ => None,\n        }\n    }\n}\n\n");
    // JavaScript compares strings by UTF-16 code units, Python by code
    // points (the order of UTF-8 bytes).
    let (how, compare) = if python {
        ("Python", "self.as_str().cmp(other.as_str())")
    } else {
        (
            "JavaScript",
            "crate::js::compare_strings(self.as_str(), other.as_str())",
        )
    };
    code.push_str(&format!(
        "impl PartialOrd for {name} {{\n    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {{\n        Some(self.cmp(other))\n    }}\n}}\n\n\
         /// Ordered by the strings, as {how} compares them.\nimpl Ord for {name} {{\n    fn cmp(&self, other: &Self) -> std::cmp::Ordering {{\n        {compare}\n    }}\n}}\n\n\
         impl std::fmt::Display for {name} {{\n    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {{\n        f.write_str(self.as_str())\n    }}\n}}\n"
    ));
    code
}

/// The struct for an alias whose type names the alias again (`type Nest =
/// Nest[]`), which a Rust alias cannot (E0391): one public field that
/// holds the type, written to JSON as the type alone, whose methods work
/// on the struct (`Deref`).
fn wrapper_code(
    name: &str,
    (bounded, generics): (&str, &str),
    of: &str,
    ty: &RTy,
    (plain, reads): (bool, bool),
    debug: bool,
) -> String {
    let mut code = format!(
        "/// `{}`, a type that names itself, which a Rust alias cannot: a struct\n\
         /// around that type. `{name}(value)` makes one, `.0` is the value, and the\n\
         /// value's methods work on the struct itself. JSON shows the value alone.\n{}{}",
        escape_controls(of),
        derives(plain, reads),
        json_bound(generics, (plain, reads))
    );
    if plain {
        code.push_str("#[serde(transparent)]\n");
    }
    code.push_str(&format!(
        "pub struct {name}{bounded}(pub {});\n\n",
        ty.owned()
    ));
    // Through a `Box` as well: `&self.0` is the value's reference then.
    let target = match ty {
        RTy::Boxed(inner) => inner.owned(),
        other => other.owned(),
    };
    code.push_str(&deref_code(name, (bounded, generics), "0", &target));
    if debug && !plain {
        code.push_str(&debug_code(name, (bounded, generics)));
    }
    code
}

/// A `Debug` that shows the name only, for a type that holds a value
/// without one (a callable). The exception type derives `Debug`.
fn debug_code(name: &str, (bounded, generics): (&str, &str)) -> String {
    format!(
        "\nimpl{bounded} std::fmt::Debug for {name}{generics} {{\n    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {{\n        f.write_str({name:?})\n    }}\n}}\n"
    )
}

/// `Deref` and `DerefMut` to the field `field`, a `base`, so that its
/// methods work on the struct: a class that extends a runtime class (its
/// `base` field), an alias that names itself.
fn deref_code(name: &str, (bounded, generics): (&str, &str), field: &str, base: &str) -> String {
    format!(
        "impl{bounded} std::ops::Deref for {name}{generics} {{\n    type Target = {base};\n\n    fn deref(&self) -> &{base} {{\n        &self.{field}\n    }}\n}}\n\n\
         impl{bounded} std::ops::DerefMut for {name}{generics} {{\n    fn deref_mut(&mut self) -> &mut {base} {{\n        &mut self.{field}\n    }}\n}}\n"
    )
}

/// What `.value` of a Python enum member is, when the rules can tell.
#[derive(Debug, Clone, PartialEq)]
enum EnumValue {
    Str(String),
    Int(i64),
}

/// Whether every type parameter of `item` is a name, as Rust has them or
/// one that [`Types::name_params`] changes. The enum of a union of string
/// literals has no parameters, whatever they are called.
fn params_are_names(item: &Item) -> bool {
    let params = match item {
        Item::Interface(i) => &i.type_params,
        Item::TypeAlias(a) if string_literals(&a.ty).is_some() => return true,
        Item::TypeAlias(a) => &a.type_params,
        Item::Class(c) => &c.type_params,
        Item::Enum(_) | Item::Function(_) | Item::Const(_) => return true,
    };
    params.iter().all(|p| names::is_word(p))
}

/// The values of an enum's members: literals as written, `auto()` as
/// Python numbers it (`Enum`: the largest integer so far plus one, from 1;
/// `StrEnum`: the member name in lower case). `None` when a value is
/// neither or does not fit an `i64`, or the kinds are mixed: with a string
/// before it, `auto()` depends on the Python version (3.13 raises).
fn enum_values(e: &ir::EnumDecl) -> Option<Vec<EnumValue>> {
    let mut out: Vec<EnumValue> = Vec::new();
    for m in &e.members {
        let auto = m.value.is_none() && is_auto(&m.source);
        let value = match &m.value {
            Some(serde_json::Value::String(s)) => EnumValue::Str(s.clone()),
            Some(serde_json::Value::Number(n)) => EnumValue::Int(n.as_i64()?),
            None if auto && e.base == "StrEnum" => EnumValue::Str(m.name.to_lowercase()),
            None if auto => {
                let largest = out
                    .iter()
                    .filter_map(|v| match v {
                        EnumValue::Int(i) => Some(*i),
                        EnumValue::Str(_) => None,
                    })
                    .max();
                EnumValue::Int(largest.map_or(Some(1), |i| i.checked_add(1))?)
            }
            _ => return None,
        };
        out.push(value);
    }
    let strings = out.iter().all(|v| matches!(v, EnumValue::Str(_)));
    let ints = out.iter().all(|v| matches!(v, EnumValue::Int(_)));
    (strings || ints).then_some(out)
}

/// Whether a member's value is a call of `auto` (`auto()`, `enum.auto()`),
/// not of a function whose name ends like it (`next_auto()`, issue #201).
fn is_auto(source: &str) -> bool {
    match source.trim().strip_suffix("auto()") {
        Some("") => true,
        // `enum` is a keyword of Rust, not of Python.
        Some(before) => before.strip_suffix('.').is_some_and(|module| {
            !module.is_empty() && module.chars().all(|c| c.is_alphanumeric() || c == '_')
        }),
        None => false,
    }
}

/// Whether `json.dumps` writes the members (as their values): only
/// `StrEnum` and `IntEnum` members are strings and numbers.
fn enum_serializes(e: &ir::EnumDecl) -> bool {
    matches!(e.base.as_str(), "StrEnum" | "IntEnum") && enum_values(e).is_some()
}

fn enum_code(name: &str, e: &ir::EnumDecl, variants: &[String]) -> String {
    let values = enum_values(e);
    let serialize = enum_serializes(e);
    // No ordering: Python orders only `IntEnum` members, by value
    // (`.value()`), not by declaration.
    let mut code = format!(
        "/// `class {}({})`: the members in declaration order.\n#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]\npub enum {name} {{\n",
        escape_controls(&e.name),
        escape_controls(&e.base)
    );
    for v in variants {
        code.push_str(&format!("    {v},\n"));
    }
    code.push_str("}\n\n");
    code.push_str(&format!("impl {name} {{\n"));
    code.push_str(&format!(
        "    /// Every member, in declaration order.\n    pub const ALL: [{name}; {}] = [{}];\n\n",
        variants.len(),
        variants
            .iter()
            .map(|v| format!("{name}::{v}"))
            .collect::<Vec<_>>()
            .join(", ")
    ));
    code.push_str(
        "    /// `.name`.\n    pub fn name(self) -> &'static str {\n        match self {\n",
    );
    for (v, m) in variants.iter().zip(&e.members) {
        code.push_str(&format!(
            "            {name}::{v} => {},\n",
            rust_string(&m.name)
        ));
    }
    code.push_str("        }\n    }\n");
    if let Some(values) = &values {
        let ty = match values.first() {
            Some(EnumValue::Int(_)) => "i64",
            _ => "&'static str",
        };
        code.push_str(&format!(
            "\n    /// `.value`.\n    pub fn value(self) -> {ty} {{\n        match self {{\n"
        ));
        for (v, value) in variants.iter().zip(values) {
            let text = match value {
                EnumValue::Str(s) => rust_string(s),
                EnumValue::Int(i) => i.to_string(),
            };
            code.push_str(&format!("            {name}::{v} => {text},\n"));
        }
        code.push_str("        }\n    }\n");
    }
    code.push_str("}\n");
    if serialize {
        code.push_str(&format!(
            "\n/// `json.dumps` writes a `StrEnum` or `IntEnum` member as its value.\nimpl serde::Serialize for {name} {{\n    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {{\n        serde::Serialize::serialize(&self.value(), s)\n    }}\n}}\n"
        ));
    }
    code
}

/// `reads`: the runtime makes the type from JSON too (issue #189).
fn derives(plain: bool, reads: bool) -> &'static str {
    match (plain, reads) {
        (true, true) => {
            "#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]\n"
        }
        (true, false) => "#[derive(Debug, Clone, PartialEq, serde::Serialize)]\n",
        (false, _) => "#[derive(Clone)]\n",
    }
}

/// The same for a type whose JSON is written by hand.
fn derives_but_json(plain: bool) -> &'static str {
    if plain {
        "#[derive(Debug, Clone, PartialEq)]\n"
    } else {
        derives(false, false)
    }
}

/// The `Deserialize` bound of a generic type that JSON gives: serde finds
/// none for a field with a function of its own ([`field_lines`]).
fn json_bound(generics: &str, (plain, reads): (bool, bool)) -> String {
    if !plain || !reads || generics.is_empty() {
        return String::new();
    }
    let bounds: Vec<String> = generics
        .trim_matches(['<', '>'])
        .split(", ")
        .map(|t| format!("{t}: serde::Deserialize<'de>"))
        .collect();
    format!("#[serde(bound(deserialize = \"{}\"))]\n", bounds.join(", "))
}

/// `reads`: a field the text leaves out is `None`; one that is `null` is a
/// value of its own type or none at all (`js::json_given`).
fn field_lines(
    fields: &[FieldCode],
    indent: &str,
    public: bool,
    (plain, reads): (bool, bool),
) -> String {
    let mut code = String::new();
    for f in fields {
        if plain {
            if f.skip {
                code.push_str(&format!("{indent}#[serde(skip)]\n"));
            } else if names::bare(&f.rust_name) != f.ts_name {
                code.push_str(&format!(
                    "{indent}#[serde(rename = {})]\n",
                    rust_string(&f.ts_name)
                ));
            }
            if f.skip_none && !f.skip {
                let read = if reads {
                    ", default, deserialize_with = \"crate::js::json_given\""
                } else {
                    ""
                };
                code.push_str(&format!(
                    "{indent}#[serde(skip_serializing_if = \"Option::is_none\"{read})]\n"
                ));
            }
        }
        let vis = if public { "pub " } else { "" };
        code.push_str(&format!(
            "{indent}{vis}{}: {},\n",
            f.rust_name,
            f.ty.owned()
        ));
    }
    code
}

/// ` where T: {bound}` for the type parameters that `types`, the Rust text
/// of types, name; nothing when they name none.
fn where_used(
    type_params: &[String],
    types: impl IntoIterator<Item = String>,
    bound: &str,
) -> String {
    let mut used = BTreeSet::new();
    for ty in types {
        used.extend(refused::named_in(&ty, "").map(|(_, name)| name.to_string()));
    }
    let bounds: Vec<String> = (type_params.iter())
        .filter(|param| used.contains(*param))
        .map(|param| format!("{param}: {bound}"))
        .collect();
    if bounds.is_empty() {
        return String::new();
    }
    format!(" where {}", bounds.join(", "))
}

/// A struct for a class or an object type. `debug`: it gets a `Debug`
/// when none can be derived, too. `sequence`: a Python `NamedTuple` whose
/// fields are all plain, which `json.dumps` writes as a list of its
/// fields, not an object.
/// `bounded` is `generics` with what the declaration asks of each
/// parameter (`<K: Eq + std::hash::Hash, V>` for `<K, V>`).
fn struct_code(
    name: &str,
    (bounded, generics): (&str, &str),
    type_params: &[String],
    fields: &[FieldCode],
    (plain, reads): (bool, bool),
    debug: bool,
    sequence: bool,
) -> String {
    let sequence = sequence && plain;
    let mut code = String::from(if sequence {
        derives_but_json(plain)
    } else {
        derives(plain, reads)
    });
    if !sequence {
        code.push_str(&json_bound(generics, (plain, reads)));
    }
    if fields.is_empty() {
        code.push_str(&format!("pub struct {name}{bounded} {{}}\n"));
    } else {
        code.push_str(&format!("pub struct {name}{bounded} {{\n"));
        code.push_str(&field_lines(
            fields,
            "    ",
            true,
            (plain && !sequence, reads),
        ));
        code.push_str("}\n");
    }
    if sequence {
        // Not the field for the parameters none of them uses.
        let items: Vec<&FieldCode> = fields.iter().filter(|f| !f.skip).collect();
        let bounds = where_used(
            type_params,
            items.iter().map(|f| f.ty.owned()),
            "serde::Serialize",
        );
        // The method's own parameter: one of the type may have its name,
        // which Rust refuses (E0403). The other names of the body are safe:
        // no parameter is called `Result` (`name_params`), and the `use`
        // hides one called `SerializeTuple`, which the body does not name.
        let out = names::unique("S".to_string(), |n| type_params.iter().any(|p| p == n));
        code.push_str(&format!(
            "\n/// `json.dumps` writes a NamedTuple as a list of its fields.\nimpl{bounded} serde::Serialize for {name}{generics}{bounds} {{\n    fn serialize<{out}: serde::Serializer>(&self, s: {out}) -> Result<{out}::Ok, {out}::Error> {{\n        use serde::ser::SerializeTuple;\n        let mut items = s.serialize_tuple({})?;\n",
            items.len()
        ));
        for f in items {
            code.push_str(&format!(
                "        items.serialize_element(&self.{})?;\n",
                f.rust_name
            ));
        }
        code.push_str("        items.end()\n    }\n}\n");
    }
    if debug && !plain {
        code.push_str(&debug_code(name, (bounded, generics)));
    }
    code
}

fn tagged_code(
    name: &str,
    (bounded, generics): (&str, &str),
    type_params: &[String],
    tag: &str,
    variants: &[Variant],
    (plain, reads): (bool, bool),
    tag_enum: Option<&LiteralEnum>,
) -> String {
    // serde writes a tag as a string only.
    let by_serde = variants.iter().all(|v| v.value.is_string());
    let mut code = String::from(if by_serde {
        derives(plain, reads)
    } else {
        derives_but_json(plain)
    });
    if by_serde {
        code.push_str(&json_bound(generics, (plain, reads)));
    }
    if plain && by_serde {
        code.push_str(&format!("#[serde(tag = {})]\n", rust_string(tag)));
    }
    code.push_str(&format!("pub enum {name}{bounded} {{\n"));
    for v in variants {
        if let Some(value) = v.value.as_str().filter(|_| plain) {
            code.push_str(&format!("    #[serde(rename = {})]\n", rust_string(value)));
        }
        if v.fields.is_empty() {
            code.push_str(&format!("    {},\n", v.name));
        } else {
            code.push_str(&format!("    {} {{\n", v.name));
            code.push_str(&field_lines(
                &v.fields,
                "        ",
                false,
                (plain && by_serde, reads),
            ));
            code.push_str("    },\n");
        }
    }
    code.push_str("}\n\n");
    code.push_str(&format!("impl{bounded} {name}{generics} {{\n"));
    let tag_fn = names::value(names::snake(tag));
    let tag_ty = match variants.first().map(|v| &v.value) {
        Some(serde_json::Value::Bool(_)) => "bool",
        Some(serde_json::Value::Number(_)) => "f64",
        _ => tag_enum.map_or("&'static str", |e| e.path.as_str()),
    };
    code.push_str(&format!(
        "    /// `.{}` of the TypeScript value.\n    pub fn {tag_fn}(&self) -> {tag_ty} {{\n        match self {{\n",
        escape_controls(tag)
    ));
    for v in variants {
        let result = match (tag_enum, v.value.as_str()) {
            (Some(e), Some(value)) => format!("{}::{}", e.path, e.variants[value]),
            _ => tag_value(&v.value),
        };
        code.push_str(&format!(
            "            {name}::{} {{ .. }} => {result},\n",
            v.name
        ));
    }
    code.push_str("        }\n    }\n");
    // Fields every variant has, with the same type: an accessor each. The
    // Rust name alone may stand for another field: `x_` and `x` are `x` and
    // `x2` in the order each variant lists them (issue #244).
    if let Some(first) = variants.first() {
        for field in &first.fields {
            let everywhere = variants.iter().all(|v| {
                v.fields.iter().any(|f| {
                    f.ts_name == field.ts_name && f.rust_name == field.rust_name && f.ty == field.ty
                })
            });
            if !everywhere || field.rust_name == tag_fn {
                continue;
            }
            let arms: Vec<String> = variants
                .iter()
                .map(|v| format!("{name}::{} {{ {}, .. }}", v.name, field.rust_name))
                .collect();
            let ty = field.ty.owned();
            // Without it `.clone()` of a `&T` is a `&T`, not a `T`.
            let bounds = where_used(type_params, [ty.clone()], "Clone");
            code.push_str(&format!(
                "\n    /// `.{}` (every variant has it).\n    pub fn {}(&self) -> {ty}{bounds} {{\n        match self {{\n            {} => {}.clone(),\n        }}\n    }}\n",
                escape_controls(&field.ts_name),
                field.rust_name,
                arms.join("\n            | "),
                field.rust_name
            ));
        }
    }
    code.push_str("}\n");
    if plain && !by_serde {
        code.push_str(&tagged_json(name, (bounded, generics), tag, variants));
    }
    code
}

/// The Rust literal of a tag's value.
fn tag_value(value: &serde_json::Value) -> String {
    match value {
        serde_json::Value::String(text) => rust_string(text),
        serde_json::Value::Number(n) => format!("{:?}", n.as_f64().unwrap_or(f64::NAN)),
        other => other.to_string(),
    }
}

/// The JSON of a union whose tag is a boolean or a number, as
/// `JSON.stringify` writes the object: the tag as what it is, where the
/// source has it among the fields, and no field for one that is absent.
fn tagged_json(
    name: &str,
    (bounded, generics): (&str, &str),
    tag: &str,
    variants: &[Variant],
) -> String {
    // `<K: Eq + std::hash::Hash, V>`: each one has to be written, too.
    let bounded = bounded.trim_matches(['<', '>']).split(", ");
    let bounded = (bounded.filter(|p| !p.is_empty()))
        .map(|p| {
            format!(
                "{p}{} serde::Serialize",
                if p.contains(':') { " +" } else { ":" }
            )
        })
        .collect::<Vec<_>>();
    // The method has a parameter of its own.
    let to = names::unique("S".to_string(), |n| {
        (bounded.iter()).any(|p| p.split(':').next() == Some(n))
    });
    let bounded = self::generics(&bounded);
    let mut code = format!(
        "\n/// As the TypeScript value: `{}` is no string, which serde's own tags are.\nimpl{bounded} serde::Serialize for {name}{generics} {{\n    fn serialize<{to}: serde::Serializer>(&self, s: {to}) -> Result<{to}::Ok, {to}::Error> {{\n        use serde::ser::SerializeMap;\n        let mut object = s.serialize_map(None)?;\n        match self {{\n",
        escape_controls(tag)
    );
    for v in variants {
        // Names of their own: a field can have the name `object` or `s`,
        // and the enum that of `S` or `SerializeMap`.
        let held: Vec<String> = (v.fields.iter().enumerate())
            .map(|(i, f)| format!("{}: f{i}", f.rust_name))
            .collect();
        let held = match held.as_slice() {
            [] => String::new(),
            held => format!(" {{ {} }}", held.join(", ")),
        };
        code.push_str(&format!("            Self::{}{held} => {{\n", v.name));
        let mut lines: Vec<String> = (v.fields.iter().enumerate())
            .map(|(i, f)| {
                let entry = format!(
                    "object.serialize_entry({}, f{i})?;",
                    rust_string(&f.ts_name)
                );
                match f.skip_none {
                    true => format!(
                        "if f{i}.is_some() {{\n                    {entry}\n                }}"
                    ),
                    false => entry,
                }
            })
            .collect();
        lines.insert(
            v.tag_at,
            format!(
                "object.serialize_entry({}, &{})?;",
                rust_string(tag),
                tag_value(&v.value)
            ),
        );
        for line in lines {
            code.push_str(&format!("                {line}\n"));
        }
        code.push_str("            }\n");
    }
    code.push_str("        }\n        object.end()\n    }\n}\n");
    code
}
