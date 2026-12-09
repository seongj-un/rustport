//! clang syntax trees to the intermediate representation.
//!
//! - One module per `.c` file. A header's declarations go to the module of
//!   the `.c` file with the same name (`table.h` to `table.c`), or to a
//!   module of the header itself when there is none. A header read by
//!   several files is taken once.
//! - Structs are `interface` items, enums `enum` items, typedefs
//!   `type_alias` items, file-scope variables `const` items (`mutated`
//!   unless `const`), function definitions `function` items. Prototypes
//!   and everything from the system headers are left out.
//! - What v1 does not convert is listed in `unsupported` (stage 3
//!   decision 5 and 6, `docs/convert-c.md`).

use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;

use super::clang;
use super::ctype::{self, Base, CType};
// `FILE_OPERATION_OUTSIDE_V1`: a call that changes files in a way no
// runtime function does (`remove`, `rename`, `fopen` with `r+`); `convert`
// stops on it before any model call, as for Python and TypeScript.
use crate::ir::{
    EnumDecl, EnumMember, FILE_OPERATION_OUTSIDE_V1, Field, Function, Import, ImportedName,
    Interface, Item, Module, Param, Program, SCHEMA_VERSION, Snippet, Span, Type, TypeAlias,
    Unsupported,
};

/// One `.c` file's syntax tree, cut down to what the program needs: its
/// top-level declarations from project files (`.c` and `.h` in `src`),
/// as (project file, declaration), in clang's order.
pub struct Unit {
    /// Relative to `src`.
    pub file: String,
    pub decls: Vec<(String, Value)>,
}

/// The project file (relative to `src`) clang names `raw` by, if any:
/// what [`clang::top_level_decls`] keeps.
pub fn project_file_of(raw: &str, sources: &BTreeMap<String, String>) -> Option<String> {
    project_file(raw, sources)
}

/// The headers of the C11 standard library.
const STANDARD_HEADERS: &[&str] = &[
    "assert.h",
    "complex.h",
    "ctype.h",
    "errno.h",
    "fenv.h",
    "float.h",
    "inttypes.h",
    "iso646.h",
    "limits.h",
    "locale.h",
    "math.h",
    "setjmp.h",
    "signal.h",
    "stdalign.h",
    "stdarg.h",
    "stdatomic.h",
    "stdbool.h",
    "stddef.h",
    "stdint.h",
    "stdio.h",
    "stdlib.h",
    "stdnoreturn.h",
    "string.h",
    "tgmath.h",
    "threads.h",
    "time.h",
    "uchar.h",
    "wchar.h",
    "wctype.h",
];

/// Standard headers whose use is outside v1 (decision 5), and why.
const HEADERS_OUTSIDE_V1: &[(&str, &str)] = &[
    ("setjmp.h", "setjmp"),
    ("signal.h", "signals"),
    ("threads.h", "threads"),
    ("stdatomic.h", "threads (atomics)"),
    ("locale.h", "locale (the runtime is the C locale only)"),
];

/// Longest excerpt of a source line.
const EXCERPT_CHARS: usize = 120;

/// A top-level declaration of a project file.
struct Decl<'a> {
    file: String,
    node: &'a Value,
}

/// Where a declared tag or typedef went: its module and item name.
#[derive(Debug, Clone)]
struct Place {
    module: String,
    item: String,
}

struct Builder<'a> {
    sources: &'a BTreeMap<String, String>,
    c_files: &'a [String],
    structs: BTreeMap<String, Place>,
    enums: BTreeMap<String, Place>,
    typedefs: BTreeMap<String, Place>,
    /// Typedef names that name a struct (`typedef struct {...} point;`,
    /// `typedef struct point point;`): the struct's tag.
    typedef_structs: BTreeMap<String, String>,
    unsupported: Vec<Unsupported>,
    uses_qsort: bool,
    /// Functions the project declares (with or without a body): a call of
    /// one is never a standard function outside v1, whatever its name.
    project_functions: BTreeSet<String>,
}

/// Standard C functions the runtime does not have (issue #28): a call of
/// one is outside v1 and listed, rather than left to the model to invent.
/// String and memory functions (`strlen`, `memcpy`, `malloc`) are not here:
/// the model writes them with Rust's own types.
const STD_OUTSIDE_V1: &[&str] = &[
    "rand",
    "srand",
    "rand_r",
    "random",
    "srandom",
    "drand48",
    "scanf",
    "fscanf",
    "sscanf",
    "vscanf",
    "vfscanf",
    "vsscanf",
    "strtoul",
    "strtoll",
    "strtoull",
    "strtof",
    "strtold",
    "strtoimax",
    "strtoumax",
    "atof",
    "atol",
    "atoll",
    "time",
    "clock",
    "difftime",
    "mktime",
    "localtime",
    "gmtime",
    "localtime_r",
    "gmtime_r",
    "strftime",
    "ctime",
    "asctime",
    "timespec_get",
    "fseek",
    "ftell",
    "fseeko",
    "ftello",
    "rewind",
    "fgetpos",
    "fsetpos",
    "ungetc",
    "getline",
    "getdelim",
    "gets",
    "setvbuf",
    "setbuf",
    "vprintf",
    "vfprintf",
    "vsnprintf",
    "vsprintf",
    "system",
    "popen",
    "pclose",
];

