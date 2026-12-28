//! The intermediate representation a language frontend emits and the
//! skeleton generator reads (`docs/ir.md`). One [`Program`] holds every
//! module of a project: its imports, declarations with their types, the
//! source text of every function, and the constructs the frontend could not
//! represent.
//!
//! Types are those the frontend's type checker settled on, so inferred
//! return types are filled in. Language-specific details live in fields
//! that other frontends may leave empty (`throws`, `mutates_this`, ...).
//!
//! The TypeScript frontend (`frontends/ts/extract.mjs`), the Python
//! frontend (`frontends/python/extract.py`) and the Go frontend
//! (`frontends/go`) write this as JSON; unknown fields are refused so the
//! sides cannot drift apart silently. The C frontend ([`crate::frontend_c`])
//! builds it in rustport from clang's syntax tree. Fields only one language
//! fills are left out of the JSON when empty, so the other languages'
//! documents do not change (the C and Go additions keep `schema_version` 2
//! for that reason).

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::text::escape_controls;

/// Version of the JSON form. A frontend that writes another version is
/// refused. 2 added the Python fields (`main_guard`, `enum` items,
/// decorators, `raises`, observed types and the `int`, `float`, `num`,
/// `counter`, `default_dict` and `runtime` types).
pub const SCHEMA_VERSION: u32 = 2;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Program {
    pub schema_version: u32,
    /// `typescript`, `python`, `c` or `go`.
    pub lang: String,
    /// The frontend and the compiler it used, e.g. `typescript 6.0.3`,
    /// `python 3.12.3`, `clang 18.1.3, c2rust 0.22.1`, `go 1.27.5`.
    pub frontend: String,
    /// Sorted by file.
    pub modules: Vec<Module>,
    /// Constructs no item could represent. Nothing is dropped silently:
    /// whatever is not in `modules` is listed here.
    pub unsupported: Vec<Unsupported>,
    /// What the frontend could not settle and reports instead: a type hint
    /// that disagrees with the types seen while running the cases, a
    /// function whose types neither gives (Python).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
    /// Python: the file the program starts from (its `main_guard` runs),
    /// set by `convert` from the sample's `[original] run` (or the only
    /// module with a `main_guard`); the frontend leaves it out. TypeScript:
    /// the file `run` gives `node`, set the same way. C and Go:
    /// the file that defines `main` (Go: of the root `package main`), set
    /// by the frontend.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entry: Option<String>,
    /// Python: the `re.search`/`re.match` calls (also of a compiled
    /// pattern) whose pattern has a `$` that is not MULTILINE and that the
    /// converted code must make through `py::re::search`/`py::re::match_`
    /// (issue #57). The slot whose source holds such a line must call one.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub regex_helper_calls: Vec<SourceLine>,
    /// TypeScript, in a program that uses `JSON.parse`: where a value whose
    /// type the checker does not know (`any`, `unknown`) gets a declared
    /// one (`JSON.parse(text) as Todo[]`), with that type (issue #189).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub json_reads: Vec<JsonRead>,
    /// C: the standard functions the program calls whose runtime functions
    /// the prompts describe only to programs that call them (`sscanf`,
    /// `getline`, `rand`; `skeleton::RUNTIME_C_ON_USE`), sorted (issue
    /// #184). Go: the same for `fmt.Scan` and its forms
    /// (`skeleton::RUNTIME_GO_SCAN`, issue #312).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub library_calls: Vec<String>,
    /// C: the functions that run before `main` without a call
    /// (`__attribute__((constructor))`), in the order they run (issue #316).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub before_main: Vec<FunctionName>,
    /// The same for those that run when the program ends (`destructor`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub at_exit: Vec<FunctionName>,
    /// Python: the patterns with a `$` that is not MULTILINE that the
    /// rules write as a static of their module (issue #182), sorted by
    /// file and place. Their calls are in no `regex_helper_calls`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub regex_patterns: Vec<RegexPattern>,
    /// Python: the uses of `os.path`, `os.getcwd` and `time.sleep` that
    /// `py::ospath` and `py::time` serve (issue #256), sorted by file and
    /// line. The prompt of the code that holds such a line names the
    /// function.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub system_calls: Vec<SystemCall>,
    /// Python: what the code that the entry point reaches uses and the
    /// converted program would not have (issue #271), sorted by file and
    /// line. `convert` stops for it before any model call. What only code
    /// that nothing reaches uses is not here.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub outside_uses: Vec<OutsideUse>,
    /// TypeScript: the members of enums of another file that the code names
    /// (all of them where it takes the enum itself), sorted by file and
    /// place (issue #271). The prompt of code shows its own file only.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub enum_values: Vec<EnumValue>,
    /// Python: the calls of the built-in `sum` whose items are not known
    /// to be all ints. CPython adds floats there with a correction, which
    /// only `py::sum` does (issue #188).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub float_sums: Vec<SourceLine>,
    /// TypeScript: where an `async` function starts and where a promise is
    /// waited for (issue #269), sorted by file and line. All of it runs in
    /// order, so the skeleton has plain functions and calls there.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub waits: Vec<SourceLine>,
    /// Python: the lines that name the built-in `input` (issue #250).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub inputs: Vec<SourceLine>,
    /// TypeScript: where the program changes what a function gave it, which
    /// Rust gives as a copy (issue #156), sorted by file and line.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub copy_changes: Vec<CopyChange>,
    /// TypeScript: the calls of `console.log` and its like that print more
    /// than one text, and how Node shows the values (issue #268).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub prints: Vec<Print>,
    /// Python: the version that ran the sample's cases (`3.12.3`), set by
    /// `convert`. The frontend may run with another one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub python: Option<String>,
}

/// Python: one use of a standard function the runtime has in a module of
/// its own.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SystemCall {
    pub file: String,
    pub line: u32,
    /// Its name with the module, `os.path.join`, by whatever name the
    /// program imports it.
    pub call: String,
}

/// TypeScript: what one member of an enum of another file is, where the
/// code names it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EnumValue {
    pub file: String,
    pub line: u32,
    /// The file that declares the enum, and its name there.
    pub declared: String,
    #[serde(rename = "enum")]
    pub enum_name: String,
    /// As the code names it: `MatchResult.HomeWin`, `Level["odd one"]`.
    pub member: String,
    /// `"H"` (with the quotes) or `5`.
    pub value: String,
}

/// Python: one place that uses something the converted program would not
/// have.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OutsideUse {
    pub file: String,
    pub line: u32,
    pub kind: OutsideKind,
    /// What it is, by its own name whatever the program calls it:
    /// `datetime.datetime.now`, `click.command`, `tkinter.*` (a star
    /// import), `.store` (an import), `eval`, `@timed`, `class A(B, C)`.
    pub name: String,
}

/// The kind of an [`OutsideUse`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OutsideKind {
    /// A name of a standard module the runtime does not have.
    Standard,
    /// A function of `os`, `os.path` or `time` the runtime has, but that
    /// came with a star (`from common import *`, `from time import *`): the
    /// rules read only what a file imports from them itself.
    StarImport,
    /// A name of a package.
    Package,
    /// An import of the project's own that no source file answers.
    ProjectModule,
    /// `eval`, `exec`, `compile`, `__import__`.
    RunTimeCode,
    /// A construct the rules leave out where no compile error shows it: a
    /// decorator of the project, a second base class, a metaclass, a
    /// method that answers for names the class does not define.
    Construct,
}

/// One thing of [`Program::outside_uses`] and every place that uses it.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct OutsideName<'a> {
    pub kind: OutsideKind,
    pub name: &'a str,
    /// `main.py:12`, each line once.
    pub places: Vec<String>,
}

/// Places [`OutsideName`] shows on one line.
const SHOWN_PLACES: usize = 3;

impl std::fmt::Display for OutsideName<'_> {
    /// `datetime.datetime.now: main.py:12, store.py:3, store.py:9 외 2곳`.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let shown = &self.places[..self.places.len().min(SHOWN_PLACES)];
        write!(f, "{}: {}", escape_controls(self.name), shown.join(", "))?;
        match self.places.len() - shown.len() {
            0 => Ok(()),
            rest => write!(f, " 외 {rest}곳"),
        }
    }
}

/// A value of unknown type that gets a declared type ([`Program::json_reads`]).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct JsonRead {
    pub file: String,
    pub line: u32,
    pub ty: Type,
    /// No code of the program could show a key that `ty`, or an object type
    /// in it, does not declare. Not set when the frontend cannot tell.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub keys_unseen: bool,
}

/// Python: a pattern the frontend translated for the runtime's
/// `py::pattern::Pattern`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RegexPattern {
    pub file: String,
    /// The line of the `re` call that holds the pattern.
    pub line: u32,
    /// The name the call is assigned to (a module constant, a class
    /// attribute, a local); `None` for one used where it is written.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// `name` is a module constant ([`Item::Const`]).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub constant: bool,
    /// `name` is an attribute of this class (not among its `fields`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub class: Option<String>,
    /// The call, `re.compile('^\\d+$')`.
    pub source: String,
    /// The pattern for the regex crate, to run on the text with a NUL for
    /// every newline but a final one.
    pub rust: String,
    /// The names of its named groups and their numbers.
    pub groups: Vec<(String, u32)>,
    /// Whether `findall`, `finditer`, `split` and `sub` are exact.
    pub repeats: bool,
    /// The lines of the calls that use it.
    pub uses: Vec<u32>,
}

/// TypeScript: a change of what a function, a method or a getter gave
/// (`Config.getInstance().set("fast")`, `bank.get("ann").deposit(5)`), which
/// is still a top-level value or a part of its object there.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CopyChange {
    pub file: String,
    pub line: u32,
    /// The function, method or getter that gave the value.
    pub from: String,
    /// The module constants ([`Item::Const`]) it may be, or be a part of.
    pub values: Vec<ConstRef>,
    /// It is a part of the object that `from` was called on.
    pub of_object: bool,
    /// `from` was called through an interface that is a trait in Rust
    /// ([`Interface::objects`]), which shows no field of the object.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub by_interface: bool,
}

/// TypeScript: a call of `console.log`, `info`, `debug`, `error` or `warn`
/// that prints something other than one text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Print {
    pub file: String,
    pub line: u32,
    /// The arguments that are not of a plain text, number or boolean type.
    pub shapes: Vec<PrintedShape>,
}

/// How Node shows an argument, as a type: `Task { id: number, note?:
/// string }` with the keys in the order they are made and the name of the
/// class.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PrintedShape {
    /// The argument as it is written.
    pub text: String,
    pub shape: String,
}

/// A constant of a module, by the name of its item (`Config.instance`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConstRef {
    pub file: String,
    pub name: String,
}

/// A function of the program: the file of its module, and its name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FunctionName {
    pub file: String,
    pub name: String,
}

/// A line of a source file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SourceLine {
    pub file: String,
    pub line: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Module {
    /// Path relative to the source folder, `/`-separated (`report.ts`).
    pub file: String,
    pub imports: Vec<Import>,
    /// Declarations in source order.
    pub items: Vec<Item>,
    /// Top-level statements that are not declarations, in source order: the
    /// code that runs when the module is loaded (an entry point's call to
    /// `main`).
    pub statements: Vec<Snippet>,
    /// Python: the body of `if __name__ == "__main__":`, which runs only
    /// when this module is the program's entry file. Not in `statements`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub main_guard: Option<Snippet>,
    /// C: the `#define`s of the module's files (its `.c` and `.h`) that
    /// are not a constant item (function-like macros, initializer lists,
    /// expressions), as written. Include guards are left out.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub macros: Vec<Snippet>,
    /// C: the project files the module's files `#include "..."`, directly
    /// or through other project headers, as paths relative to the source
    /// folder in the order first reached, without the module's own files.
    /// Its prompts show them (issue #37): a header of `#define`s and
    /// prototypes has no module of its own.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub includes: Vec<String>,
    /// TypeScript: the file-making calls of the top-level `statements`
    /// ([`Function::file_modes`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub file_modes: Vec<FileMode>,
    /// Go: the package the file belongs to. Every file of a package shares
    /// its names, so the skeleton makes one Rust module per package.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub package: Option<Package>,
}

/// Go: a package of the module.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Package {
    /// The package folder relative to the source folder, `.` for the
    /// module root.
    pub dir: String,
    /// The name of its package clause (`main`, `stock`).
    pub name: String,
    /// Its import path (`invstock/internal/stock`).
    pub path: String,
    /// Its place among the project packages in Go's package
    /// initialization order, as Go 1.27.5 runs it (the frontend's
    /// `initorder.go`, issue #60).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub init_rank: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Import {
    /// The module specifier as written (`./ledger.ts`, `node:fs`; Go: the
    /// import path).
    pub from: String,
    /// The project file it names, relative to the source folder; `None` for
    /// runtime modules (`node:fs`). Go: the package folder.
    pub file: Option<String>,
    pub names: Vec<ImportedName>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImportedName {
    /// Exported name, `default` for a default import, `*` for a namespace.
    pub name: String,
    /// Local name.
    pub alias: String,
    /// Only used as a type.
    pub type_only: bool,
}

/// A position in a source file: 1-based lines and columns.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Span {
    pub line: u32,
    pub column: u32,
    pub end_line: u32,
}

/// Source text with its position.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Snippet {
    pub span: Span,
    pub source: String,
    /// Go: the file of a method written in another file than its type
    /// (the span is in that file).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "item", rename_all = "snake_case")]
pub enum Item {
    TypeAlias(TypeAlias),
    Interface(Interface),
    Class(Box<Class>),
    Function(Function),
    Const(Const),
    /// Python: a class derived from `Enum` (or `IntEnum`, `StrEnum`).
    Enum(EnumDecl),
}

impl Item {
    /// Whether the item declares a type (a class and an enum are a type
    /// and a value).
    pub fn is_type(&self) -> bool {
        !matches!(self, Item::Function(_) | Item::Const(_))
    }