/// The parameters (by clang node id) a function body uses as arrays:
/// `p[i]`, `p + n`, `p - n`, `p++`, `--p`, `p += n`. Their skeleton type
/// must be a slice, which needs a length.
fn indexed_params(node: &Value, out: &mut BTreeSet<String>) {
    /// The parameter an operand names, through casts and parentheses.
    fn param_of(node: &Value, pointer_only: bool) -> Option<String> {
        let mut n = node;
        while matches!(clang::kind(n), "ImplicitCastExpr" | "ParenExpr") {
            n = clang::children(n).first()?;
        }
        if clang::kind(n) != "DeclRefExpr" {
            return None;
        }
        let target = n.get("referencedDecl")?;
        if target.get("kind").and_then(Value::as_str) != Some("ParmVarDecl") {
            return None;
        }
        let ty = clang::qual_type(n).map_or("", |(q, _)| q);
        if pointer_only && !ty.contains('*') && !ty.contains('[') {
            return None;
        }
        target.get("id").and_then(Value::as_str).map(str::to_string)
    }
    let children = clang::children(node);
    let opcode = node.get("opcode").and_then(Value::as_str).unwrap_or("");
    let found = match clang::kind(node) {
        "ArraySubscriptExpr" => children.first().and_then(|c| param_of(c, false)),
        "UnaryOperator" if matches!(opcode, "++" | "--") => {
            children.first().and_then(|c| param_of(c, true))
        }
        "BinaryOperator" if matches!(opcode, "+" | "-") => {
            children.iter().find_map(|c| param_of(c, true))
        }
        "CompoundAssignOperator" if matches!(opcode, "+=" | "-=") => {
            children.first().and_then(|c| param_of(c, true))
        }
        _ => None,
    };
    out.extend(found);
    for child in children {
        indexed_params(child, out);
    }
}

/// `./table.h` gives `table.h`; a path outside `src` or a system header
/// gives `None`.
fn project_file(raw: &str, sources: &BTreeMap<String, String>) -> Option<String> {
    if raw.starts_with('/') {
        return None;
    }
    let mut parts: Vec<&str> = Vec::new();
    for part in raw.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            p => parts.push(p),
        }
    }
    let rel = parts.join("/");
    sources.contains_key(&rel).then_some(rel)
}

/// The module a file's declarations go to.
fn module_of(file: &str, c_files: &[String]) -> String {
    if let Some(stem) = file.strip_suffix(".h") {
        let c = format!("{stem}.c");
        if c_files.contains(&c) {
            return c;
        }
    }
    file.to_string()
}

/// The top-level declarations of the project files, in each unit's order.
fn project_decls(units: &[Unit]) -> Vec<Decl<'_>> {
    units
        .iter()
        .flat_map(|unit| unit.decls.iter())
        .map(|(file, node)| Decl {
            file: file.clone(),
            node,
        })
        .collect()
}