    /// Whether the item is a name that expressions use.
    pub fn is_value(&self) -> bool {
        !matches!(self, Item::TypeAlias(_) | Item::Interface(_))
    }

    pub fn name(&self) -> &str {
        match self {
            Item::TypeAlias(t) => &t.name,
            Item::Interface(i) => &i.name,
            Item::Class(c) => &c.name,
            Item::Function(f) => &f.name,
            Item::Const(c) => &c.name,
            Item::Enum(e) => &e.name,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EnumDecl {
    pub name: String,
    pub exported: bool,
    /// `Enum`, `IntEnum` or `StrEnum`; for C `int`.
    pub base: String,
    /// Members in source order.
    pub members: Vec<EnumMember>,
    pub snippet: Snippet,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EnumMember {
    pub name: String,
    /// The value when it is a literal (string, number, boolean); `auto()`
    /// and other expressions give `null`, with the text in `source`.
    pub value: Option<serde_json::Value>,
    pub source: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TypeAlias {
    pub name: String,
    pub exported: bool,
    pub type_params: Vec<String>,
    /// The aliased type, expanded one level (the alias itself is not named
    /// inside its own definition).
    pub ty: Type,
    pub snippet: Snippet,
    /// Go: a defined type (`type Op int`), a type of its own with `ty` as
    /// its underlying type, not an alias (`type A = B`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub defined: bool,
    /// Go: the methods of a defined type.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub methods: Vec<Method>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Interface {
    pub name: String,
    pub exported: bool,
    pub type_params: Vec<String>,
    /// Every property, inherited ones included, in declaration order.
    pub fields: Vec<Field>,
    pub snippet: Snippet,
    /// The methods an interface asks for. Go: all it has. TypeScript: those
    /// of an interface with `objects`; in any other one a method is a field
    /// that holds a function.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub methods: Vec<Method>,
    /// Go: a package variable may hold values of the interface (`var
    /// registry = map[string]Handler{..}`), so they are shared handles in
    /// Rust (issue #104).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub shared: bool,
    /// TypeScript: the program uses objects of its classes as this
    /// interface (issue #157).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub objects: Option<ClassObjects>,
}

/// The objects behind an [`Interface`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClassObjects {
    /// The classes, `implements` or not: an object of each goes where the
    /// interface is expected.
    pub classes: Vec<ClassRef>,
    /// The properties the program may change through the interface.
    pub changed: Vec<String>,
    /// Where an object that may have other names goes to a function that
    /// runs other code of the program and only borrows it, since another
    /// call has no more than a borrow to give (`main.ts:12`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lent: Option<String>,
    /// Why no trait can stand for the interface, and where (`an object used
    /// again after it is handed over, main.ts:12`). `methods` is empty then.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refused: Option<String>,
}

/// A class of the program.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClassRef {
    pub name: String,
    pub file: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Field {
    pub name: String,
    /// Without the `undefined` an optional property adds.
    pub ty: Type,
    /// `name?:` (may be absent).
    pub optional: bool,
    pub readonly: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Class {
    pub name: String,
    pub exported: bool,
    pub type_params: Vec<String>,
    /// The base class, when it has one.
    pub extends: Option<Type>,
    /// Names of the classes above it up to the runtime `Error`, most derived
    /// first, when it is an error class (`extends Error`, directly or not):
    /// `["UsageError", "Error"]`. Empty otherwise.
    pub error_chain: Vec<String>,
    /// TypeScript: what the constructor of an error class gives its `name`
    /// (issue #156): the source of the value (`"AppError"`), or
    /// `constructor.name` for the name of the class that is made
    /// (`this.constructor.name`, `new.target.name`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sets_name: Option<String>,
    pub fields: Vec<ClassField>,
    pub constructor: Option<Function>,
    pub methods: Vec<Method>,
    pub snippet: Snippet,
    /// Python: the class decorators by name (`dataclass`). A dataclass's
    /// `constructor` is the generated `__init__`: one parameter per field,
    /// with the field's default.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub decorators: Vec<String>,
    /// Python: a `typing.NamedTuple` class (`class Pair(NamedTuple)`):
    /// its fields are the annotated names, and its `constructor` is the
    /// generated one, one parameter per field with the field's default,
    /// as for a dataclass.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub named_tuple: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClassField {
    /// Without the `#` of a private name.
    pub name: String,
    pub ty: Type,
    pub optional: bool,
    pub readonly: bool,
    pub is_static: bool,
    /// `#name` or `private`.
    pub private: bool,
    /// The initializer as written (`= 0` gives `0`).
    pub initializer: Option<String>,
    /// Python: a class attribute the program changes, all of whose stores
    /// the frontend knows (issue #182): state of the class's module, not a
    /// constant. Its `initializer` is a number, `True`, `False`, a JSON
    /// string or an empty container.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub mutated: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Method {
    /// Its name is the method name, without the `#` of a private name.
    pub function: Function,
    pub is_static: bool,
    pub private: bool,
    /// The method changes `this`: it assigns to a property of `this`, calls
    /// a changing method (`push`, `set`, ...) on something reached from
    /// `this`, or calls a method of this class that does. Go: the method
    /// has a pointer receiver (`func (l *Ledger)`, stage 4 decision 4).
    pub mutates_this: bool,
    /// Python: the method decorators by name (`property`, `staticmethod`,
    /// `classmethod`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub decorators: Vec<String>,
    /// TypeScript: the method gives back the object it is called on
    /// (`return this`, issue #156), so that calls can be chained.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub returns_this: bool,
    /// TypeScript: `get size()` or `set size(v)` (issue #156).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub accessor: Option<Accessor>,
    /// Go: a call may change what other holders of the receiver see:
    /// anything a pointer receiver points at, or what the copy a value
    /// receiver gets still shares (a map's entries); a use the frontend
    /// does not know counts (issue #104).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub writes_receiver: bool,
    /// Go: a call may leave the pointer it is called on somewhere
    /// (`a.Add("help", &help{app: a})`), and values of the type are shared
    /// by pointers (issue #245).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub keeps_receiver: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Accessor {
    Get,
    Set,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Function {
    pub name: String,
    pub exported: bool,
    pub type_params: Vec<String>,
    pub params: Vec<Param>,
    /// For a generator, the generator type; `void` when nothing is returned.
    pub returns: Type,
    /// `function*`.
    pub generator: bool,
    /// TypeScript: `returns` is what its promise gives ([`Program::waits`]).
    pub is_async: bool,
    /// Defined as `const name = (...) => ...` or `const name = function`.
    pub arrow: bool,
    /// Whether a call can end in an exception: a `throw` not caught inside
    /// the function, a call to a project function that throws, or a runtime
    /// call known to throw (`readFileSync`, `JSON.parse`, ...).
    pub throws: bool,
    /// The whole declaration as written.
    pub snippet: Snippet,
    /// Python: the exception classes a call can end in (not caught inside),
    /// most derived names as written (`CsvSumError`, `ValueError`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub raises: Vec<String>,
    /// Python: why `throws` is set, one entry per cause with its line
    /// (`raise CsvSumError (line 52)`, `float() raises ValueError (line
    /// 50)`, `calls parse_value (line 90)`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub throws_because: Vec<String>,
    /// Python: the return types seen while running the cases (type names
    /// only, `docs/convert-python.md`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub observed_returns: Vec<String>,
    /// Python: the function's own decorators by name. C: `static` for a
    /// static function defined in a header, which every file including the
    /// header calls (the skeleton makes it `pub(crate)` and imports it), and
    /// `constructor` or `destructor` for one C runs by itself
    /// ([`Program::before_main`], [`Program::at_exit`]), which `src/main.rs`
    /// calls.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub decorators: Vec<String>,
    /// C: c2rust's machine translation of the function (unsafe Rust), a
    /// reference for the model only; never put in the crate (decision 2).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machine_translation: Option<String>,
    /// TypeScript and Go: every call in the function that makes a file or
    /// folder, with where its permission bits come from (issue #41, stage 4
    /// decision 7).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub file_modes: Vec<FileMode>,
    /// Go: the function returns a pointer it makes on the spot (`return
    /// &T{...}`, `new(T)`, or a local bound once to one of those; `nil`
    /// next to an error), so the caller owns the value and `*T` is `T`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub returns_fresh: bool,
    /// Go: the function gives back a pointer to a value it made, which it
    /// put somewhere else too (`a.Add("help", &help{app: a}); return a`):
    /// both are one value (issue #245). Not [`Function::returns_fresh`].
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub returns_kept: bool,
    /// Go: the function returns a value of a [`Interface::shared`]
    /// interface with no error beside it, and some return may give nil
    /// (`h := registry[name]; return h`), which a handle cannot say
    /// (issue #104).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub may_be_nil: bool,
    /// Go: a call may reach a method of a value package variables hold in
    /// a [`Interface::shared`] interface, through any chain of calls (a
    /// command that lists the registry it is in; issue #104).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub reentrant: bool,
}

/// TypeScript: one `writeFileSync`, `appendFileSync` or `mkdirSync` call
/// and where its permission bits come from, as the frontend's type checker
/// reads its options argument (issue #41). Go: one `os.WriteFile`,
/// `os.OpenFile`, `os.MkdirAll`, `os.Mkdir` or `os.Create` call and its
/// permission argument, as `go/types` resolves it. Python: one
/// `x.mkdir(..)` call, in its module's list, with `bound` only (`mode` is
/// always `None`; the answer check reads Python's writes from the
/// source). The answer check counts them; the rules cap the runtime's
/// writes with their bounds (issue #71).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FileMode {
    /// `writeFileSync`, `appendFileSync` or `mkdirSync`; Go: `os.WriteFile`
    /// and the other names above.
    pub call: String,
    pub line: u32,
    /// The options argument as written (one line, cut at 120 characters);
    /// `None` without one. Go: the permission argument.
    pub options: Option<String>,
    /// `None` when the call gives no mode: no options argument, a string
    /// as an encoding, an object whose type or value has no `mode`. Go:
    /// only `os.Create`, whose mode is always 0666.
    pub mode: Option<ModeSource>,
    /// The call is in a function literal of the function (Go `func(..)
    /// {..}`, a TypeScript arrow or function expression): only then may
    /// the answer call the runtime's write functions in a closure or a
    /// nested function (issue #69). Left out when false.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub in_function_literal: bool,
    /// Every permission bit the call can give (issue #71): the bits any
    /// value of its mode can have, the language's default where it gives
    /// none (TypeScript 0o666 for files, 0o777 for folders; Go's
    /// `os.Create` 0o666; Python's `Path.mkdir` 0o777, also for the
    /// parents `parents=True` makes). Left out when a value cannot be
    /// followed to constants (a parameter of a TypeScript function, a
    /// member, a call, `argv`): the rules then put no cap on that kind of
    /// call (`Skeleton::mode_caps`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bound: Option<u64>,
}

/// Where a call's permission bits come from. The answer meets it by
/// passing one of `names`, or every one of `literals` and `parts`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModeSource {
    /// Names that stand for the whole mode: a variable bound to it
    /// (`dirMode`), a parameter (`perm`), a member (`cfg.dirMode` by its
    /// last name), the options variable (`opts`), a callee (`makeOptions`).
    pub names: Vec<String>,
    /// The integer literals it is made of (every branch's).
    pub literals: Vec<u64>,
    /// The other names it is made of: a condition (`secret`), a branch's
    /// name.
    pub parts: Vec<String>,
    /// What the frontend followed: `literal`, `local`, `constant`,
    /// `parameter`, `destructuring`, `member`, `assignment`, `branch`,
    /// `expression`, `call`, `unknown`; Go also `global` (a package
    /// variable).
    pub from: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Param {
    /// The parameter name, or `arg<N>` for a destructuring pattern.
    pub name: String,
    pub ty: Type,
    /// `name?:`, without the `undefined` it adds to `ty`.
    pub optional: bool,
    /// `...name`; `ty` is the array type.
    pub rest: bool,
    /// The default value as written (`= 1` gives `1`).
    pub default: Option<String>,
    /// The pattern as written when the parameter destructures.
    pub pattern: Option<String>,
    /// The function changes what the parameter refers to (assigns to its
    /// properties or calls a changing method on it).
    pub mutated: bool,
    /// The function takes the value itself, not a borrow of it. TypeScript,
    /// Python, for a function type: the function given is there after the
    /// call has returned (put in a field, a module's state or a container,
    /// given back, used by a function that is). TypeScript, for the type of
    /// an interface with `objects`: an `Rc` of the object, because the
    /// function keeps it (in a field or a container, as its result, in a
    /// closure) or runs other code of the program, which may use the same
    /// one.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub kept: bool,
    /// Python: the types seen for this parameter while running the cases
    /// (type names only).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub observed: Vec<String>,
    /// Python: `*args` (`rest`) is a tuple, `**kwargs` is a dict of
    /// keyword arguments.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub keywords: bool,
    /// C: the function uses the pointer as an array (`p[i]`, `p + n`,
    /// `p++`), so its Rust type is a slice and needs a length. Also a
    /// pointer it passes on as an array: to `memset`, `memcpy`, `memmove`,
    /// `memcmp`, `qsort` or `bsearch`, to a project function that takes a
    /// slice there, or into a local pointer.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub indexed: bool,
    /// C: the function uses the pointer only as `*p` and `p->field` (one
    /// value), so a length name after it (`int *total, int n`) does not
    /// make it a slice.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub deref_only: bool,
    /// C: the function compares the pointer with NULL (`s == NULL`, `!s`,
    /// `if (s)`), so a caller may pass none: a reference or slice cannot
    /// say that, and the model writes the signature (`Option<&[u8]>`,
    /// issue #35). Go: compared with `nil`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub null_checked: bool,
    /// Go: the function needs its own value of the parameter: it appends
    /// to it, returns it, stores it (in a field, an element, a composite
    /// literal or a variable that does), or binds the name to another
    /// value. A slice or map so used is `Vec<T>` / `HashMap<K, V>` by value
    /// (stage 4 decision 4). Taking a slice of itself (`p = p[1:]`) does
    /// not count.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub owned: bool,
}

/// C: a length parameter by its name (`n`, `len`, `count`, `size`,
/// `nfiles`), which makes a pointer before it a slice (`int *a, int n`).
pub fn is_length_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower == "n"
        || ["len", "count", "size", "nmemb"]
            .iter()
            .any(|w| lower.contains(w))
        || (lower.starts_with('n')
            && lower.len() > 1
            && lower.len() <= 8
            && lower.chars().all(|c| c.is_ascii_lowercase()))
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Const {
    pub name: String,
    pub exported: bool,
    pub ty: Type,
    /// The value when the initializer is a plain literal (string, number,
    /// boolean, or a template without substitutions), in its evaluated form.
    /// C: also a table of string literals, an array with an entry for each
    /// element: the text, or `null` for `NULL` (issue #160).
    pub literal: Option<serde_json::Value>,
    /// Some code changes the value in place (assigns into it, calls a
    /// changing method on it, or passes it where a function changes its
    /// parameter), also through another name that refers into it, or
    /// assigns another value to it (a TypeScript `let`). Such a constant is
    /// shared state in Rust (`docs/convert.md`). C: a variable not declared
    /// `const`, unless it is a table of string literals the program only
    /// reads.
    #[serde(default)]
    pub mutated: bool,
    pub snippet: Snippet,
    /// TypeScript: the file-making calls in the value, as for a function
    /// ([`Function::file_modes`]); a constant holding a function made by a
    /// call (`withLock((p) => writeFileSync(..))`) is that function
    /// (issue #43). Go: those of a package variable's initializer.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub file_modes: Vec<FileMode>,
    /// Go: a package variable (`var`), not a `const`; `mutated` tells
    /// whether code changes it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub variable: bool,
    /// Go: the place of the variable's initial value in its package's
    /// `go/types` `Info.InitOrder` (issue #55).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub init_order: Option<u32>,
    /// Go: the initial value is the same whenever it is computed (none, a
    /// constant expression, or one without a call that reads no package
    /// variable and holds nothing shared), so it may be computed where it
    /// is read, or once at the first use of a variable the code changes
    /// (its state). The default, `false`, is Go's: computed before `main`
    /// (issue #64).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub plain: bool,
    /// Go: the initial value is one `errors.New` of this constant text and
    /// nothing else (no wrapping call, no `fmt.Errorf`); the rules write it
    /// as the package's sentinel. Any other `error` variable is computed
    /// like the rest (review of PR #66).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_text: Option<String>,
    /// Go: the variable's address only ever goes to `flag.*Var` as its
    /// destination (`flag.StringVar(&name, ..)`). The rules keep it in the
    /// runtime's shared `go::Ptr`, which the runtime's flag functions
    /// write, computed once in a cell (issue #67).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub flag_target: bool,
    /// TypeScript: the names one top-level destructuring binds (`const
    /// [a, b] = f()`), in source order and the same list on the constant of
    /// each: one value is computed for them together. Empty for a
    /// constant of its own, a pattern of one name among them (issue #155).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pattern: Vec<String>,
    /// TypeScript and Python: the first value depends on when it is
    /// computed (it calls code that prints, reads a file or throws, or it
    /// reads a variable the program changes): it is computed once, at its
    /// place among the module's top-level statements. The default, `false`:
    /// the value is the same whenever it is computed (issues #155, #294).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub in_order: bool,
}

impl Const {
    /// Go: a package variable computed once in its package's
    /// initialization, in `init_order`, before `init` and `main`: every
    /// one with an initial value but a [`Const::plain`] one (a cell in the
    /// skeleton; issue #64, after #55 and #60).
    pub fn before_main(&self) -> bool {
        self.variable && !self.plain && self.init_order.is_some()
    }
}

/// A type as the checker sees it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Type {
    Number,
    String,
    Boolean,
    Bigint,
    Void,
    Undefined,
    Null,
    Unknown,
    Any,
    Never,
    /// A string, number or boolean literal type.
    Literal {
        value: serde_json::Value,
    },
    Array {
        element: Box<Type>,
    },
    Tuple {
        elements: Vec<Type>,
    },
    Map {
        key: Box<Type>,
        value: Box<Type>,
    },
    Set {
        element: Box<Type>,
    },
    Record {
        key: Box<Type>,
        value: Box<Type>,
    },
    Union {
        types: Vec<Type>,
    },
    Intersection {
        types: Vec<Type>,
    },
    /// An anonymous object type (a type literal, `Pick<...>`, an object
    /// literal's inferred type).
    Object {
        fields: Vec<Field>,
    },
    /// A function type. A parameter's `mutated` and `throws` say what some
    /// function of that type in the program does.
    Function {
        params: Vec<Param>,
        returns: Box<Type>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        throws: bool,
    },
    /// A type declared in the project (interface, class or type alias).
    Named {
        name: String,
        file: String,
        args: Vec<Type>,
    },
    /// A type parameter of the enclosing declaration.
    TypeParam {
        name: String,
    },
    /// What a generator yields.
    Generator {
        element: Box<Type>,
    },
    Regexp,
    /// The runtime `Error` class.
    Error,
    /// Anything else, as the checker prints it.
    Other {
        text: String,
    },
    /// Python `int`.
    Int,
    /// Python `float`.
    Float,
    /// A Python number that is sometimes an `int` and sometimes a `float`
    /// (prints `3` or `3.0`).
    Num,
    /// `collections.Counter`: keys and counts.
    Counter {
        key: Box<Type>,
        value: Box<Type>,
    },
    /// `collections.defaultdict`.
    DefaultDict {
        key: Box<Type>,
        value: Box<Type>,
    },
    /// A type of a standard module the runtime stands in for
    /// (`typing.TextIO`, `csv.DictReader`, `argparse.Namespace`,
    /// `pathlib.Path`), with its type arguments. C: `FILE`.
    Runtime {
        name: String,
        args: Vec<Type>,
    },
    /// C: an integer type by its width and sign on x86_64 Linux, with the
    /// name it was written with once project typedefs are resolved
    /// (`size_t`, `unsigned long`, `uint32_t`). `char` is an unsigned byte
    /// (decision 3).
    CInt {
        bits: u8,
        signed: bool,
        name: String,
    },
    /// C: `float` (32 bits) or `double` (64).
    CFloat {
        bits: u8,
    },
    /// C: a pointer; `const_target` for a pointer to `const` (`const char
    /// *`).
    CPointer {
        target: Box<Type>,
        const_target: bool,
    },
    /// C: an array; `len` is `None` for `T[]` (a flexible array member).
    CArray {
        element: Box<Type>,
        len: Option<u64>,
    },
    /// Go: an integer type by its width and sign on linux/amd64, with the
    /// name it is written with (`int`, `int64`, `byte`, `rune`).
    GoInt {
        bits: u8,
        signed: bool,
        name: String,
    },
    /// Go: `float32` or `float64`.
    GoFloat {
        bits: u8,
    },
    /// Go: a slice `[]T`.
    GoSlice {
        element: Box<Type>,
    },
    /// Go: an array `[N]T`.
    GoArray {
        element: Box<Type>,
        len: u64,
    },
    /// Go: a map `map[K]V`.
    GoMap {
        key: Box<Type>,
        value: Box<Type>,
    },
    /// Go: a pointer `*T`.
    GoPointer {
        target: Box<Type>,
    },
}

/// The `construct` of an [`Unsupported`] entry for a call that changes
/// files in a way no runtime function does (`file operation outside the v1
/// range (unlinkSync)`): both frontends write it, and `convert` stops
/// before any model call when one is there.
pub const FILE_OPERATION_OUTSIDE_V1: &str = "file operation outside the v1 range";

/// The `construct` of an [`Unsupported`] entry for a TypeScript call that
/// makes a file or folder with permission bits the frontend cannot follow
/// (`file mode source unknown (mkdirSync)`, issue #45): its record in
/// [`Function::file_modes`] has no names, literals or parts, so no answer
/// could be checked, and `convert` stops before any model call.
pub const FILE_MODE_UNKNOWN: &str = "file mode source unknown";

/// The `construct` of an [`Unsupported`] entry for local time or the
/// current time in TypeScript code the entry point reaches (`local time
/// outside the v1 range (Date.getFullYear)`): the runtime's `Date` is UTC
/// only, so `convert` stops before any model call, as for files. In code
/// nothing reaches, the frontend writes a note instead.
pub const LOCAL_TIME_OUTSIDE_V1: &str = "local time outside the v1 range";

/// The start of the `construct` of an [`Unsupported`] entry for asynchronous
/// TypeScript that the entry point reaches (`asynchronous code outside the
/// v1 range (Promise.all)`, issue #269): `for await`, `Promise` and its
/// methods, async generators, and a promise that nothing waits for where it
/// is made. The program may do things in another order than its text, so
/// `convert` stops before any model call. In code nothing reaches, the
/// frontend writes a note instead. `async` functions that are waited for
/// are none of it ([`Program::waits`]).
pub const ASYNC_OUTSIDE_V1: &str = "asynchronous code outside the v1 range";

/// The `construct` of an [`Unsupported`] entry for a Python `re` call the
/// regex crate cannot match like Python (`regular expression outside the
/// v1 range: $ without MULTILINE (re.search)`, issue #50): a pattern or
/// flags chosen at run time, lookaround, backreferences, a `$` that is not
/// MULTILINE, a pattern Python refuses. `convert` stops before any model
/// call.
pub const REGEX_OUTSIDE_V1: &str = "regular expression outside the v1 range";

/// The `construct` of an [`Unsupported`] entry for a TypeScript member name
/// with an unpaired surrogate (`"\uD800"`): the frontend gives the name as
/// the source writes it, which is another name.
pub const HALF_A_CHARACTER_NAME: &str = "member name with half a character";

/// The start of the `construct` of an [`Unsupported`] entry for a Python
/// string constant that holds a surrogate code point (`unpaired surrogate
/// in a string (..)`, `"\ud800"`, issue #135), and for a source file whose
/// name is not UTF-8 (`unpaired surrogate in a file name (..)`; the file is
/// not read). No Rust `String` holds the value and no JSON text its escape,
/// so the frontend leaves it out and `convert` stops, with
/// `--skeleton-only` too: the skeleton would lack the value.
pub const UNPAIRED_SURROGATE: &str = "unpaired surrogate";

/// The start of the `construct` of an [`Unsupported`] entry for a Python
/// class attribute stored or deleted outside its class body (`class
/// attribute set outside its class body (..)`, `class attribute set through
/// type(..) or __class__ (..)`): the rules write class attributes as
/// constants, so the converted program would keep the first value, and
/// `convert` stops before any model call (issue #120).
pub const CLASS_ATTRIBUTE_SET: &str = "class attribute set";

/// The same for a Python project module used as a value (`m = consts`,
/// `f(app.consts)`): `m.MODE = 5` then changes a module constant where the
/// frontend cannot see it, and the rules still write `pub const MODE`.
pub const MODULE_USED_AS_VALUE: &str = "project module used as a value";

/// The same for Python's `globals()["MODE"] = 5`.
pub const MODULE_GLOBAL_SET: &str = "module global set through globals()";

/// The same for a Python name another module imports (`from state import
/// total`, a copy) and code sets later (`global total` in a function of
/// state.py, `state.total = 5`): the rules' state is one value for both
/// (issue #182).
pub const MODULE_VARIABLE_COPIED: &str = "module variable imported by name and set later";

/// The start of the `construct` of an [`Unsupported`] entry for a Python
/// module value that would cut the statements between a name one of them
/// sets inside and its use, and that other code reads (issue #294): the
/// name is a local of the Rust function of the statements. `convert` stops
/// before any model call.
pub const VALUE_BETWEEN_STATEMENTS: &str = "module value between a name set inside a statement";

/// The same for such a name that a function, a class, the main guard or
/// another module uses (issue #315).
pub const NAME_INSIDE_STATEMENT: &str = "module name set inside a statement";

/// The `construct` of an [`Unsupported`] entry for a TypeScript call whose
/// result depends on ICU's locale or Unicode data (`locale or Unicode data
/// function outside the v1 range (localeCompare)`, issue #51) in code the
/// entry point reaches: `localeCompare`, `normalize`, `toLocale*`, `Intl`,
/// but for the `en-US` calls the runtime answers (issue #183). `convert`
/// stops before any model call; elsewhere it is a note.
pub const LOCALE_OUTSIDE_V1: &str = "locale or Unicode data function outside the v1 range";

/// The `construct` of an [`Unsupported`] entry for what only Node can do
/// (`Node feature outside the v1 range (Math.random)`, issue #267) in
/// TypeScript code the entry point reaches: values that differ on every
/// run, timers, other processes and the network, npm packages, the place of
/// the program's own files, an error printed whole. `convert` stops before
/// any model call; elsewhere it is a note.
pub const NODE_OUTSIDE_V1: &str = "Node feature outside the v1 range";

/// How the frontends mark a function kept past the call it is made in that
/// uses what Rust can only copy into it, though the program changes it: a
/// parameter of that call, the object its method runs on (issue #158).
pub const CALLBACK_OUTSIDE_V1: &str = "stored callback outside the v1 range";

/// The start of the `construct` of an [`Unsupported`] entry for an object
/// that two places of a TypeScript program hold, one of which changes it
/// before the other is used (`shared object outside the v1 range (store is
/// also Service.store)`, issue #272): a field that is given a top-level value or an
/// argument, and what a function gives inside an object or an array. Each has
/// a value of its own in Rust, so `convert` stops before any model call where
/// the entry point reaches it; elsewhere it is a note.
pub const SHARED_OUTSIDE_V1: &str = "shared object outside the v1 range";

/// The start of the `construct` of an [`Unsupported`] entry for a TypeScript
/// use of a class that would go another way in Rust (issue #156): `class use
/// outside the v1 range (a static field assigned through a subclass)`, which
/// gives the subclass a field of its own there, `(a getter for the name
/// or message of an error)`, which the code that reports errors does not
/// call, and `(this in a function that is no class member)`, which cannot
/// reach the fields of the object it is called on (issue #297). `convert`
/// stops before any model call where the entry point reaches it; elsewhere
/// it is a note.
pub const CLASS_USE_OUTSIDE_V1: &str = "class use outside the v1 range";

/// The start of the `construct` of an [`Unsupported`] entry for a TypeScript
/// name that the program only declares and the entry point reads (`name
/// declared without a value (VERSION)`, issue #265): `declare const`, `let`,
/// `function` or `class`, or a global of a `.d.ts` file. What runs the
/// program gives its value, so `convert` stops before any model call. In
/// code nothing reaches, the frontend writes a note instead.
pub const DECLARED_WITHOUT_VALUE: &str = "name declared without a value";

/// The `construct` of an [`Unsupported`] entry for a call of a standard C
/// function the runtime `c.rs` does not have (`standard library function
/// outside the v1 runtime (time)`, issue #28), or where `main` reaches it of
/// a POSIX one it cannot imitate (`fork`, `sigaction`, issue #317):
/// `convert` stops before any model call, as for files, instead of leaving
/// the model to invent it. A function the project defines under the same
/// name is not marked.
pub const STD_FUNCTION_OUTSIDE_V1: &str = "standard library function outside the v1 runtime";

/// The start of the `construct` of an [`Unsupported`] entry for a C function
/// that runs before `main` or when the program ends without a call, where
/// `src/main.rs` cannot call it as C does (`function outside the v1 range
/// that C runs by itself (constructor init: ..)`, issue #316): C leaves its
/// order open, or gives it arguments. `convert` stops before any model call.
pub const RUN_BY_ITSELF_OUTSIDE_V1: &str = "function outside the v1 range that C runs by itself";

/// The `construct` of an [`Unsupported`] entry for the first declaration of
/// a file a C program includes and the frontend does not read (`edit.inc`,
/// issue #195): the program would lose it without a word, so `convert`
/// stops before anything is written.
pub const DECLARATION_NOT_READ: &str = "declaration in an included file that is not read";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Unsupported {
    pub file: String,
    pub line: u32,
    pub column: u32,
    /// What it is (`enum`, `async function`, `import from a package`, ...).
    pub construct: String,
    /// The first line of its source, cut to 120 characters.
    pub excerpt: String,
}

/// Why an IR document cannot be used.
#[derive(Debug)]
pub enum IrError {
    Json(serde_json::Error),
    Version(u32),
    Invalid(String),
}

impl std::fmt::Display for IrError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            IrError::Json(e) => write!(f, "중간 표현 JSON을 읽지 못했습니다: {e}"),
            IrError::Version(v) => write!(
                f,
                "중간 표현의 schema_version {v}은 지원하지 않습니다({SCHEMA_VERSION}만 지원)"
            ),
            IrError::Invalid(message) => write!(f, "중간 표현이 올바르지 않습니다: {message}"),
        }
    }
}

impl std::error::Error for IrError {}

impl Program {
    /// Parses and checks a frontend's output: the version, unique module
    /// files, unique item names per module, and `Named` types that point at
    /// a declared item.
    pub fn from_json(text: &str) -> Result<Program, IrError> {
        let program: Program = serde_json::from_str(text).map_err(IrError::Json)?;
        if program.schema_version != SCHEMA_VERSION {
            return Err(IrError::Version(program.schema_version));
        }
        program.validate()?;
        Ok(program)
    }

    /// [`Program::outside_uses`] by name: kind after kind, and within one
    /// the names in the order the program first uses them.
    pub fn outside_names(&self) -> Vec<OutsideName<'_>> {
        let mut at: BTreeMap<(OutsideKind, &str), usize> = BTreeMap::new();
        let mut names: Vec<OutsideName<'_>> = Vec::new();
        for u in &self.outside_uses {
            let i = *at.entry((u.kind, u.name.as_str())).or_insert_with(|| {
                names.push(OutsideName {
                    kind: u.kind,
                    name: &u.name,
                    places: Vec::new(),
                });
                names.len() - 1
            });
            let place = escape_controls(&format!("{}:{}", u.file, u.line));
            if names[i].places.last() != Some(&place) {
                names[i].places.push(place);
            }
        }
        names.sort_by_key(|n| n.kind);
        names
    }

    pub fn module(&self, file: &str) -> Option<&Module> {
        self.modules.iter().find(|m| m.file == file)
    }

    /// The declaration a `Named` type refers to: the type of that name,
    /// not the TypeScript value that shares it (issue #144).
    pub fn item(&self, file: &str, name: &str) -> Option<&Item> {
        let items = &self.module(file)?.items;
        let named = |types: bool| {
            let mut found = items.iter().filter(move |i| i.is_type() == types);
            found.find(|i| i.name() == name)
        };
        named(true).or_else(|| named(false))
    }