/// Builds the program of the units. `sources` holds every `.c` and `.h`
/// file of `src`; `c_files` are the files the units are of.
pub fn program(units: &[Unit], sources: &BTreeMap<String, String>, c_files: &[String]) -> Program {
    let decls = project_decls(units);
    let mut b = Builder {
        sources,
        c_files,
        structs: BTreeMap::new(),
        enums: BTreeMap::new(),
        typedefs: BTreeMap::new(),
        typedef_structs: BTreeMap::new(),
        unsupported: Vec::new(),
        uses_qsort: false,
        project_functions: decls
            .iter()
            .filter(|d| clang::kind(d.node) == "FunctionDecl")
            .filter_map(|d| clang::name(d.node).map(str::to_string))
            .collect(),
    };
    b.register(&decls);
    let mut items: BTreeMap<String, Vec<Item>> = BTreeMap::new();
    let mut taken: BTreeSet<(String, String)> = BTreeSet::new();
    for file in c_files {
        items.entry(file.clone()).or_default();
    }
    // The unnamed struct a `typedef struct { ... } name;` defines comes
    // just before the typedef.
    let mut pending: Option<&Value> = None;
    for decl in &decls {
        let module = module_of(&decl.file, c_files);
        if let Some(item) = b.item(decl, &module, pending)
            && taken.insert((module.clone(), item.name().to_string()))
        {
            items.entry(module).or_default().push(item);
        }
        let unnamed_struct = clang::kind(decl.node) == "RecordDecl"
            && clang::name(decl.node).is_none()
            && record_is_complete(decl.node);
        pending = unnamed_struct.then_some(decl.node);
    }
    // Files the program reads: the units and the project headers they
    // include, directly or not.
    let mut read: Vec<String> = c_files.to_vec();
    let mut at = 0;
    while at < read.len() {
        let file = read[at].clone();
        at += 1;
        for header in quoted_includes(sources.get(&file).map_or("", String::as_str)) {
            if let Some(found) = resolve_include(&file, &header, sources)
                && !read.contains(&found)
            {
                read.push(found);
            }
        }
    }
    let mut macros: BTreeMap<String, Vec<Snippet>> = BTreeMap::new();
    for file in &read {
        let text = &sources[file];
        b.scan_includes(file, text);
        let found = defines(text);
        if !found.is_empty() {
            macros
                .entry(module_of(file, c_files))
                .or_default()
                .extend(found);
        }
    }
    let mut modules = Vec::new();
    let exported: BTreeMap<String, Vec<(String, bool)>> = items
        .iter()
        .map(|(file, list)| {
            let names = list
                .iter()
                .filter_map(|item| match item {
                    // A header's static function too: every file that
                    // includes the header calls it.
                    Item::Function(f)
                        if f.exported || f.decorators.iter().any(|d| d == "static") =>
                    {
                        Some((f.name.clone(), false))
                    }
                    Item::Const(c) if c.exported => Some((c.name.clone(), false)),
                    Item::Interface(i) => Some((i.name.clone(), true)),
                    Item::Enum(e) => Some((e.name.clone(), true)),
                    Item::TypeAlias(t) => Some((t.name.clone(), true)),
                    _ => None,
                })
                .collect();
            (file.clone(), names)
        })
        .collect();
    for (file, list) in items {
        let mut imports = Vec::new();
        let mut seen = BTreeSet::new();
        for own in read.iter().filter(|f| module_of(f, c_files) == file) {
            for header in quoted_includes(&sources[own]) {
                let Some(found) = resolve_include(own, &header, sources) else {
                    continue;
                };
                let target = module_of(&found, c_files);
                if target == file || !seen.insert(target.clone()) {
                    continue;
                }
                let names = exported
                    .get(&target)
                    .map(|names| {
                        names
                            .iter()
                            .map(|(name, type_only)| ImportedName {
                                name: name.clone(),
                                alias: name.clone(),
                                type_only: *type_only,
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                imports.push(Import {
                    from: header,
                    file: exported.contains_key(&target).then_some(target),
                    names,
                });
            }
        }
        modules.push(Module {
            macros: macros.remove(&file).unwrap_or_default(),
            file,
            imports,
            items: list,
            statements: Vec::new(),
            main_guard: None,
        });
    }
    let entry = modules
        .iter()
        .find(|m| {
            m.items
                .iter()
                .any(|i| matches!(i, Item::Function(f) if f.name == "main"))
        })
        .map(|m| m.file.clone());
    let mut notes = Vec::new();
    if b.uses_qsort {
        notes.push(
            "qsort를 씁니다: glibc 2.37부터 안정 정렬이 아니므로, 같은 값끼리의 순서에 출력이 기대는 코드는 v1 범위 밖입니다(docs/convert-c.md)"
                .to_string(),
        );
    }
    Program {
        schema_version: SCHEMA_VERSION,
        lang: "c".into(),
        frontend: String::new(),
        modules,
        unsupported: b.unsupported,
        notes,
        entry,
    }
}

impl Builder<'_> {
    /// First pass: where every struct, enum and typedef goes, so types can
    /// point at them before their item is built.
    fn register(&mut self, decls: &[Decl]) {
        // Ordinary names per module (functions, variables, typedefs): a tag
        // with the same name gets `_struct` / `_enum` (item names must be
        // unique in a module).
        let mut ordinary: BTreeSet<(String, String)> = BTreeSet::new();
        for decl in decls {
            let module = module_of(&decl.file, self.c_files);
            if matches!(
                clang::kind(decl.node),
                "FunctionDecl" | "VarDecl" | "TypedefDecl"
            ) && let Some(name) = clang::name(decl.node)
                && !names_its_struct(decl.node, name)
            {
                ordinary.insert((module, name.to_string()));
            }
        }
        let mut unnamed: Option<(String, String)> = None;
        for decl in decls {
            let module = module_of(&decl.file, self.c_files);
            let node = decl.node;
            match clang::kind(node) {
                "RecordDecl" if tag_used(node) == "struct" => {
                    match clang::name(node) {
                        Some(tag) => {
                            let item = if ordinary.contains(&(module.clone(), tag.to_string())) {
                                format!("{tag}_struct")
                            } else {
                                tag.to_string()
                            };
                            self.structs.entry(tag.to_string()).or_insert(Place {
                                module: module.clone(),
                                item,
                            });
                            unnamed = None;
                        }
                        None => unnamed = Some((module.clone(), node_id(node))),
                    }
                    continue;
                }
                "EnumDecl" => {
                    if let Some(tag) = clang::name(node) {
                        let item = if ordinary.contains(&(module.clone(), tag.to_string())) {
                            format!("{tag}_enum")
                        } else {
                            tag.to_string()
                        };
                        self.enums.entry(tag.to_string()).or_insert(Place {
                            module: module.clone(),
                            item,
                        });
                    }
                }
                "TypedefDecl" => {
                    let Some(name) = clang::name(node) else {
                        continue;
                    };
                    let text = clang::qual_type(node).map(|(q, _)| q).unwrap_or("");
                    let anonymous =
                        text.contains("(unnamed struct") || text.contains("(anonymous struct");
                    if (anonymous || names_its_struct(node, name)) && unnamed.is_some() {
                        // `typedef struct { ... } point;` (clang may print
                        // its type as `struct point`): the struct just
                        // before is the item, named by the typedef.
                        self.structs.entry(name.to_string()).or_insert(Place {
                            module: module.clone(),
                            item: name.to_string(),
                        });
                        self.typedef_structs
                            .insert(name.to_string(), name.to_string());
                    } else if names_its_struct(node, name) {
                        // `typedef struct point point;`: the struct alone.
                        self.typedef_structs
                            .insert(name.to_string(), name.to_string());
                    } else if anonymous {
                        // An unnamed struct that is not just before.
                    } else {
                        self.typedefs.entry(name.to_string()).or_insert(Place {
                            module: module.clone(),
                            item: name.to_string(),
                        });
                    }
                }
                _ => {}
            }
            unnamed = None;
        }
    }

    /// The item of a top-level declaration, or `None` (prototypes,
    /// forward declarations, a struct named by a typedef).
    fn item(&mut self, decl: &Decl, module: &str, pending: Option<&Value>) -> Option<Item> {
        let node = decl.node;
        let file = decl.file.as_str();
        match clang::kind(node) {
            "RecordDecl" => {
                if !node
                    .get("completeDefinition")
                    .and_then(Value::as_bool)
                    .unwrap_or(false)
                {
                    return None;
                }
                if tag_used(node) == "union" {
                    self.mark(file, node, "union".into());
                    return None;
                }
                // An unnamed struct is named by the typedef that follows,
                // whose declaration builds it (see `TypedefDecl` below).
                let tag = clang::name(node)?.to_string();
                let place = self.structs.get(&tag)?.clone();
                (place.module == module).then(|| self.struct_item(file, node, &place.item))
            }
            "TypedefDecl" => {
                let name = clang::name(node)?;
                if self.typedef_structs.contains_key(name) {
                    // `typedef struct {...} point;`: the struct is the
                    // unnamed record just before (or, for `typedef struct
                    // point point;`, the named one, built on its own).
                    let record = pending.or_else(|| find_record(node))?;
                    let place = self.structs.get(name)?.clone();
                    if place.item != name || !record_is_complete(record) {
                        return None;
                    }
                    return Some(self.struct_item(file, record, name));
                }
                let text = clang::qual_type(node).map(|(q, _)| q)?;
                let ty = self.ty_text(text);
                Some(Item::TypeAlias(TypeAlias {
                    name: name.to_string(),
                    exported: true,
                    type_params: Vec::new(),
                    ty,
                    snippet: self.snippet(file, node),
                }))
            }
            "EnumDecl" => {
                let tag = clang::name(node)?;
                let place = self.enums.get(tag)?.clone();
                let mut members = Vec::new();
                let mut next: i64 = 0;
                for member in clang::children(node) {
                    if clang::kind(member) != "EnumConstantDecl" {
                        continue;
                    }
                    let value = clang::children(member)
                        .iter()
                        .find_map(|c| c.get("value").and_then(Value::as_str))
                        .and_then(|v| v.parse::<i64>().ok())
                        .unwrap_or(next);
                    next = value.wrapping_add(1);
                    members.push(EnumMember {
                        name: clang::name(member).unwrap_or("").to_string(),
                        value: Some(Value::from(value)),
                        source: self.text_of(file, member),
                    });
                }
                Some(Item::Enum(EnumDecl {
                    name: place.item,
                    exported: true,
                    base: "int".into(),
                    members,
                    snippet: self.snippet(file, node),
                }))
            }
            "FunctionDecl" => {
                let body = clang::children(node)
                    .iter()
                    .find(|c| clang::kind(c) == "CompoundStmt")?;
                let name = clang::name(node)?.to_string();
                if node
                    .get("variadic")
                    .and_then(Value::as_bool)
                    .unwrap_or(false)
                {
                    self.mark(file, node, "variadic function definition".into());
                }
                let fn_type = clang::qual_type(node)
                    .and_then(|(q, _)| ctype::parse(q))
                    .and_then(|t| match t {
                        CType::Function { returns, .. } => Some(*returns),
                        _ => None,
                    });
                let returns = fn_type.map_or(Type::Other { text: "?".into() }, |t| self.ty(&t));
                let mut indexed = BTreeSet::new();
                indexed_params(body, &mut indexed);
                let params = clang::children(node)
                    .iter()
                    .filter(|c| clang::kind(c) == "ParmVarDecl")
                    .enumerate()
                    .map(|(i, p)| {
                        let text = clang::qual_type(p).map(|(q, _)| q).unwrap_or("");
                        let ty = self.ty_text(text);
                        let mutated = matches!(
                            &ty,
                            Type::CPointer {
                                const_target: false,
                                ..
                            }
                        );
                        let mut param = param(
                            clang::name(p).map_or_else(|| format!("arg{i}"), str::to_string),
                            ty,
                            mutated,
                        );
                        param.indexed = p
                            .get("id")
                            .and_then(Value::as_str)
                            .is_some_and(|id| indexed.contains(id));
                        param
                    })
                    .collect();
                self.scan_body(file, body);
                let is_static = node.get("storageClass").and_then(Value::as_str) == Some("static");
                // A static function in a header is a copy in every file that
                // includes it: one item, visible in the crate (issue #28).
                let decorators = if is_static && file.ends_with(".h") {
                    vec!["static".to_string()]
                } else {
                    Vec::new()
                };
                Some(Item::Function(Function {
                    name,
                    exported: !is_static,
                    type_params: Vec::new(),
                    params,
                    returns,
                    generator: false,
                    is_async: false,
                    arrow: false,
                    throws: false,
                    snippet: self.snippet(file, node),
                    raises: Vec::new(),
                    throws_because: Vec::new(),
                    observed_returns: Vec::new(),
                    decorators,
                    machine_translation: None,
                }))
            }
            "VarDecl" => {
                if node.get("storageClass").and_then(Value::as_str) == Some("extern")
                    && clang::children(node).is_empty()
                {
                    return None;
                }
                let name = clang::name(node)?.to_string();
                let text = clang::qual_type(node).map(|(q, _)| q).unwrap_or("");
                let parsed = ctype::parse(text);
                if let Some(t) = &parsed
                    && is_function_table(t)
                {
                    self.mark(file, node, "function pointer table".into());
                }
                let ty = self.ty_text(text);
                let is_const = parsed.as_ref().is_some_and(CType::is_const);
                let literal = clang::children(node).first().and_then(literal);
                Some(Item::Const(crate::ir::Const {
                    name,
                    exported: node.get("storageClass").and_then(Value::as_str) != Some("static"),
                    ty,
                    literal,
                    mutated: !is_const,
                    snippet: self.snippet(file, node),
                }))
            }
            _ => None,
        }
    }

    fn struct_item(&mut self, file: &str, node: &Value, name: &str) -> Item {
        let mut fields = Vec::new();
        for field in clang::children(node) {
            if clang::kind(field) != "FieldDecl" {
                continue;
            }
            if field
                .get("isBitfield")
                .and_then(Value::as_bool)
                .unwrap_or(false)
            {
                self.mark(file, field, "bitfield".into());
            }
            let text = clang::qual_type(field).map(|(q, _)| q).unwrap_or("");
            let parsed = ctype::parse(text);
            if let Some(t) = &parsed
                && is_function_table(t)
            {
                self.mark(file, field, "function pointer table".into());
            }
            let Some(field_name) = clang::name(field) else {
                self.mark(file, field, "anonymous struct member".into());
                continue;
            };
            fields.push(Field {
                name: field_name.to_string(),
                ty: self.ty_text(text),
                optional: false,
                readonly: parsed.as_ref().is_some_and(CType::is_const),
            });
        }
        Item::Interface(Interface {
            name: name.to_string(),
            exported: true,
            type_params: Vec::new(),
            fields,
            snippet: self.snippet(file, node),
        })
    }

    fn ty_text(&self, text: &str) -> Type {
        match ctype::parse(text) {
            Some(t) => self.ty(&t),
            None => Type::Other { text: text.into() },
        }
    }

    /// The IR type of a C type (decision 3: x86_64 Linux widths).
    fn ty(&self, t: &CType) -> Type {
        match t {
            CType::Base { name, .. } => match name {
                Base::Builtin(b) => builtin_type(b),
                Base::Struct(tag) => match self.structs.get(tag) {
                    Some(place) => named(place),
                    None => Type::Other {
                        text: format!("struct {tag}"),
                    },
                },
                Base::Union(tag) => Type::Other {
                    text: format!("union {tag}"),
                },
                Base::Enum(tag) => match self.enums.get(tag) {
                    Some(place) => named(place),
                    None => Type::Other {
                        text: format!("enum {tag}"),
                    },
                },
                Base::Typedef(n) => self.typedef_type(n),
                Base::Unnamed(text) => Type::Other { text: text.clone() },
            },
            CType::Pointer { target, .. } => Type::CPointer {
                target: Box::new(self.ty(target)),
                const_target: target.is_const(),
            },
            CType::Array { element, len } => Type::CArray {
                element: Box::new(self.ty(element)),
                len: *len,
            },
            CType::Function {
                returns, params, ..
            } => Type::Function {
                params: params
                    .iter()
                    .enumerate()
                    .map(|(i, p)| param(format!("arg{i}"), self.ty(p), false))
                    .collect(),
                returns: Box::new(self.ty(returns)),
            },
        }
    }

    fn typedef_type(&self, name: &str) -> Type {
        if let Some((bits, signed)) = ctype::standard_int(name) {
            return Type::CInt {
                bits,
                signed,
                name: name.into(),
            };
        }
        if name == "FILE" {
            return Type::Runtime {
                name: "FILE".into(),
                args: Vec::new(),
            };
        }
        if name == "bool" {
            return Type::Boolean;
        }
        if let Some(tag) = self.typedef_structs.get(name)
            && let Some(place) = self.structs.get(tag)
        {
            return named(place);
        }
        match self.typedefs.get(name) {
            Some(place) => named(place),
            None => Type::Other { text: name.into() },
        }
    }

    /// Calls in a function body that v1 does not convert, and the facts
    /// the notes need (`qsort`).
    fn scan_body(&mut self, file: &str, node: &Value) {
        match clang::kind(node) {
            "GCCAsmStmt" | "MSAsmStmt" => self.mark(file, node, "inline assembly".into()),
            "CallExpr" => {
                let inner = clang::children(node);
                if let Some(callee) = inner.first().and_then(callee_name) {
                    match callee {
                        "remove" | "rename" | "tmpfile" | "tmpnam" | "freopen" => self.mark(
                            file,
                            node,
                            format!("{FILE_OPERATION_OUTSIDE_V1} ({callee})"),
                        ),
                        "fopen" => match inner.get(2).and_then(string_literal) {
                            Some(mode) => {
                                let mode = String::from_utf8_lossy(&mode).into_owned();
                                if !matches!(mode.as_str(), "r" | "rb" | "w" | "wb" | "a" | "ab") {
                                    self.mark(
                                        file,
                                        node,
                                        format!("{FILE_OPERATION_OUTSIDE_V1} (fopen mode {mode})"),
                                    );
                                }
                            }
                            None => self.mark(
                                file,
                                node,
                                format!(
                                    "{FILE_OPERATION_OUTSIDE_V1} (fopen with a mode that is not a literal)"
                                ),
                            ),
                        },
                        "qsort" => self.uses_qsort = true,
                        name if STD_OUTSIDE_V1.contains(&name)
                            && !self.project_functions.contains(name) =>
                        {
                            self.mark(
                                file,
                                node,
                                format!("standard library function outside the v1 runtime ({name})"),
                            );
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
        for child in clang::children(node) {
            self.scan_body(file, child);
        }
    }

    /// `#include <...>` lines of a file outside the C standard library or
    /// outside v1.
    fn scan_includes(&mut self, file: &str, text: &str) {
        for (i, line) in text.lines().enumerate() {
            let Some(name) = include_target(line, '<', '>') else {
                continue;
            };
            let construct =
                if let Some((_, why)) = HEADERS_OUTSIDE_V1.iter().find(|(h, _)| *h == name) {
                    why.to_string()
                } else if !STANDARD_HEADERS.contains(&name.as_str()) {
                    format!("header outside the C standard library (<{name}>)")
                } else {
                    continue;
                };
            self.push_unsupported(file, i as u32 + 1, 1, construct, line);
        }
    }

    fn mark(&mut self, file: &str, node: &Value, construct: String) {
        let offset = node_offset(node).unwrap_or(0);
        let text = self.sources.get(file).map_or("", String::as_str);
        let (line, column) = line_col(text, offset);
        let excerpt = text
            .lines()
            .nth(line as usize - 1)
            .unwrap_or("")
            .to_string();
        self.push_unsupported(file, line, column, construct, &excerpt);
    }

    fn push_unsupported(
        &mut self,
        file: &str,
        line: u32,
        column: u32,
        construct: String,
        excerpt: &str,
    ) {
        let entry = Unsupported {
            file: file.to_string(),
            line,
            column,
            construct,
            excerpt: excerpt.trim().chars().take(EXCERPT_CHARS).collect(),
        };
        if !self.unsupported.contains(&entry) {
            self.unsupported.push(entry);
        }
    }

    /// The source text of a declaration and where it is.
    fn snippet(&self, file: &str, node: &Value) -> Snippet {
        let text = self.sources.get(file).map_or("", String::as_str);
        let (start, end) = clang::byte_range(node).unwrap_or((0, 0));
        let (start, end) = (start.min(text.len()), end.min(text.len()));
        let source = text.get(start..end).unwrap_or("").to_string();
        let (line, column) = line_col(text, start as u64);
        let (end_line, _) = line_col(text, end as u64);
        Snippet {
            span: Span {
                line,
                column,
                end_line,
            },
            source,
        }
    }

    fn text_of(&self, file: &str, node: &Value) -> String {
        self.snippet(file, node).source
    }
}

fn param(name: String, ty: Type, mutated: bool) -> Param {
    Param {
        name,
        ty,
        optional: false,
        rest: false,
        default: None,
        pattern: None,
        mutated,
        observed: Vec::new(),
        keywords: false,
        indexed: false,
    }
}

fn named(place: &Place) -> Type {
    Type::Named {
        name: place.item.clone(),
        file: place.module.clone(),
        args: Vec::new(),
    }
}

fn builtin_type(name: &str) -> Type {
    if let Some((bits, signed)) = ctype::builtin_int(name) {
        return Type::CInt {
            bits,
            signed,
            name: name.into(),
        };
    }
    match name {
        "float" => Type::CFloat { bits: 32 },
        "double" => Type::CFloat { bits: 64 },
        "void" => Type::Void,
        "_Bool" => Type::Boolean,
        other => Type::Other { text: other.into() },
    }
}

/// A typedef whose type is the struct of the same name (`typedef struct
/// point point;`): one item, the struct.
fn names_its_struct(node: &Value, name: &str) -> bool {
    clang::kind(node) == "TypedefDecl"
        && clang::qual_type(node)
            .and_then(|(q, _)| ctype::parse(q))
            .is_some_and(
                |t| matches!(t, CType::Base { name: Base::Struct(tag), .. } if tag == name),
            )
}

fn tag_used(node: &Value) -> &str {
    node.get("tagUsed").and_then(Value::as_str).unwrap_or("")
}

fn node_id(node: &Value) -> String {
    node.get("id")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string()
}

fn record_is_complete(node: &Value) -> bool {
    node.get("completeDefinition")
        .and_then(Value::as_bool)
        .unwrap_or(false)
}

/// The record declaration inside a typedef's type (`ElaboratedType` /
/// `RecordType` with `ownedTagDecl` or `decl`): clang 18 puts the
/// definition of `typedef struct {...} t;` there.
fn find_record(node: &Value) -> Option<&Value> {
    if clang::kind(node) == "RecordDecl" && record_is_complete(node) {
        return Some(node);
    }
    for key in ["ownedTagDecl", "decl"] {
        if let Some(found) = node.get(key).and_then(find_record) {
            return Some(found);
        }
    }
    clang::children(node).iter().find_map(find_record)
}

/// An array of function pointers (`int (*ops[])(int)`): dynamic dispatch
/// through a table, outside v1 (decision 5).
fn is_function_table(t: &CType) -> bool {
    match t {
        CType::Array { element, .. } => match element.as_ref() {
            CType::Pointer { target, .. } => matches!(target.as_ref(), CType::Function { .. }),
            other => is_function_table(other),
        },
        _ => false,
    }
}

/// The function a call calls by name (`f(x)`, not through a pointer).
fn callee_name(node: &Value) -> Option<&str> {
    match clang::kind(node) {
        "ImplicitCastExpr" | "ParenExpr" => clang::children(node).first().and_then(callee_name),
        "DeclRefExpr" => {
            let decl = node.get("referencedDecl")?;
            (clang::kind(decl) == "FunctionDecl")
                .then(|| clang::name(decl))
                .flatten()
        }
        _ => None,
    }
}

/// The bytes of a string literal argument (through casts).
fn string_literal(node: &Value) -> Option<Vec<u8>> {
    match clang::kind(node) {
        "ImplicitCastExpr" | "ParenExpr" => clang::children(node).first().and_then(string_literal),
        "StringLiteral" => c_string(node.get("value")?.as_str()?),
        _ => None,
    }
}

/// The value of a literal initializer: a string (valid UTF-8), an integer,
/// a character or a floating number.
fn literal(node: &Value) -> Option<Value> {
    match clang::kind(node) {
        "ImplicitCastExpr" | "ParenExpr" | "ConstantExpr" if clang::children(node).len() == 1 => {
            literal(&clang::children(node)[0])
        }
        "StringLiteral" => {
            let bytes = c_string(node.get("value")?.as_str()?)?;
            String::from_utf8(bytes).ok().map(Value::String)
        }
        "IntegerLiteral" => node
            .get("value")?
            .as_str()?
            .parse::<i64>()
            .ok()
            .map(Value::from),
        "CharacterLiteral" => {
            let v = node.get("value")?.as_i64()?;
            // clang prints an `int` character constant as unsigned 32 bits
            // (`'\xe9'` is 4294967273); its C value is -23, x86_64 `char`
            // being signed. Other character types keep their value.
            let int = clang::qual_type(node).is_some_and(|(q, _)| q == "int");
            Some(Value::from(if int {
                i64::from(v as u32 as i32)
            } else {
                v
            }))
        }
        "FloatingLiteral" => node
            .get("value")?
            .as_str()?
            .parse::<f64>()
            .ok()
            .and_then(|v| serde_json::Number::from_f64(v).map(Value::Number)),
        "UnaryOperator" if node.get("opcode").and_then(Value::as_str) == Some("-") => {
            match literal(clang::children(node).first()?)? {
                Value::Number(n) if n.is_i64() => n.as_i64().map(|v| Value::from(-v)),
                Value::Number(n) => n
                    .as_f64()
                    .and_then(|v| serde_json::Number::from_f64(-v).map(Value::Number)),
                _ => None,
            }
        }
        _ => None,
    }
}

/// A C string literal as clang prints it (`"a\n"`, with the quotes) to
/// its bytes; `None` for wide and other prefixed literals.
pub fn c_string(text: &str) -> Option<Vec<u8>> {
    let inner = text.strip_prefix('"')?.strip_suffix('"')?;
    let bytes = inner.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        i += 1;
        if b != b'\\' {
            out.push(b);
            continue;
        }
        let e = *bytes.get(i)?;
        i += 1;
        match e {
            b'n' => out.push(b'\n'),
            b't' => out.push(b'\t'),
            b'r' => out.push(b'\r'),
            b'a' => out.push(7),
            b'b' => out.push(8),
            b'f' => out.push(12),
            b'v' => out.push(11),
            b'e' => out.push(27),
            b'\\' | b'"' | b'\'' | b'?' => out.push(e),
            b'x' => {
                let start = i;
                while i < bytes.len() && bytes[i].is_ascii_hexdigit() {
                    i += 1;
                }
                let v =
                    u32::from_str_radix(std::str::from_utf8(&bytes[start..i]).ok()?, 16).ok()?;
                out.push(u8::try_from(v).ok()?);
            }
            b'0'..=b'7' => {
                let start = i - 1;
                while i < bytes.len() && i < start + 3 && (b'0'..=b'7').contains(&bytes[i]) {
                    i += 1;
                }
                let v = u32::from_str_radix(std::str::from_utf8(&bytes[start..i]).ok()?, 8).ok()?;
                out.push(u8::try_from(v).ok()?);
            }
            _ => return None,
        }
    }
    Some(out)
}

/// Where a node starts in its file (the expansion place inside a macro).
fn node_offset(node: &Value) -> Option<u64> {
    let loc = node
        .get("range")
        .and_then(|r| r.get("begin"))
        .or_else(|| node.get("loc"))?;
    let loc = loc.get("expansionLoc").unwrap_or(loc);
    loc.get("offset")?.as_u64()
}

/// 1-based line and column (in characters) of a byte offset.
fn line_col(text: &str, offset: u64) -> (u32, u32) {
    let offset = (offset as usize).min(text.len());
    let offset = (0..=offset)
        .rev()
        .find(|&o| text.is_char_boundary(o))
        .unwrap_or(0);
    let before = &text[..offset];
    let line = before.matches('\n').count() as u32 + 1;
    let line_start = before.rfind('\n').map_or(0, |i| i + 1);
    let column = text[line_start..offset].chars().count() as u32 + 1;
    (line, column)
}

/// `#include "x.h"` and `#include <x.h>` targets.
fn include_target(line: &str, open: char, close: char) -> Option<String> {
    let rest = line.trim_start().strip_prefix('#')?.trim_start();
    let rest = rest.strip_prefix("include")?.trim_start();
    let rest = rest.strip_prefix(open)?;
    let end = rest.find(close)?;
    Some(rest[..end].to_string())
}

fn quoted_includes(text: &str) -> Vec<String> {
    text.lines()
        .filter_map(|line| include_target(line, '"', '"'))
        .collect()
}

/// The project file `#include "header"` in `from` names: next to `from`,
/// else from the top of `src`.
fn resolve_include(from: &str, header: &str, sources: &BTreeMap<String, String>) -> Option<String> {
    let dir = from.rsplit_once('/').map_or("", |(d, _)| d);
    let near = if dir.is_empty() {
        header.to_string()
    } else {
        format!("{dir}/{header}")
    };
    project_file(&near, sources).or_else(|| project_file(header, sources))
}

/// The `#define`s of a file, with their continuation lines, except include
/// guards (`#ifndef X` then `#define X` with nothing after it).
fn defines(text: &str) -> Vec<Snippet> {
    let lines: Vec<&str> = text.lines().collect();
    let mut guards = BTreeSet::new();
    let mut out = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i];
        let directive = line.trim_start().strip_prefix('#').map(str::trim_start);
        if let Some(rest) = directive.and_then(|d| d.strip_prefix("ifndef")) {
            guards.insert(rest.trim().to_string());
        }
        let Some(rest) = directive.and_then(|d| d.strip_prefix("define")) else {
            i += 1;
            continue;
        };
        let first = i;
        let mut source = line.to_string();
        while source.ends_with('\\') && i + 1 < lines.len() {
            i += 1;
            source.push('\n');
            source.push_str(lines[i]);
        }
        let body = rest.trim();
        let guard = guards.contains(body) && !body.contains(char::is_whitespace);
        if !guard {
            out.push(Snippet {
                span: Span {
                    line: first as u32 + 1,
                    column: 1,
                    end_line: i as u32 + 1,
                },
                source,
            });
        }
        i += 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn c_strings_decode_their_escapes() {
        assert_eq!(
            c_string(r#""a\n\t\\\"\x41\101\0z""#).unwrap(),
            b"a\n\t\\\"AA\0z"
        );
        assert!(c_string(r#"L"wide""#).is_none());
    }

    #[test]
    fn include_guards_are_not_macros() {
        let found = defines(
            "#ifndef T_H\n#define T_H\n#define INIT { NULL, 0 }\n#define SQ(x) \\\n  ((x) * (x))\n#endif\n",
        );
        let texts: Vec<&str> = found.iter().map(|s| s.source.as_str()).collect();
        assert_eq!(
            texts,
            [
                "#define INIT { NULL, 0 }",
                "#define SQ(x) \\\n  ((x) * (x))"
            ]
        );
        assert_eq!((found[1].span.line, found[1].span.end_line), (4, 5));
    }

    #[test]
    fn lines_and_columns_count_characters() {
        let text = "ab\n한c\nd";
        assert_eq!(line_col(text, 0), (1, 1));
        assert_eq!(line_col(text, 6), (2, 2));
        assert_eq!(line_col(text, 8), (3, 1));
    }
}