    /// Every item by (file, name) as [`Program::item`] finds it, with the
    /// file once more as the program holds it. `item` reads a module's
    /// items from the start; the rules look one up per named type.
    pub fn items_by_name(&self) -> BTreeMap<(&str, &str), (&str, &Item)> {
        let mut found = BTreeMap::new();
        for module in &self.modules {
            for item in &module.items {
                let key = (module.file.as_str(), item.name());
                if item.is_type() {
                    found.insert(key, (key.0, item));
                } else {
                    found.entry(key).or_insert((key.0, item));
                }
            }
        }
        found
    }

    fn validate(&self) -> Result<(), IrError> {
        let mut files = BTreeSet::new();
        for module in &self.modules {
            if !files.insert(module.file.as_str()) {
                return Err(IrError::Invalid(format!(
                    "모듈이 두 번 나옵니다: {}",
                    module.file
                )));
            }
            // TypeScript keeps types and values apart: `const Color` and
            // `type Color` of one module are two items (issue #144).
            let apart = self.lang == "typescript";
            let mut types = BTreeSet::new();
            let mut values = BTreeSet::new();
            for item in &module.items {
                let name = item.name();
                let twice = (item.is_type() || !apart) && !types.insert(name)
                    || (item.is_value() || !apart) && !values.insert(name);
                if twice {
                    return Err(IrError::Invalid(format!(
                        "{}: 이름이 두 번 나옵니다: {}",
                        module.file,
                        item.name()
                    )));
                }
            }
        }
        let declared = self.items_by_name();
        let mut missing = Vec::new();
        for module in &self.modules {
            for item in &module.items {
                each_type(item, &mut |ty| {
                    if let Type::Named { name, file, .. } = ty
                        && !declared.contains_key(&(file.as_str(), name.as_str()))
                    {
                        missing.push(format!("{file}의 {name}"));
                    }
                });
                if let Item::Interface(i) = item {
                    for class in i.objects.iter().flat_map(|o| &o.classes) {
                        if !matches!(
                            declared.get(&(class.file.as_str(), class.name.as_str())),
                            Some((_, Item::Class(_)))
                        ) {
                            missing.push(format!("{}의 클래스 {}", class.file, class.name));
                        }
                    }
                }
            }
        }
        if let Some(first) = missing.first() {
            return Err(IrError::Invalid(format!(
                "선언이 없는 타입을 가리킵니다: {first}"
            )));
        }
        Ok(())
    }
}

/// Calls `f` on every type an item mentions, nested types included.
pub fn each_type(item: &Item, f: &mut dyn FnMut(&Type)) {
    match item {
        Item::TypeAlias(t) => {
            walk_type(&t.ty, f);
            t.methods
                .iter()
                .for_each(|m| function_types(&m.function, f));
        }
        Item::Interface(i) => {
            i.fields.iter().for_each(|x| walk_type(&x.ty, f));
            i.methods
                .iter()
                .for_each(|m| function_types(&m.function, f));
        }
        Item::Class(c) => {
            if let Some(base) = &c.extends {
                walk_type(base, f);
            }
            c.fields.iter().for_each(|x| walk_type(&x.ty, f));
            if let Some(ctor) = &c.constructor {
                function_types(ctor, f);
            }
            c.methods
                .iter()
                .for_each(|m| function_types(&m.function, f));
        }
        Item::Function(func) => function_types(func, f),
        Item::Const(c) => walk_type(&c.ty, f),
        Item::Enum(_) => {}
    }
}

fn function_types(func: &Function, f: &mut dyn FnMut(&Type)) {
    func.params.iter().for_each(|p| walk_type(&p.ty, f));
    walk_type(&func.returns, f);
}

/// Calls `f` on `ty` and every type inside it.
pub fn walk_type(ty: &Type, f: &mut dyn FnMut(&Type)) {
    f(ty);
    match ty {
        Type::Array { element }
        | Type::Set { element }
        | Type::Generator { element }
        | Type::GoSlice { element }
        | Type::GoArray { element, .. }
        | Type::GoPointer { target: element } => walk_type(element, f),
        Type::Map { key, value }
        | Type::Record { key, value }
        | Type::Counter { key, value }
        | Type::DefaultDict { key, value }
        | Type::GoMap { key, value } => {
            walk_type(key, f);
            walk_type(value, f);
        }
        Type::Runtime { args, .. } => args.iter().for_each(|t| walk_type(t, f)),
        Type::CPointer {
            target: element, ..
        }
        | Type::CArray { element, .. } => walk_type(element, f),
        Type::Tuple { elements: types } | Type::Union { types } | Type::Intersection { types } => {
            types.iter().for_each(|t| walk_type(t, f))
        }
        Type::Object { fields } => fields.iter().for_each(|x| walk_type(&x.ty, f)),
        Type::Function {
            params, returns, ..
        } => {
            params.iter().for_each(|p| walk_type(&p.ty, f));
            walk_type(returns, f);
        }
        Type::Named { args, .. } => args.iter().for_each(|t| walk_type(t, f)),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SMALL: &str = r#"{
      "schema_version": 2, "lang": "typescript", "frontend": "typescript 6.0.3",
      "modules": [{
        "file": "a.ts", "imports": [], "statements": [],
        "items": [
          {"item": "type_alias", "name": "Kind", "exported": true, "type_params": [],
           "ty": {"kind": "union", "types": [{"kind": "literal", "value": "in"}, {"kind": "literal", "value": "out"}]},
           "snippet": {"span": {"line": 1, "column": 1, "end_line": 1}, "source": "export type Kind = \"in\" | \"out\";"}},
          {"item": "function", "name": "flip", "exported": false, "type_params": [],
           "params": [{"name": "k", "ty": {"kind": "named", "name": "Kind", "file": "a.ts", "args": []},
                       "optional": false, "rest": false, "default": null, "pattern": null, "mutated": false}],
           "returns": {"kind": "named", "name": "Kind", "file": "a.ts", "args": []},
           "generator": false, "is_async": false, "arrow": false, "throws": false,
           "snippet": {"span": {"line": 2, "column": 1, "end_line": 4}, "source": "function flip(k: Kind): Kind { ... }"}}
        ]
      }],
      "unsupported": []
    }"#;

    #[test]
    fn reads_and_checks_a_program() {
        let program = Program::from_json(SMALL).unwrap();
        assert_eq!(program.modules[0].items.len(), 2);
        assert!(matches!(
            program.item("a.ts", "Kind"),
            Some(Item::TypeAlias(_))
        ));
        // The JSON form survives a round trip.
        let again = serde_json::to_string(&program).unwrap();
        assert_eq!(Program::from_json(&again).unwrap(), program);
    }

    #[test]
    fn refuses_other_versions_unknown_fields_and_dangling_names() {
        let other = SMALL.replace("\"schema_version\": 2", "\"schema_version\": 9");
        assert!(matches!(
            Program::from_json(&other),
            Err(IrError::Version(9))
        ));
        let extra = SMALL.replace("\"lang\":", "\"extra\": 1, \"lang\":");
        assert!(matches!(Program::from_json(&extra), Err(IrError::Json(_))));
        let dangling = SMALL.replace(
            "\"returns\": {\"kind\": \"named\", \"name\": \"Kind\"",
            "\"returns\": {\"kind\": \"named\", \"name\": \"Gone\"",
        );
        let err = Program::from_json(&dangling).unwrap_err().to_string();
        assert!(err.contains("a.ts의 Gone"), "{err}");
        let twice = SMALL.replace("\"name\": \"flip\"", "\"name\": \"Kind\"");
        // A type and a value may share a name in TypeScript only
        // (issue #144).
        for lang in ["python", "go", "c"] {
            let one_space = twice.replace("\"typescript\"", &format!("\"{lang}\""));
            let err = Program::from_json(&one_space).unwrap_err().to_string();
            assert!(err.contains("a.ts: 이름이 두 번 나옵니다: Kind"), "{err}");
        }
    }

    /// `const Color` next to `type Color` (issue #144): two items, and a
    /// `Named` type is the type wherever the value stands. Two types or
    /// two values of one name are refused as before.
    #[test]
    fn a_type_and_a_value_of_one_name_are_two_items() {
        let mut json: serde_json::Value = serde_json::from_str(SMALL).unwrap();
        let read = |json: &serde_json::Value| Program::from_json(&json.to_string());
        let items = &mut json["modules"][0]["items"];
        items[1]["name"] = "Kind".into();
        for _ in 0..2 {
            let program = read(&json).unwrap();
            assert!(program.item("a.ts", "Kind").unwrap().is_type());
            let (file, item) = program.items_by_name()[&("a.ts", "Kind")];
            assert_eq!(file, "a.ts");
            assert!(item.is_type());
            // The second round: the value first.
            json["modules"][0]["items"]
                .as_array_mut()
                .unwrap()
                .swap(0, 1);
        }
        for twice in [0, 1] {
            let mut json = json.clone();
            let items = json["modules"][0]["items"].as_array_mut().unwrap();
            items.push(items[twice].clone());
            let err = read(&json).unwrap_err().to_string();
            assert!(err.contains("a.ts: 이름이 두 번 나옵니다: Kind"), "{err}");
        }
    }
}
