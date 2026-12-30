//! Reading the model's answer: Rust code blocks, parsed with `syn`, each
//! function matched to its slot and checked before it goes into the crate.
//!
//! An answer is refused function by function (`docs/convert.md`):
//! - a signature the rules wrote must come back unchanged (receiver,
//!   parameter names and types, return type);
//! - no `unsafe` or `extern`, no crate outside the allowed list, no process
//!   started (`std::process` beyond exiting; a Python, C, Go or Java crate
//!   no `std::process` at all, the runtime exits), no network, and no file
//!   written unless the original function writes files;
//! - functions the rules wrote, and items other than functions, `use` lines,
//!   helper types, consts and `impl` blocks, are not taken.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use proc_macro2::{Delimiter, Spacing, TokenStream, TokenTree};
use quote::ToTokens;
use syn::ext::IdentExt;
use syn::parse::Parser;

use crate::crate_check::{self, ALLOWED_CRATES, ALLOWED_PROCESS_ITEMS};
use crate::skeleton::{
    Filled, RUNTIME_C_WRITES, RUNTIME_GO_WRITES, RUNTIME_JS_WRITES, RUNTIME_JVM_WRITES,
    RUNTIME_PY_WRITES, Skeleton, Slot, SlotKind,
};

/// Path roots every module may use besides the allowed crates and the
/// crate's own modules.
const STD_ROOTS: &[&str] = &["std", "core", "alloc", "crate", "self", "super", "Self"];
/// Primitive types, which start paths like `f64::from` or `str::len`.
const PRIMITIVES: &[&str] = &[
    "i8", "i16", "i32", "i64", "i128", "isize", "u8", "u16", "u32", "u64", "u128", "usize", "f32",
    "f64", "bool", "char", "str",
];
/// Names that only exist to talk over the network (a Unix socket also
/// creates a file where it binds).
const NETWORK_NAMES: &[&str] = &[
    "TcpStream",
    "TcpListener",
    "UdpSocket",
    "ToSocketAddrs",
    "UnixStream",
    "UnixListener",
    "UnixDatagram",
];

/// Why part of an answer was not taken.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    /// The slot or helper it concerns, when known.
    pub id: Option<String>,
    pub message: String,
}

/// The parts of an answer that passed the checks, and the problems.
#[derive(Debug, Clone, Default)]
pub struct Answer {
    /// Slot id and the function's code.
    pub functions: Vec<(String, String)>,
    /// Module, key (`fn name`, `struct Name`, `impl Trait for Name`) and code.
    pub items: Vec<(String, String, String)>,
    /// Module, type, method name and code.
    pub methods: Vec<(String, String, String, String)>,
    /// Module and `use` line.
    pub uses: Vec<(String, String)>,
    pub problems: Vec<Problem>,
    /// Helper items left out without asking again, for the report's notes:
    /// items the skeleton already declares (`pub const LIMIT: f64`, `pub
    /// type Pair = (...)`), which a second copy would make a name clash
    /// (E0428) the model cannot fix.
    pub dropped: Vec<String>,
}

impl Answer {
    /// Puts the accepted parts into `filled`.
    pub fn apply(&self, filled: &mut Filled) {
        for (id, code) in &self.functions {
            filled.functions.insert(id.clone(), code.clone());
        }
        for (module, key, code) in &self.items {
            filled.set_item(module, key, code.clone());
        }
        for (module, owner, name, code) in &self.methods {
            filled.set_method(module, owner, name, code.clone());
        }
        // The names each module imports, read once (issue #69: reading
        // every line again for each new one took 4000 lines past a
        // minute).
        let mut imported: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for (module, line) in &self.uses {
            let lines = filled.uses.entry(module.clone()).or_default();
            let names = imported
                .entry(module.clone())
                .or_insert_with(|| lines.iter().filter_map(|l| use_leaf_name(l)).collect());
            // One name, one import: a second `use` of a name already
            // imported would not compile.
            if let Some(name) = use_leaf_name(line)
                && !names.insert(name)
            {
                continue;
            }
            lines.insert(line.clone());
        }
    }

    /// Ids of everything accepted.
    pub fn accepted_ids(&self) -> BTreeSet<String> {
        let mut ids: BTreeSet<String> = self.functions.iter().map(|(id, _)| id.clone()).collect();
        ids.extend(self.items.iter().map(|(m, k, _)| format!("{m}::{k}")));
        ids.extend(
            self.methods
                .iter()
                .map(|(m, o, n, _)| format!("{m}::{o}::{n}")),
        );
        ids
    }
}

/// A fenced code block of an answer and the module its header names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Block {
    /// From a first line `// file: src/<module>.rs`.
    pub module: Option<String>,
    pub code: String,
}

/// The fenced code blocks (```` ```rust ````, ```` ```rs ```` or no
/// language) of an answer, in order. Without any fence the whole answer is
/// one block.
pub fn blocks(text: &str) -> Vec<Block> {
    let mut out = Vec::new();
    let mut lines = text.lines();
    let mut fenced = false;
    while let Some(line) = lines.next() {
        let trimmed = line.trim_start();
        let Some(lang) = trimmed.strip_prefix("```") else {
            continue;
        };
        fenced = true;
        let lang = lang.trim();
        let wanted = lang.is_empty() || lang == "rust" || lang == "rs";
        let mut code = String::new();
        for inner in lines.by_ref() {
            if inner.trim_start().starts_with("```") {
                break;
            }
            code.push_str(inner);
            code.push('\n');
        }
        if wanted {
            out.push(block(code));
        }
    }
    if !fenced {
        out.push(block(text.to_string()));
    }
    out
}

fn block(code: String) -> Block {
    let first = code.lines().find(|l| !l.trim().is_empty()).unwrap_or("");
    let module = first
        .trim()
        .strip_prefix("// file:")
        .map(str::trim)
        .and_then(|p| p.strip_prefix("src/"))
        .and_then(|p| p.strip_suffix(".rs"))
        .map(str::to_string);
    Block { module, code }
}

/// What may be answered.
pub struct Ask<'a> {
    pub skeleton: &'a Skeleton,
    /// Module of blocks without a `// file:` line.
    pub default_module: Option<&'a str>,
    /// Slots the model may write in this answer (ids).
    pub wanted: &'a BTreeSet<String>,
    /// Every wanted slot must be in the answer (filling); otherwise the
    /// answer holds only what it changes (fixing).
    pub require_all: bool,
}

/// Reads an answer: the accepted functions, helpers and `use` lines, and
/// every problem. Slots asked for but missing are problems too.
pub fn read(ask: &Ask<'_>, text: &str) -> Answer {
    let mut answer = Answer::default();
    let found = blocks(text);
    let mut skeleton_types: BTreeSet<String> = ask
        .skeleton
        .slots
        .iter()
        .filter_map(|s| s.owner.as_deref())
        .map(|o| o.split_once(" for ").map_or(o, |(_, ty)| ty).to_string())
        .collect();
    for module in &ask.skeleton.modules {
        if let Ok(header) = syn::parse_file(&module.header) {
            skeleton_types.extend(header.items.iter().filter_map(|item| match item {
                syn::Item::Struct(s) => Some(s.ident.to_string()),
                syn::Item::Enum(e) => Some(e.ident.to_string()),
                syn::Item::Type(t) => Some(t.ident.to_string()),
                _ => None,
            }));
        }
    }
    if found.is_empty() {
        answer.problems.push(Problem {
            id: None,
            message: "응답에 Rust 코드 블록이 없습니다".into(),
        });
    }
    for block in &found {
        let module = match (&block.module, ask.default_module) {
            (Some(m), _) => m.clone(),
            (None, Some(m)) => m.to_string(),
            (None, None) => {
                answer.problems.push(Problem {
                    id: None,
                    message: "코드 블록 첫 줄에 `// file: src/<모듈>.rs`가 없습니다".into(),
                });
                continue;
            }
        };
        if !ask.skeleton.modules.iter().any(|m| m.name == module) {
            answer.problems.push(Problem {
                id: None,
                message: format!("크레이트에 없는 모듈입니다: src/{module}.rs"),
            });
            continue;
        }
        let file: syn::File = match syn::parse_file(&block.code) {
            Ok(file) => file,
            Err(e) => {
                answer.problems.push(Problem {
                    id: None,
                    message: format!(
                        "src/{module}.rs 코드 블록을 Rust로 읽지 못했습니다({}행): {e}",
                        e.span().start().line
                    ),
                });
                continue;
            }
        };
        let header = ask
            .skeleton
            .modules
            .iter()
            .find(|m| m.name == module)
            .and_then(|m| syn::parse_file(&m.header).ok());
        let in_scope_names = in_scope(ask.skeleton, &module);
        let table = SlotTable::new(ask.skeleton, &module, header.as_ref());
        let reader = Reader {
            ask,
            module: &module,
            code: &block.code,
            line_starts: std::iter::once(0)
                .chain(block.code.match_indices('\n').map(|(i, _)| i + 1))
                .collect(),
            local_roots: local_roots(ask.skeleton, &module, &file),
            in_scope: in_scope_names,
            table,
            imported: RefCell::new(
                answer
                    .uses
                    .iter()
                    .filter(|(m, _)| *m == module)
                    .filter_map(|(_, l)| use_leaf_name(l))
                    .collect(),
            ),
            skeleton_types: &skeleton_types,
            own_types: file
                .items
                .iter()
                .filter_map(|item| match item {
                    syn::Item::Struct(s) => Some(s.ident.to_string()),
                    syn::Item::Enum(e) => Some(e.ident.to_string()),
                    syn::Item::Type(t) => Some(t.ident.to_string()),
                    syn::Item::Union(u) => Some(u.ident.to_string()),
                    _ => None,
                })
                .collect(),
        };
        for item in &file.items {
            reader.item(item, &mut answer);
        }
    }
    let got = answer.accepted_ids();
    let refused: BTreeSet<String> = answer
        .problems
        .iter()
        .filter_map(|p| p.id.clone())
        .collect();
    for id in ask.wanted {
        if ask.require_all && !got.contains(id) && !refused.contains(id) {
            answer.problems.push(Problem {
                id: Some(id.clone()),
                message: "응답에 이 함수가 없습니다".into(),
            });
        }
    }
    answer
}

/// Lowercase path roots a module may use: the crate's modules, the
/// skeleton's `use` lines and the answer's own `use` lines.
fn local_roots(skeleton: &Skeleton, module: &str, file: &syn::File) -> BTreeSet<String> {
    let mut roots: BTreeSet<String> = skeleton.modules.iter().map(|m| m.name.clone()).collect();
    roots.extend(["js".to_string(), "thrown".to_string()]);
    if skeleton.is_python() {
        roots.insert("py".to_string());
    }
    if let Some(m) = skeleton.modules.iter().find(|m| m.name == module)
        && let Ok(header) = syn::parse_file(&m.header)
    {
        for item in &header.items {
            if let syn::Item::Use(u) = item {
                use_names(&u.tree, &mut roots);
            }
        }
    }
    for item in &file.items {
        if let syn::Item::Use(u) = item {
            use_names(&u.tree, &mut roots);
        }
    }
    roots
}

fn use_names(tree: &syn::UseTree, out: &mut BTreeSet<String>) {
    match tree {
        syn::UseTree::Path(p) => {
            // `a::{self}` names `a`.
            if let syn::UseTree::Group(g) = &*p.tree
                && g.items
                    .iter()
                    .any(|t| matches!(t, syn::UseTree::Name(n) if n.ident == "self"))
            {
                out.insert(p.ident.to_string());
            }
            use_names(&p.tree, out)
        }
        syn::UseTree::Name(n) => {
            out.insert(n.ident.to_string());
        }
        syn::UseTree::Rename(r) => {
            out.insert(r.rename.to_string());
        }
        syn::UseTree::Glob(_) => {}
        syn::UseTree::Group(g) => {
            for t in &g.items {
                use_names(t, out);
            }
        }
    }
}

/// Names a module has before any answer: the skeleton's imports and
/// declarations, and its free functions.
fn in_scope(skeleton: &Skeleton, module: &str) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    if let Some(m) = skeleton.modules.iter().find(|m| m.name == module)
        && let Ok(header) = syn::parse_file(&m.header)
    {
        for item in &header.items {
            match item {
                syn::Item::Use(u) => use_names(&u.tree, &mut names),
                syn::Item::Struct(s) => {
                    names.insert(s.ident.to_string());
                }
                syn::Item::Enum(e) => {
                    names.insert(e.ident.to_string());
                }
                syn::Item::Type(t) => {
                    names.insert(t.ident.to_string());
                }
                syn::Item::Const(c) => {
                    names.insert(c.ident.to_string());
                }
                syn::Item::Fn(f) => {
                    names.insert(f.sig.ident.to_string());
                }
                _ => {}
            }
        }
    }
    for slot in skeleton.module_slots(module) {
        if slot.owner.is_none() {
            names.insert(slot.name.clone());
        }
    }
    names
}

/// Splits a `use` tree into one `use` line per imported name, with the
/// name it brings in (`None` for `*` and `as _`).
fn flatten_use(
    tree: &syn::UseTree,
    prefix: &mut Vec<String>,
    out: &mut Vec<(String, Option<String>)>,
) {
    let join = |prefix: &[String], last: Option<&str>| {
        let mut parts: Vec<&str> = prefix.iter().map(String::as_str).collect();
        if let Some(last) = last {
            parts.push(last);
        }
        parts.join("::")
    };
    match tree {
        syn::UseTree::Path(p) => {
            prefix.push(p.ident.to_string());
            flatten_use(&p.tree, prefix, out);
            prefix.pop();
        }
        syn::UseTree::Name(n) => {
            let ident = n.ident.to_string();
            if ident == "self" {
                out.push((
                    format!("use {};", join(prefix, None)),
                    prefix.last().cloned(),
                ));
            } else {
                out.push((format!("use {};", join(prefix, Some(&ident))), Some(ident)));
            }
        }
        syn::UseTree::Rename(r) => {
            let ident = r.ident.to_string();
            let path = if ident == "self" {
                join(prefix, None)
            } else {
                join(prefix, Some(&ident))
            };
            let rename = r.rename.to_string();
            let name = (rename != "_").then(|| rename.clone());
            out.push((format!("use {path} as {rename};"), name));
        }
        syn::UseTree::Glob(_) => out.push((format!("use {};", join(prefix, Some("*"))), None)),
        syn::UseTree::Group(g) => {
            for t in &g.items {
                flatten_use(t, prefix, out);
            }
        }
    }
}

/// The name a one-name `use` line brings in.
pub fn use_leaf_name(line: &str) -> Option<String> {
    let item: syn::ItemUse = syn::parse_str(line).ok()?;
    let mut leaves = Vec::new();
    flatten_use(&item.tree, &mut Vec::new(), &mut leaves);
    match leaves.as_slice() {
        [(_, name)] => name.clone(),
        _ => None,
    }
}

/// The slots and declared types of one module, by name: built once per
/// code block, so that reading an answer is linear in its items (issue
/// #69: looking each item up among the module's slots, and its type in
/// the header's text, made 4000 `impl` blocks take 29 seconds).
#[derive(Default)]
struct SlotTable<'a> {
    /// Free functions by name.
    free: HashMap<&'a str, &'a Slot>,
    /// Methods by owner (`Text`, `Formatter for Text`) and name.
    methods: HashMap<(String, String), &'a Slot>,
    /// Every slot owner.
    owners: HashSet<&'a str>,
    /// The owners `Trait for Ty`, by the trait's last segment and the type.
    trait_blocks: HashMap<(String, String), &'a str>,
    /// Types the module's header declares (`pub struct Name`).
    declared: HashSet<String>,
    /// Some slot of the module comes from code that writes files.
    writes: bool,
}

impl<'a> SlotTable<'a> {
    /// The first slot of a name wins, as a search in slot order found it.
    fn new(skeleton: &'a Skeleton, module: &str, header: Option<&syn::File>) -> Self {
        let mut table = SlotTable::default();
        for slot in skeleton.slots.iter().filter(|s| s.module == module) {
            table.writes |= slot.writes_files;
            let Some(owner) = slot.owner.as_deref() else {
                table.free.entry(slot.name.as_str()).or_insert(slot);
                continue;
            };
            table.owners.insert(owner);
            table
                .methods
                .entry((owner.to_string(), slot.name.clone()))
                .or_insert(slot);
            if let Some((tr, ty)) = owner.split_once(" for ") {
                let last = tr.rsplit("::").next().unwrap_or(tr).trim();
                table
                    .trait_blocks
                    .entry((last.to_string(), ty.to_string()))
                    .or_insert(owner);
            }
        }
        for item in header.map_or(&[][..], |h| &h.items[..]) {
            let (vis, ident) = match item {
                syn::Item::Struct(s) => (&s.vis, &s.ident),
                syn::Item::Enum(e) => (&e.vis, &e.ident),
                syn::Item::Type(t) => (&t.vis, &t.ident),
                _ => continue,
            };
            if matches!(vis, syn::Visibility::Public(_)) {
                table.declared.insert(ident.to_string());
            }
        }
        table
    }

    fn method(&self, owner: &str, name: &str) -> Option<&'a Slot> {
        self.methods
            .get(&(owner.to_string(), name.to_string()))
            .copied()
    }
}

struct Reader<'a> {
    ask: &'a Ask<'a>,
    module: &'a str,
    code: &'a str,
    /// The byte offset each line of `code` starts at.
    line_starts: Vec<usize>,
    local_roots: BTreeSet<String>,
    in_scope: BTreeSet<String>,
    table: SlotTable<'a>,
    /// The names the answer's `use` lines bring into this module so far.
    imported: RefCell<BTreeSet<String>>,
    /// The types of every module of the skeleton: those the headers
    /// declare and the slot owners'.
    skeleton_types: &'a BTreeSet<String>,
    /// The types the answer's code block declares.
    own_types: BTreeSet<String>,
}

impl Reader<'_> {
    /// The byte offset of a span position in `code`, as
    /// [`crate::skeleton::offset`] finds it, from the line table.
    fn offset(&self, at: proc_macro2::LineColumn) -> Option<usize> {
        let start = *self.line_starts.get(at.line.checked_sub(1)?)?;
        let rest = &self.code[start..];
        let column = rest
            .char_indices()
            .nth(at.column)
            .map_or(rest.len(), |(i, _)| i);
        Some(start + column)
    }

    /// The item's text as the model wrote it, with the indentation of an
    /// item nested in an `impl` block taken off.
    fn text_of(&self, tokens: TokenStream) -> Option<String> {
        let mut iter = tokens.into_iter();
        let first = iter.next()?;
        let last = iter.last().unwrap_or_else(|| first.clone());
        let start = first.span().start();
        let text = self
            .code
            .get(self.offset(start)?..self.offset(last.span().end())?)?;
        let indent = self
            .line_starts
            .get(start.line.saturating_sub(1))
            .map(|&at| {
                self.code[at..]
                    .chars()
                    .take_while(|c| *c == ' ')
                    .count()
                    .min(start.column)
            })
            .unwrap_or(0);
        let mut out = String::new();
        for (i, line) in text.split_inclusive('\n').enumerate() {
            if i == 0 {
                out.push_str(line);
                continue;
            }
            let spaces = line.chars().take_while(|c| *c == ' ').count().min(indent);
            out.push_str(&line[spaces..]);
        }
        Some(out)
    }

    /// Whether code in this module may write files: some function of the
    /// module comes from TypeScript or Python that writes files.
    fn module_writes(&self) -> bool {
        self.table.writes
    }

    fn item(&self, item: &syn::Item, answer: &mut Answer) {
        match item {
            syn::Item::Use(u) => {
                // `check` runs `use_problems` on every `use`, this one too.
                let writes = if self.module_writes() {
                    Writes::Allowed
                } else {
                    Writes::NotInOriginal
                };
                let problems = self.check(u.to_token_stream(), writes);
                if problems.is_empty() {
                    // One line per imported name; names the module already
                    // has (the skeleton's imports, its own items) are left
                    // out.
                    let mut prefix = Vec::new();
                    if u.leading_colon.is_some() {
                        prefix.push(String::new());
                    }
                    let mut leaves = Vec::new();
                    flatten_use(&u.tree, &mut prefix, &mut leaves);
                    let mut imported = self.imported.borrow_mut();
                    for (line, name) in leaves {
                        let taken = name
                            .as_ref()
                            .is_some_and(|n| self.in_scope.contains(n) || imported.contains(n));
                        if !taken {
                            imported.extend(name);
                            answer.uses.push((self.module.to_string(), line));
                        }
                    }
                } else {
                    for message in problems {
                        answer.problems.push(Problem { id: None, message });
                    }
                }
            }
            syn::Item::Fn(f) => {
                let name = f.sig.ident.to_string();
                match self.table.free.get(name.as_str()) {
                    Some(slot) => self.slot_fn(slot, &f.vis, &f.sig, f.to_token_stream(), answer),
                    None => self.helper(format!("fn {name}"), item.to_token_stream(), answer),
                }
            }
            syn::Item::Impl(imp) => self.impl_block(imp, answer),
            syn::Item::Struct(s) => self.helper(
                format!("struct {}", s.ident),
                item.to_token_stream(),
                answer,
            ),
            syn::Item::Enum(e) => {
                self.helper(format!("enum {}", e.ident), item.to_token_stream(), answer)
            }
            syn::Item::Type(t) => {
                self.helper(format!("type {}", t.ident), item.to_token_stream(), answer)
            }
            syn::Item::Const(c) => {
                self.helper(format!("const {}", c.ident), item.to_token_stream(), answer)
            }
            syn::Item::Trait(t) => {
                self.helper(format!("trait {}", t.ident), item.to_token_stream(), answer)
            }
            syn::Item::Static(s) if matches!(s.mutability, syn::StaticMutability::None) => self
                .helper(
                    format!("static {}", s.ident),
                    item.to_token_stream(),
                    answer,
                ),
            other => answer.problems.push(Problem {
                id: None,
                message: format!(
                    "함수, use, 보조 타입, 상수, impl 블록 말고는 받지 않습니다: {}",
                    item_kind(other)
                ),
            }),
        }
    }

    fn helper(&self, key: String, tokens: TokenStream, answer: &mut Answer) {
        let id = format!("{}::{key}", self.module);
        // An item the skeleton already has (often a literal constant or a
        // type alias written out again): the skeleton's copy stays.
        if let Some((kind, name)) = key.split_once(' ')
            && matches!(
                kind,
                "fn" | "struct" | "enum" | "type" | "const" | "trait" | "static"
            )
            && self.in_scope.contains(name)
        {
            answer.dropped.push(format!(
                "{id}: 뼈대에 이미 있는 이름이라 모델이 다시 쓴 보조 항목을 뺐습니다(뼈대의 것을 씁니다)"
            ));
            return;
        }
        let problems = self.check(tokens.clone(), Writes::Helper);
        if !problems.is_empty() {
            for message in problems {
                answer.problems.push(Problem {
                    id: Some(id.clone()),
                    message,
                });
            }
            return;
        }
        if let Some(text) = self.text_of(tokens) {
            answer.items.push((self.module.to_string(), key, text));
        }
    }

    fn impl_block(&self, imp: &syn::ItemImpl, answer: &mut Answer) {
        let self_name = match &*imp.self_ty {
            syn::Type::Path(p) if p.qself.is_none() && p.path.segments.len() == 1 => {
                Some(p.path.segments[0].ident.to_string())
            }
            _ => None,
        };
        // Issue #69: the type, past references and parentheses, is one
        // name; a path (`impl Drop for crate::report::Text`) adds to
        // another module's type, which no check here sees.
        let Ok(base_name) = impl_type_name(&imp.self_ty) else {
            answer.problems.push(Problem {
                id: None,
                message: format!(
                    "impl 블록의 타입은 경로 없이 이름 하나로 써야 합니다(다른 모듈의 타입에는 구현을 더할 수 없습니다): impl .. for {}",
                    imp.self_ty.to_token_stream()
                ),
            });
            return;
        };
        let known = self_name.as_ref().is_some_and(|name| {
            self.table.owners.contains(name.as_str()) || self.table.declared.contains(name)
        });
        // A skeleton type of another module, imported by its name.
        let skeleton_type = base_name
            .as_ref()
            .is_some_and(|n| self.skeleton_types.contains(n) && !self.own_types.contains(n));
        // Go: the methods a type has for a project interface are slots in
        // the skeleton's `impl Trait for Type` block (the slot's owner is
        // that block, `Formatter for Text`).
        if let (Some((_, path, _)), Some(name)) = (&imp.trait_, &self_name)
            && let Some(block) = self.trait_block(path, name)
        {
            self.trait_impl_block(imp, &block, answer);
            return;
        }
        // An `impl<T> Stack<T>` block of a generic class holds its methods.
        let generic_ok = imp.generics.params.is_empty()
            || self_name
                .as_ref()
                .is_some_and(|name| self.ask.skeleton.generic_owner(self.module, name));
        if imp.trait_.is_some() || !known || !generic_ok {
            // A trait impl, or an impl of the answer's own helper type: one
            // helper item.
            let ty = imp.self_ty.to_token_stream().to_string();
            let key = match &imp.trait_ {
                Some((_, path, _)) => format!(
                    "impl {} for {ty}",
                    path.to_token_stream().to_string().replace(' ', "")
                ),
                None => format!("impl {ty}"),
            };
            if imp.trait_.is_some() && (known || skeleton_type) {
                answer.problems.push(Problem {
                    id: None,
                    message: format!(
                        "뼈대가 정한 타입에는 트레이트 구현을 더할 수 없습니다: {key}"
                    ),
                });
                return;
            }
            self.helper(key, imp.to_token_stream(), answer);
            return;
        }
        let owner = self_name.expect("known types have a name");
        for impl_item in &imp.items {
            let syn::ImplItem::Fn(f) = impl_item else {
                answer.problems.push(Problem {
                    id: None,
                    message: format!("impl {owner} 블록에는 함수만 둘 수 있습니다"),
                });
                continue;
            };
            let name = f.sig.ident.to_string();
            match self.table.method(&owner, &name) {
                Some(slot) => self.slot_fn(slot, &f.vis, &f.sig, f.to_token_stream(), answer),
                None => {
                    let id = format!("{}::{owner}::{name}", self.module);
                    let problems = self.check(f.to_token_stream(), Writes::Helper);
                    if !problems.is_empty() {
                        for message in problems {
                            answer.problems.push(Problem {
                                id: Some(id.clone()),
                                message,
                            });
                        }
                        continue;
                    }
                    if let Some(text) = self.text_of(f.to_token_stream()) {
                        answer
                            .methods
                            .push((self.module.to_string(), owner.clone(), name, text));
                    }
                }
            }
        }
    }

    /// The skeleton's trait block of this module that `impl <path> for
    /// <ty>` fills: a slot owner `Trait for Ty` whose trait has the same
    /// last segment as `path` (`Formatter`, `crate::report::Formatter`).
    fn trait_block(&self, path: &syn::Path, ty: &str) -> Option<String> {
        let last = path.segments.last()?.ident.to_string();
        self.table
            .trait_blocks
            .get(&(last, ty.to_string()))
            .map(|owner| owner.to_string())
    }

    /// The methods of a trait block the skeleton has (`impl Formatter for
    /// Text`): each must be one of its slots, written without `pub` (a
    /// trait's methods take no visibility).
    fn trait_impl_block(&self, imp: &syn::ItemImpl, block: &str, answer: &mut Answer) {
        for impl_item in &imp.items {
            let syn::ImplItem::Fn(f) = impl_item else {
                answer.problems.push(Problem {
                    id: None,
                    message: format!("impl {block} 블록에는 함수만 둘 수 있습니다"),
                });
                continue;
            };
            let name = f.sig.ident.to_string();
            match self.table.method(block, &name) {
                Some(slot) => self.slot_fn(slot, &f.vis, &f.sig, f.to_token_stream(), answer),
                None => answer.problems.push(Problem {
                    id: None,
                    message: format!(
                        "impl {block} 블록에는 트레이트의 메서드만 둘 수 있습니다: {name}(보조 함수는 블록 밖에 두세요)"
                    ),
                }),
            }
        }
    }

    fn slot_fn(
        &self,
        slot: &Slot,
        vis: &syn::Visibility,
        sig: &syn::Signature,
        tokens: TokenStream,
        answer: &mut Answer,
    ) {
        let refuse = |answer: &mut Answer, message: String| {
            answer.problems.push(Problem {
                id: Some(slot.id.clone()),
                message,
            });
        };
        if slot.rule_body.is_some() {
            refuse(answer, "규칙이 쓴 함수라 바꿀 수 없습니다".into());
            return;
        }
        if !self.ask.wanted.contains(&slot.id) {
            refuse(answer, "이번에 묻지 않은 함수입니다".into());
            return;
        }
        if let Some(rule) = &slot.signature {
            match same_signature(rule, sig, slot.owner.as_deref()) {
                Ok(()) => {}
                Err(got) => {
                    refuse(
                        answer,
                        format!("시그니처가 뼈대와 다릅니다. 뼈대: `{rule}` 응답: `{got}`"),
                    );
                    return;
                }
            }
        }
        // The thread-local of a shared constant the model types calls this
        // function with no arguments and takes its return type; without
        // one the modules that import it stop the whole build (E0432).
        if slot.kind == SlotKind::SharedConstant
            && slot.signature.is_none()
            && (!sig.inputs.is_empty() || !sig.generics.params.is_empty())
        {
            refuse(
                answer,
                format!(
                    "공유 상수의 처음 값을 만드는 함수라 매개변수와 제네릭 없이 써야 합니다(`fn {}() -> 타입`). 규칙이 이 함수를 인자 없이 불러 `{}`를 선언합니다",
                    slot.name,
                    crate::skeleton::shared_state_name(&slot.ts_name)
                ),
            );
            return;
        }
        let writes = if slot.writes_files {
            Writes::Allowed
        } else {
            Writes::NotInOriginal
        };
        let mut problems = self.check(tokens.clone(), writes);
        // Issue #57: Python's `$` (not MULTILINE) also matches before one
        // final newline, which only the runtime's helpers reproduce.
        if slot.regex_helper && !calls_regex_helper(&tokens) {
            problems.push(REGEX_HELPER_PROBLEM.to_string());
        }
        // Issue #71: how the answer writes its permission arguments is not
        // checked here; the runtime refuses bits past the caps the rules
        // hand it, and compare checks the bits of what each case made.
        if slot.writes_files {
            problems.extend(self.rt_write_problems(slot, &tokens));
        }
        if !problems.is_empty() {
            for message in problems {
                refuse(answer, message);
            }
            return;
        }
        let Some(mut text) = self.text_of(tokens) else {
            refuse(answer, "함수 원문을 찾지 못했습니다".into());
            return;
        };
        // A method of a trait block takes no `pub` (E0449).
        let in_trait = slot.owner.as_deref().is_some_and(|o| o.contains(" for "));
        if matches!(vis, syn::Visibility::Inherited) && !in_trait {
            text = make_pub(&text, sig);
        }
        if in_trait && !matches!(vis, syn::Visibility::Inherited) {
            refuse(
                answer,
                "트레이트 구현의 메서드에는 pub을 붙일 수 없습니다".into(),
            );
            return;
        }
        answer.functions.push((slot.id.clone(), text));
    }

    /// Problems in the tokens of one item.
    /// The source language, as the problems name it.
    fn lang(&self) -> &'static str {
        if self.ask.skeleton.is_python() {
            "Python"
        } else if self.ask.skeleton.is_c() {
            "C"
        } else if self.ask.skeleton.is_go() {
            "Go"
        } else if self.ask.skeleton.is_java() {
            "Java"
        } else {
            "TypeScript"
        }
    }

    /// Issue #69: the runtime's file-changing calls in a slot whose
    /// original changes files. Each is called where it is named (not
    /// taken as a value, which would hide the calls); in a closure or a
    /// nested function only where the original's write is in a function
    /// literal; and in TypeScript, Go and Java a slot makes no more calls of
    /// one function than the frontend recorded calls of its original
    /// (`os.MkdirAll` for `rt_mkdir_all`). A mode the frontend could not
    /// follow is refused (issue #43; `convert` stops before asking for
    /// such a function, issue #45).
    ///
    /// Issue #71: the permission arguments themselves are not read. The
    /// runtime refuses bits past the caps the rules hand it from the
    /// frontend's records (`skeleton::mode_caps`), whatever expression
    /// gives them (a name, an alias, `&mut`, a caller's value), and
    /// compare checks the bits of what each case made; so an answer may
    /// convert its mode as Rust's types need (`o.mode.map(|m| m as u32)`,
    /// `mode.unwrap_or(0o750) as u32`).
    fn rt_write_problems(&self, slot: &Slot, tokens: &TokenStream) -> Vec<String> {
        let mut problems = Vec::new();
        let (_, bare) = rt_write_calls(tokens.clone(), self.runtime_writes());
        for name in bare.iter().collect::<BTreeSet<_>>() {
            problems.push(format!(
                "파일을 바꾸는 런타임 함수는 이름을 쓴 그 자리에서 바로 불러야 합니다(함수 값으로 담거나 넘길 수 없습니다): {name}"
            ));
        }
        // A write in a closure or a nested function runs as often as it is
        // called, past the count below (PR #70 review): taken only where
        // the frontend recorded the original's write in a function
        // literal (Go `func(..) {..}`, a TypeScript arrow or function
        // expression, a Java lambda or method reference; Python a `lambda`
        // or nested `def` in the source; C has none). The body of a Java
        // `try` is a closure in Rust and no function literal in Java.
        problems.extend(opaque_macro_problems(tokens, self.runtime_writes()));
        let tries = self.ask.skeleton.is_java();
        let in_closures = rt_in_closures(tokens, self.runtime_writes(), tries);
        if !in_closures.is_empty() && !self.function_literal_writes(slot) {
            problems.push(format!(
                "원본 {} 함수의 파일 쓰기는 함수 리터럴(클로저) 안에 있지 않으므로, 클로저나 중첩 함수 안에서 파일을 바꾸는 런타임 함수를 부를 수 없습니다: {}. 자리 함수 본문에서 바로 부르세요{}",
                self.lang(),
                in_closures.into_iter().collect::<Vec<_>>().join(", "),
                if tries {
                    "(try의 본문은 그 자리에 쓴 jvm::attempt(|| ..)의 클로저이면 됩니다. 단, 본문에 jvm::로 쓰지 않은 jvm이 있으면(use crate::jvm; 포함) 알아보지 못하니 빼세요. jvm은 모듈에 이미 들어와 있습니다)"
                } else {
                    ""
                }
            ));
        }
        let lang = self.lang();
        let skeleton = self.ask.skeleton;
        let known: &[WriteCall] = if skeleton.is_go() {
            GO_WRITE_CALLS
        } else if skeleton.is_python() {
            PY_WRITE_CALLS
        } else if skeleton.is_c() {
            return problems;
        } else if skeleton.is_java() {
            JAVA_WRITE_CALLS
        } else {
            TS_WRITE_CALLS
        };
        // Python has no records: no counts.
        if skeleton.is_python() {
            return problems;
        }
        let mut unknown = false;
        for record in &slot.file_modes {
            let Some(mode) = &record.mode else { continue };
            if mode.names.is_empty() && mode.literals.is_empty() && mode.parts.is_empty() {
                unknown = true;
                let message = format!(
                    "원본 {lang} 함수의 {}({}번째 줄)가 권한을 `{}`로 주는데 프런트엔드가 그 권한이 어디서 오는지 알아내지 못했습니다. 권한을 확인할 수 없어 이 응답을 받지 않습니다",
                    record.call,
                    record.line,
                    record.options.as_deref().unwrap_or("")
                );
                if !problems.contains(&message) {
                    problems.push(message);
                }
            }
        }
        if unknown {
            return problems;
        }
        // By family: the originals a runtime function may stand for
        // (TypeScript's writeFileSync with `flag: "a"` is rt_append_file).
        let mut recorded: BTreeMap<String, usize> = BTreeMap::new();
        for record in &slot.file_modes {
            let last = original_name(&record.call);
            if let Some(call) = known.iter().find(|c| c.originals.contains(&last)) {
                *recorded.entry(call.family()).or_default() += 1;
            }
        }
        for (family, most) in path_counts(tokens, known) {
            let calls = recorded.get(&family).copied().unwrap_or(0);
            if most > calls {
                let runtimes: Vec<&str> = known
                    .iter()
                    .filter(|c| c.family() == family)
                    .map(|c| c.runtime)
                    .collect();
                // `new` alone would also count the `new File(..)` beside it.
                let family = if skeleton.is_java() && family == "new" {
                    "new FileOutputStream·FileWriter·PrintWriter"
                } else {
                    &family
                };
                problems.push(format!(
                    "원본 {lang} 함수의 {family} 호출은 {calls}번인데 응답은 한 실행 경로에서 {}를 {most}번 부릅니다. 원본의 호출마다 한 번씩만 부르세요",
                    runtimes.join(", ")
                ));
            }
        }
        problems
    }

    fn check(&self, tokens: TokenStream, writes: Writes) -> Vec<String> {
        let mut problems = BTreeSet::new();
        // Every `use`, also inside a function body or an `impl` block.
        problems.extend(nested_use_problems(&tokens));
        if nested_impl(&tokens, self.skeleton_types) {
            problems.insert(
                "함수 본문, 클로저, 상수와 매크로 인자 안에는 경로로 쓴 타입이나 뼈대의 타입에 대한 impl 블록을 둘 수 없습니다(보조 impl 블록은 모듈 맨 위에 두세요)"
                    .to_string(),
            );
        }
        // PR #70 review: a skeleton type under another name would take an
        // `impl` block no check here sees as the skeleton's.
        if let Some(rename) = skeleton_type_rename(&tokens, self.skeleton_types, &self.local_roots)
        {
            problems.insert(format!(
                "뼈대의 타입을 다른 이름으로 부를 수 없습니다(type 별칭, use .. as): {rename}. 뼈대의 이름 그대로 쓰세요"
            ));
        }
        // The crate check refuses `process` passed bare to a macro before
        // the build, which would stop the whole conversion; refused here,
        // only this item is asked again.
        if process_in_macro(tokens.clone(), false) {
            problems.insert(
                "process라는 이름을 매크로 인자로 쓸 수 없습니다(다른 프로그램 실행 금지 검사). 값을 먼저 변수에 담아 넘기거나 이름을 바꿔 주세요: let v = process(x); println!(\"{}\", v)"
                    .to_string(),
            );
        }
        let tokens_for_writes = tokens.clone();
        let mut flat = Vec::new();
        flatten(tokens, &mut flat);
        for (i, token) in flat.iter().enumerate() {
            let Tok::Ident(word) = token else { continue };
            match word.as_str() {
                "unsafe" => {
                    problems.insert("unsafe를 쓸 수 없습니다".to_string());
                }
                "extern" => {
                    problems.insert("extern을 쓸 수 없습니다".to_string());
                }
                // A macro can build a path out of its arguments
                // (`std::$m::$c`), which no path check here sees.
                "macro_rules" | "macro" => {
                    problems.insert("매크로를 정의할 수 없습니다(macro_rules!, macro)".to_string());
                }
                "todo" | "unimplemented" if matches!(flat.get(i + 1), Some(Tok::Bang)) => {
                    problems.insert(format!(
                        "{word}!로 남긴 본문은 받지 않습니다(함수 전체를 옮겨 주세요)"
                    ));
                }
                "process" if matches!(flat.get(i + 1), Some(Tok::Ident(a)) if a == "as") => {
                    problems.insert(
                        "std::process 모듈을 다른 이름으로 가져올 수 없습니다: process as ..."
                            .to_string(),
                    );
                }
                w if NETWORK_NAMES.contains(&w) => {
                    problems.insert(format!("네트워크를 쓸 수 없습니다: {w}"));
                }
                // The runtime's functions that change files, by name: in a
                // path, a `use`, after a renamed or associated type, as a
                // method or as a value. They are the only way model code
                // changes files (no `std::fs`), and no project name takes
                // them (`names::value`). Only a slot whose original
                // changes files names them, never under another name
                // (`use go::os::rt_mkdir as m`), and no helper does (issue
                // #69: a helper the slot calls hid what it writes).
                w if self.runtime_writes().contains(&w) => match writes {
                    Writes::Allowed => {
                        if matches!(flat.get(i + 1), Some(Tok::Ident(a)) if a == "as") {
                            problems.insert(format!(
                                "파일을 바꾸는 런타임 함수를 다른 이름으로 가져올 수 없습니다: {w} as ..."
                            ));
                        }
                    }
                    Writes::NotInOriginal => {
                        problems.insert(format!(
                            "원본 {} 함수가 파일을 바꾸지 않으므로 파일을 바꾸는 런타임 함수를 쓸 수 없습니다: {w}",
                            self.lang()
                        ));
                    }
                    Writes::Helper => {
                        problems.insert(format!(
                            "보조 함수, 보조 타입과 보조 메서드에서는 파일을 바꾸는 런타임 함수를 쓸 수 없습니다: {w}. 원본 {} 함수가 파일을 바꾸는 그 함수 안에서 바로 부르세요",
                            self.lang()
                        ));
                    }
                },
                // `std::fs::write`, `std::os::unix::fs::symlink`,
                // `s::fs::write` after a renamed `std`, `use std::fs::File`:
                // the module, followed by `::`, in any path or `use`. Where
                // nothing follows it (`use std::fs;`, `{fs as f}`) is
                // [`uses_fs`]. Project items never have this name
                // (`names::value` makes it `fs_`).
                "fs" if matches!(flat.get(i + 1), Some(Tok::PathSep)) => {
                    problems.insert(self.fs_refused());
                }
                _ => {}
            }
            // A path starts at an identifier not preceded by `::`.
            let starts = i == 0 || !matches!(flat[i - 1], Tok::PathSep);
            if !starts {
                continue;
            }
            let mut path = vec![word.clone()];
            let mut j = i + 1;
            while let (Some(Tok::PathSep), Some(Tok::Ident(next))) = (flat.get(j), flat.get(j + 1))
            {
                path.push(next.clone());
                j += 2;
            }
            self.check_path(&path, &mut problems);
        }
        // `use std::{fs}`, `use std::{fs as f}`: the module in a `use`
        // group, where no `::` follows it.
        if uses_fs(&tokens_for_writes) {
            problems.insert(self.fs_refused());
        }
        if self.ask.skeleton.is_python() {
            no_std_process(
                &flat,
                "Python 변환에서는 std::process를 쓸 수 없습니다. sys.exit는 py::sys::exit나 py::sys::exit_message입니다(출력을 먼저 비움)",
                &mut problems,
            );
        }
        if self.ask.skeleton.is_c() {
            no_std_process(
                &flat,
                "C 변환에서는 std::process를 쓸 수 없습니다. exit(n)은 c::exit(n)입니다(stdout과 열린 쓰기 파일을 먼저 씀)",
                &mut problems,
            );
            c_standard_streams(&flat, &tokens_for_writes, &mut problems);
        }
        if self.ask.skeleton.is_go() {
            no_std_process(
                &flat,
                "Go 변환에서는 std::process를 쓸 수 없습니다. os.Exit(n)은 go::os::exit(n)입니다(Go처럼 defer와 bufio.Writer를 비우지 않음)",
                &mut problems,
            );
            go_standard_streams(&flat, &tokens_for_writes, &mut problems);
        }
        if self.ask.skeleton.is_java() {
            no_std_process(
                &flat,
                "Java 변환에서는 std::process를 쓸 수 없습니다. System.exit(n)은 jvm::system::exit(n)입니다",
                &mut problems,
            );
            java_standard_streams(&flat, &tokens_for_writes, &mut problems);
        }
        // `::name` at the start of a path.
        for (i, token) in flat.iter().enumerate() {
            if let (Tok::PathSep, Some(Tok::Ident(name))) = (token, flat.get(i + 1)) {
                let after_ident =
                    i > 0 && matches!(flat[i - 1], Tok::Ident(_) | Tok::Close | Tok::Gt);
                if !after_ident
                    && !ALLOWED_CRATES.contains(&name.as_str())
                    && !["std", "core", "alloc"].contains(&name.as_str())
                {
                    problems.insert(format!(
                        "허용 목록 밖의 크레이트를 쓸 수 없습니다: ::{name}"
                    ));
                }
            }
        }
        problems.into_iter().collect()
    }

    fn check_path(&self, path: &[String], problems: &mut BTreeSet<String>) {
        if path.len() < 2 {
            return;
        }
        let root = path[0].as_str();
        let lowercase = root.starts_with(|c: char| c.is_ascii_lowercase() || c == '_');
        if lowercase
            && !STD_ROOTS.contains(&root)
            && !PRIMITIVES.contains(&root)
            && !ALLOWED_CRATES.contains(&root)
            && !self.local_roots.contains(root)
        {
            problems.insert(format!(
                "허용 목록 밖의 크레이트나 모르는 모듈을 쓸 수 없습니다: {}",
                path.join("::")
            ));
        }
        for pair in path.windows(2) {
            let (a, b) = (pair[0].as_str(), pair[1].as_str());
            if a == "process" && !ALLOWED_PROCESS_ITEMS.contains(&b) {
                problems.insert(format!(
                    "프로세스를 실행하는 std::process 항목은 쓸 수 없습니다: process::{b}"
                ));
            }
            if (a == "std" || a == "core") && b == "net" {
                problems.insert("네트워크(std::net)를 쓸 수 없습니다".to_string());
            }
        }
    }

    /// Whether the original writes in a function literal: Go, TypeScript
    /// and Java as the frontend recorded each call, Python by a `lambda`
    /// or a nested `def` in the source; C has none.
    fn function_literal_writes(&self, slot: &Slot) -> bool {
        if self.ask.skeleton.is_python() {
            python_function_literal(&slot.ts_source)
        } else {
            slot.file_modes.iter().any(|r| r.in_function_literal)
        }
    }

    /// The runtime functions of this language that change files.
    fn runtime_writes(&self) -> &'static [&'static str] {
        if self.ask.skeleton.is_python() {
            RUNTIME_PY_WRITES
        } else if self.ask.skeleton.is_c() {
            RUNTIME_C_WRITES
        } else if self.ask.skeleton.is_go() {
            RUNTIME_GO_WRITES
        } else if self.ask.skeleton.is_java() {
            RUNTIME_JVM_WRITES
        } else {
            RUNTIME_JS_WRITES
        }
    }

    /// Why `std::fs` was refused, with the runtime's way to files.
    fn fs_refused(&self) -> String {
        let runtime = if self.ask.skeleton.is_python() {
            "py::TextIO::open(읽기), py::TextIO::rt_open_write(w, a, x), py::Path(read_text, exists, is_file, is_dir, rt_write_text, rt_mkdir)"
        } else if self.ask.skeleton.is_c() {
            "c::fopen(r, rb), c::rt_fopen_write(w, wb, a, ab), c::fgets, c::fread, c::getc, c::fputs, c::fwrite, c::fprintf, c::fflush, c::fclose"
        } else if self.ask.skeleton.is_go() {
            "go::os::read_file, go::os::open, go::os::rt_write_file, go::os::rt_create, go::os::rt_open_file, go::os::rt_mkdir, go::os::rt_mkdir_all"
        } else if self.ask.skeleton.is_java() {
            "jvm::files(exists, read_string, read_all_lines, new_buffered_reader, rt_write_string, rt_write_lines, rt_new_buffered_writer, rt_create_directories), jvm::FileReader::open, jvm::FileInputStream::open, jvm::FileWriter::rt_open, jvm::FileOutputStream::rt_open, jvm::PrintWriter::rt_open, jvm::File(exists, is_file, rt_create_new_file, rt_mkdir, rt_mkdirs)"
        } else {
            "js::read_file_utf8, js::read_stdin_utf8, js::exists, js::rt_write_file, js::rt_append_file, js::rt_mkdir"
        };
        format!(
            "파일 시스템 모듈(std::fs, std::os::*::fs)은 쓸 수 없습니다. 파일은 런타임으로 읽고 바꿉니다: {runtime}"
        )
    }
}

/// Python, C, Go and Java crates use no `std::process` at all (decision 7:
/// only the runtime exits, after writing out what waits): `std::process`, and
/// the items TypeScript may use (`process::exit`), are refused. Other
/// `process::` items are refused for every language already.
fn no_std_process(flat: &[Tok], message: &str, problems: &mut BTreeSet<String>) {
    for (i, token) in flat.iter().enumerate() {
        if !matches!(token, Tok::Ident(w) if w == "process") {
            continue;
        }
        let under_std = i >= 2
            && matches!(flat[i - 1], Tok::PathSep)
            && matches!(&flat[i - 2], Tok::Ident(w) if w == "std" || w == "core");
        let exit_item = matches!(flat.get(i + 1), Some(Tok::PathSep))
            && matches!(flat.get(i + 2), Some(Tok::Ident(w)) if ALLOWED_PROCESS_ITEMS.contains(&w.as_str()));
        if under_std || exit_item {
            problems.insert(message.to_string());
        }
    }
}

/// The printing macros, which write to the process's stdout and stderr
/// past the C runtime.
const PRINT_MACROS: &[&str] = &["print", "println", "eprint", "eprintln", "dbg"];

/// std::io's standard streams.
const STD_STREAMS: &[&str] = &[
    "stdout",
    "stderr",
    "stdin",
    "Stdout",
    "Stderr",
    "Stdin",
    "StdoutLock",
    "StderrLock",
    "StdinLock",
];

/// C: stdout, stderr and stdin only through the runtime. Its stdout is
/// fully buffered as glibc's is (written out in 4096-byte blocks and at
/// exit) while stderr goes at once, so output written past it, with a
/// printing macro or std::io's streams, lands in another place among the
/// two than the original's; and std::io::stdin would take input the
/// runtime's stdin has buffered. Refused: the macros, any `io::stdout`
/// style path, the names in a `use` of `io` (also in a group), and `io`
/// imported under another name (which would hide the path).
fn c_standard_streams(flat: &[Tok], tokens: &TokenStream, problems: &mut BTreeSet<String>) {
    const MESSAGE: &str = "C 변환에서는 표준 입출력을 런타임으로만 씁니다: printf, puts, putchar는 c::printf, c::puts, c::putchar이고 stdout, stderr, stdin은 c::stdout(), c::stderr(), c::stdin()입니다(println!, print!, eprintln!, eprint!, dbg!, std::io::stdout/stderr/stdin 금지)";
    standard_streams(flat, tokens, MESSAGE, "C", false, problems);
}

/// Go: the same through the Go runtime. Its os.Stdout and os.Stderr are
/// unbuffered as Go's are, while std's stdout keeps a line until its
/// newline, which `go::os::exit` (Go's `os.Exit`, no flushing) would lose;
/// std::io::stdin would take input a `bufio.Scanner` on `go::os::stdin()`
/// has buffered. The runtime's own macros (`go::println!`, `go::printf!`)
/// are not refused: only a printing macro with no path or under `std`
/// or `core`.
fn go_standard_streams(flat: &[Tok], tokens: &TokenStream, problems: &mut BTreeSet<String>) {
    const MESSAGE: &str = "Go 변환에서는 표준 입출력을 런타임으로만 씁니다: fmt.Println, fmt.Printf, fmt.Fprintln은 go::println!, go::printf!, go::fprintln!이고 os.Stdout, os.Stderr, os.Stdin은 go::os::stdout(), go::os::stderr(), go::os::stdin()입니다(std의 println!, print!, eprintln!, eprint!, dbg!, std::io::stdout/stderr/stdin 금지)";
    standard_streams(flat, tokens, MESSAGE, "Go", true, problems);
}

/// Java: the same through the JVM runtime. `System.out.print` goes out at
/// once, while std's stdout keeps a line until its newline: a prompt would
/// wait, and what goes to `System.err` next would come before it. A closed
/// stdout ends `println!` with a panic, where Java only remembers the error;
/// and std::io::stdin would take input a `Scanner` or `BufferedReader` on
/// `jvm::system::input()` has buffered. The runtime has no macro of these
/// names (`jvm::printf!`, `jvm::eprintf!`).
fn java_standard_streams(flat: &[Tok], tokens: &TokenStream, problems: &mut BTreeSet<String>) {
    const MESSAGE: &str = "Java 변환에서는 표준 입출력을 런타임으로만 씁니다: System.out의 println, print, printf는 jvm::system::out_println, jvm::system::out_print, jvm::printf!이고 System.err는 jvm::system::err_println, jvm::system::err_print, jvm::eprintf!, System.in은 jvm::system::input()입니다(std의 println!, print!, eprintln!, eprint!, dbg!, std::io::stdout/stderr/stdin 금지)";
    standard_streams(flat, tokens, MESSAGE, "Java", false, problems);
}

/// The printing macros and std::io's streams, refused with `message`
/// (`c_standard_streams`, `go_standard_streams`, `java_standard_streams`). With `runtime_macros`, a
/// printing macro under a path other than `std` or `core` is the
/// runtime's (`go::println!`). `lang` names the language in the problem
/// about renaming `io`.
fn standard_streams(
    flat: &[Tok],
    tokens: &TokenStream,
    message: &str,
    lang: &str,
    runtime_macros: bool,
    problems: &mut BTreeSet<String>,
) {
    for (i, token) in flat.iter().enumerate() {
        let Tok::Ident(word) = token else { continue };
        // `go::println!`, `crate::go::println!`: the runtime's macro (issue
        // #69: any other module, `s::println!` after `use std as s`, was
        // std's).
        let runtime = runtime_macros
            && i >= 2
            && matches!(flat[i - 1], Tok::PathSep)
            && matches!(&flat[i - 2], Tok::Ident(root) if root == "go");
        if PRINT_MACROS.contains(&word.as_str())
            && matches!(flat.get(i + 1), Some(Tok::Bang))
            && !runtime
        {
            problems.insert(message.to_string());
        }
        if word == "io"
            && matches!(flat.get(i + 1), Some(Tok::PathSep))
            && matches!(flat.get(i + 2), Some(Tok::Ident(s)) if STD_STREAMS.contains(&s.as_str()))
        {
            problems.insert(message.to_string());
        }
    }
    /// Streams imported, `io` renamed, a printing macro imported, a std
    /// root renamed.
    struct Uses(bool, bool, bool, bool);
    impl<'ast> syn::visit::Visit<'ast> for Uses {
        fn visit_item_use(&mut self, u: &'ast syn::ItemUse) {
            /// `parent`: the path segment the tree is under (None at the
            /// root).
            fn walk(tree: &syn::UseTree, parent: Option<&str>, found: &mut Uses) {
                let under_io = parent == Some("io");
                let std_root = |name: &str| ["std", "core", "alloc"].contains(&name);
                match tree {
                    syn::UseTree::Path(p) => {
                        let ident = p.ident.unraw().to_string();
                        walk(&p.tree, Some(&ident), found)
                    }
                    syn::UseTree::Name(n) => {
                        let name = n.ident.unraw().to_string();
                        found.0 |= under_io && STD_STREAMS.contains(&name.as_str());
                        found.2 |= PRINT_MACROS.contains(&name.as_str());
                    }
                    syn::UseTree::Rename(r) => {
                        let name = r.ident.unraw().to_string();
                        found.0 |= under_io && STD_STREAMS.contains(&name.as_str());
                        found.1 |= name == "io" || (under_io && name == "self");
                        found.2 |= PRINT_MACROS.contains(&name.as_str());
                        // `use std as s`, `use std::{self as s}`.
                        found.3 |= (parent.is_none() && std_root(&name))
                            || (name == "self" && parent.is_some_and(std_root));
                    }
                    syn::UseTree::Glob(_) => found.0 |= under_io,
                    syn::UseTree::Group(g) => {
                        for t in &g.items {
                            walk(t, parent, found);
                        }
                    }
                }
            }
            walk(&u.tree, None, self);
        }
    }
    let mut uses = Uses(false, false, false, false);
    if let Ok(item) = syn::parse2::<syn::Item>(tokens.clone()) {
        syn::visit::Visit::visit_item(&mut uses, &item);
    } else if let Ok(item) = syn::parse2::<syn::ImplItem>(tokens.clone()) {
        syn::visit::Visit::visit_impl_item(&mut uses, &item);
    }
    if uses.0 {
        problems.insert(message.to_string());
    }
    if uses.1 {
        problems.insert(
            format!("{lang} 변환에서는 std::io 모듈을 다른 이름으로 가져올 수 없습니다(표준 입출력 검사): io as ..."),
        );
    }
    // Issue #69: `use std::println as say;` hid the macro's name.
    if uses.2 {
        problems.insert(format!(
            "{lang} 변환에서는 출력 매크로({})를 use로 가져올 수 없습니다(표준 입출력 검사)",
            PRINT_MACROS.join(", ")
        ));
    }
    if uses.3 {
        problems.insert(format!(
            "{lang} 변환에서는 std, core, alloc을 다른 이름으로 가져올 수 없습니다(표준 입출력 검사): std as ..."
        ));
    }
}

/// The name of the type an `impl` block is for, past references and
/// parentheses: `Ok(Some(name))` for one name, `Err(())` for a path
/// (`crate::report::Text`, `<T as X>::Y`), `Ok(None)` for a tuple, an
/// array and the like.
fn impl_type_name(ty: &syn::Type) -> Result<Option<String>, ()> {
    let mut base = ty;
    loop {
        base = match base {
            syn::Type::Reference(r) => &r.elem,
            syn::Type::Paren(p) => &p.elem,
            syn::Type::Group(g) => &g.elem,
            _ => break,
        };
    }
    match base {
        syn::Type::Path(p)
            if p.qself.is_none()
                && p.path.leading_colon.is_none()
                && p.path.segments.len() == 1 =>
        {
            Ok(Some(p.path.segments[0].ident.unraw().to_string()))
        }
        syn::Type::Path(_) => Err(()),
        _ => Ok(None),
    }
}

/// Whether an item holds an `impl` block in a body (a function's, a
/// closure's, a constant's block, also in a macro's arguments) for a type
/// named by a path or for a type of the skeleton (`skeleton_types`) the
/// item does not declare itself: such a block applies to the whole crate
/// (`fn f() { impl Drop for crate::report::Text { .. } }`), past the check
/// of the answer's own `impl` blocks (issue #69). A local type's block
/// (`struct W; impl W { .. }`) and one for a tuple are fine.
fn nested_impl(tokens: &TokenStream, skeleton_types: &BTreeSet<String>) -> bool {
    struct Nested {
        in_block: bool,
        /// Types declared in a body.
        local: BTreeSet<String>,
        /// The types of the `impl` blocks in a body (`Err` for a path).
        impls: Vec<Result<Option<String>, ()>>,
    }
    impl<'ast> syn::visit::Visit<'ast> for Nested {
        fn visit_block(&mut self, block: &'ast syn::Block) {
            let was = std::mem::replace(&mut self.in_block, true);
            syn::visit::visit_block(self, block);
            self.in_block = was;
        }
        fn visit_item_impl(&mut self, imp: &'ast syn::ItemImpl) {
            if self.in_block {
                self.impls.push(impl_type_name(&imp.self_ty));
            }
            syn::visit::visit_item_impl(self, imp);
        }
        fn visit_item_struct(&mut self, s: &'ast syn::ItemStruct) {
            if self.in_block {
                self.local.insert(s.ident.unraw().to_string());
            }
            syn::visit::visit_item_struct(self, s);
        }
        fn visit_item_enum(&mut self, e: &'ast syn::ItemEnum) {
            if self.in_block {
                self.local.insert(e.ident.unraw().to_string());
            }
            syn::visit::visit_item_enum(self, e);
        }
        fn visit_item_type(&mut self, t: &'ast syn::ItemType) {
            if self.in_block {
                self.local.insert(t.ident.unraw().to_string());
            }
            syn::visit::visit_item_type(self, t);
        }
        // A macro's arguments are tokens to syn: read them as expressions
        // (`go::println!("{}", { impl .. 1 })`), or as an array
        // (`vec![{ .. }; 2]`).
        fn visit_macro(&mut self, mac: &'ast syn::Macro) {
            use syn::parse::Parser;
            let parse = syn::punctuated::Punctuated::<syn::Expr, syn::Token![,]>::parse_terminated;
            let was = std::mem::replace(&mut self.in_block, true);
            if let Ok(args) = parse.parse2(mac.tokens.clone()) {
                for arg in &args {
                    syn::visit::Visit::visit_expr(self, arg);
                }
            } else {
                let tokens = &mac.tokens;
                if let Ok(array) = syn::parse2::<syn::Expr>(quote::quote!([#tokens])) {
                    syn::visit::Visit::visit_expr(self, &array);
                }
            }
            self.in_block = was;
        }
    }
    let mut nested = Nested {
        in_block: false,
        local: BTreeSet::new(),
        impls: Vec::new(),
    };
    if let Ok(item) = syn::parse2::<syn::Item>(tokens.clone()) {
        syn::visit::Visit::visit_item(&mut nested, &item);
    } else if let Ok(item) = syn::parse2::<syn::ImplItem>(tokens.clone()) {
        syn::visit::Visit::visit_impl_item(&mut nested, &item);
    }
    nested.impls.iter().any(|ty| match ty {
        Err(()) => true,
        Ok(Some(name)) => skeleton_types.contains(name) && !nested.local.contains(name),
        Ok(None) => false,
    })
}

/// Whether a `use` (also in a body or an `impl` block) names a module
/// `fs` where no `::` follows it (`use std::fs;`, `use std::{fs}`,
/// `{fs as f}`); `use std::fs::File` is a path the token check sees.
fn uses_fs(tokens: &TokenStream) -> bool {
    struct Uses(bool);
    impl<'ast> syn::visit::Visit<'ast> for Uses {
        fn visit_use_name(&mut self, n: &'ast syn::UseName) {
            self.0 |= n.ident.unraw() == "fs";
        }
        fn visit_use_rename(&mut self, r: &'ast syn::UseRename) {
            self.0 |= r.ident.unraw() == "fs";
        }
    }
    let mut uses = Uses(false);
    if let Ok(item) = syn::parse2::<syn::Item>(tokens.clone()) {
        syn::visit::Visit::visit_item(&mut uses, &item);
    } else if let Ok(item) = syn::parse2::<syn::ImplItem>(tokens.clone()) {
        syn::visit::Visit::visit_impl_item(&mut uses, &item);
    }
    uses.0
}

/// Problems of every `use` in an item: the item itself when it is one, and
/// the ones inside function bodies and `impl` blocks, which no top-level
/// check sees (`fn f() { use std::process::{self as P}; P::Command... }`).
fn nested_use_problems(tokens: &TokenStream) -> Vec<String> {
    struct Uses(Vec<String>);
    impl<'ast> syn::visit::Visit<'ast> for Uses {
        fn visit_item_use(&mut self, u: &'ast syn::ItemUse) {
            use_problems(&u.tree, &mut Vec::new(), &mut self.0);
        }
    }
    let mut uses = Uses(Vec::new());
    if let Ok(item) = syn::parse2::<syn::Item>(tokens.clone()) {
        syn::visit::Visit::visit_item(&mut uses, &item);
    } else if let Ok(item) = syn::parse2::<syn::ImplItem>(tokens.clone()) {
        syn::visit::Visit::visit_impl_item(&mut uses, &item);
    }
    uses.0
}

/// Whether `process` is passed bare to a macro somewhere in `tokens`, by
/// the crate check's own rules ([`crate_check::opens_macro`],
/// [`crate_check::bare_process`]).
fn process_in_macro(tokens: TokenStream, in_macro: bool) -> bool {
    let tokens: Vec<TokenTree> = tokens.into_iter().collect();
    tokens.iter().enumerate().any(|(i, token)| match token {
        TokenTree::Group(group) => process_in_macro(
            group.stream(),
            in_macro || crate_check::opens_macro(&tokens, i),
        ),
        TokenTree::Ident(ident) => {
            let text = ident.to_string();
            in_macro
                && text.strip_prefix("r#").unwrap_or(&text) == "process"
                && crate_check::bare_process(&tokens, i)
        }
        _ => false,
    })
}

/// `use std::process::*` and `use std::process::{Command}` style imports.
/// Names are read without `r#` (`std::r#process` is `std::process`), as the
/// crate check reads them.
fn use_problems(tree: &syn::UseTree, prefix: &mut Vec<String>, problems: &mut Vec<String>) {
    let plain = |ident: &syn::Ident| ident.unraw().to_string();
    match tree {
        syn::UseTree::Path(p) => {
            prefix.push(plain(&p.ident));
            use_problems(&p.tree, prefix, problems);
            prefix.pop();
        }
        syn::UseTree::Name(n) => {
            // `process::{self}` keeps the module's name; every later
            // `process::Item` path is checked on its own.
            let name = plain(&n.ident);
            if prefix.last().is_some_and(|l| l == "process")
                && name != "self"
                && !ALLOWED_PROCESS_ITEMS.contains(&name.as_str())
            {
                problems.push(format!(
                    "프로세스를 실행하는 std::process 항목은 쓸 수 없습니다: {name}"
                ));
            }
        }
        syn::UseTree::Rename(r) if plain(&r.ident) == "self" => {
            if prefix.last().is_some_and(|l| l == "process") {
                problems.push(format!(
                    "std::process 모듈을 다른 이름으로 가져올 수 없습니다: process::{{self as {}}}",
                    r.rename
                ));
            }
        }
        syn::UseTree::Rename(r) => {
            let name = plain(&r.ident);
            if prefix.last().is_some_and(|l| l == "process")
                && !ALLOWED_PROCESS_ITEMS.contains(&name.as_str())
            {
                problems.push(format!(
                    "프로세스를 실행하는 std::process 항목은 쓸 수 없습니다: {name}"
                ));
            }
        }
        syn::UseTree::Glob(_) => {
            if prefix.last().is_some_and(|l| l == "process" || l == "net") {
                problems.push(format!("{}::*는 쓸 수 없습니다", prefix.join("::")));
            }
        }
        syn::UseTree::Group(g) => {
            for t in &g.items {
                use_problems(t, prefix, problems);
            }
        }
    }
}

fn item_kind(item: &syn::Item) -> &'static str {
    match item {
        syn::Item::Mod(_) => "mod",
        syn::Item::Macro(_) => "매크로 정의나 호출",
        syn::Item::ExternCrate(_) => "extern crate",
        syn::Item::ForeignMod(_) => "extern 블록",
        syn::Item::Union(_) => "union",
        syn::Item::Static(_) => "static mut",
        syn::Item::TraitAlias(_) => "trait alias",
        _ => "알 수 없는 항목",
    }
}

/// `fn` written without `pub` gets it, so other modules can call it.
fn make_pub(text: &str, sig: &syn::Signature) -> String {
    let _ = sig;
    // The signature starts after attributes; find the `fn` keyword that
    // begins it (the first one outside attributes and comments).
    let mut out = String::new();
    let mut done = false;
    for line in text.split_inclusive('\n') {
        if !done {
            let trimmed = line.trim_start();
            if !(trimmed.starts_with("#[") || trimmed.starts_with("//")) {
                let indent = &line[..line.len() - trimmed.len()];
                if let Some(rest) = trimmed.strip_prefix("fn ") {
                    out.push_str(indent);
                    out.push_str("pub fn ");
                    out.push_str(rest);
                    done = true;
                    continue;
                }
                for q in ["const fn ", "async fn "] {
                    if trimmed.starts_with(q) {
                        out.push_str(indent);
                        out.push_str("pub ");
                        out.push_str(trimmed);
                        done = true;
                        break;
                    }
                }
                if done {
                    continue;
                }
            }
        }
        out.push_str(line);
    }
    if done { out } else { format!("pub {text}") }
}

/// Compares an answer's signature with the rules' one token by token,
/// visibility aside and with every path cut to its last segment
/// (`crate::cli::SortKey` and an imported `SortKey`, `regex::Regex` and
/// `Regex` are the same type). Differences that do not change the
/// signature are taken out first: `mut` on a parameter binding or a `self`
/// taken by value, a trailing comma after the last parameter, and `Self`
/// for the type that owns the method (`owner`). Returns the answer's
/// signature when they differ.
pub fn same_signature(rule: &str, got: &syn::Signature, owner: Option<&str>) -> Result<(), String> {
    let normal = |sig: &syn::Signature| {
        let mut sig = sig.clone();
        let inputs = std::mem::take(&mut sig.inputs);
        for mut arg in inputs {
            match &mut arg {
                syn::FnArg::Typed(typed) => {
                    if let syn::Pat::Ident(ident) = &mut *typed.pat {
                        ident.mutability = None;
                    }
                }
                syn::FnArg::Receiver(receiver) => {
                    if receiver.reference.is_none() {
                        receiver.mutability = None;
                    }
                }
            }
            // `push` puts commas between parameters only.
            sig.inputs.push(arg);
        }
        let mut out = Vec::new();
        last_segments(sig.to_token_stream(), &mut out);
        if let Some(owner) = owner {
            for token in &mut out {
                if token == "Self" {
                    *token = owner.to_string();
                }
            }
        }
        out.join(" ")
    };
    let parsed: Result<syn::ItemFn, _> = syn::parse_str(&format!("{rule} {{}}"));
    match parsed {
        Ok(rule_fn) if normal(&rule_fn.sig) == normal(got) => Ok(()),
        _ => Err(crate::skeleton::squash(&got.to_token_stream().to_string())),
    }
}

/// Token texts with path prefixes (`a::b::`) and leading `::` left out.
fn last_segments(tokens: TokenStream, out: &mut Vec<String>) {
    let trees: Vec<TokenTree> = tokens.into_iter().collect();
    let is_sep = |i: usize| {
        matches!((trees.get(i), trees.get(i + 1)),
            (Some(TokenTree::Punct(a)), Some(TokenTree::Punct(b)))
                if a.as_char() == ':' && a.spacing() == Spacing::Joint && b.as_char() == ':')
    };
    let mut i = 0;
    while i < trees.len() {
        if is_sep(i) {
            i += 2;
            continue;
        }
        match &trees[i] {
            TokenTree::Ident(_) if is_sep(i + 1) => {
                i += 1;
                continue;
            }
            TokenTree::Group(group) => {
                let (open, close) = match group.delimiter() {
                    Delimiter::Parenthesis => ("(", ")"),
                    Delimiter::Bracket => ("[", "]"),
                    Delimiter::Brace => ("{", "}"),
                    Delimiter::None => ("", ""),
                };
                out.push(open.to_string());
                last_segments(group.stream(), out);
                out.push(close.to_string());
            }
            other => out.push(other.to_string()),
        }
        i += 1;
    }
}

/// Tokens as a flat list, enough to follow paths.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Tok {
    Ident(String),
    /// `::`
    PathSep,
    /// The end of a bracketed group.
    Close,
    /// `>` (closing generic arguments, as in `Vec::<u8>::new`).
    Gt,
    /// `!` (a macro call after an identifier).
    Bang,
    Other,
}

/// What the answer check says when a slot whose Python code needs the
/// runtime's `$` calls neither helper (issue #57).
const REGEX_HELPER_PROBLEM: &str = "the Python code calls re.search or re.match with a pattern whose `$` is not MULTILINE: write that `$` as `\\z` and make the call through py::re::search(&re, text) or py::re::match_(&re, text), which like Python also match before one final newline";

/// Whether the answer calls `py::re::search` or `py::re::match_` (by a
/// path that ends `re::search` / `re::match_`, at any depth).
fn calls_regex_helper(tokens: &TokenStream) -> bool {
    let flat: Vec<TokenTree> = tokens.clone().into_iter().collect();
    flat.iter().enumerate().any(|(i, t)| match t {
        TokenTree::Group(g) => calls_regex_helper(&g.stream()),
        TokenTree::Ident(id) if id == "re" => matches!(
            (flat.get(i + 1), flat.get(i + 2), flat.get(i + 3)),
            (Some(TokenTree::Punct(a)), Some(TokenTree::Punct(b)), Some(TokenTree::Ident(f)))
                if a.as_char() == ':' && b.as_char() == ':' && (f == "search" || f == "match_")
        ),
        _ => false,
    })
}

/// Where the runtime's functions that change files may be named (issue
/// #69).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Writes {
    /// A slot whose original changes files, or a `use` of a module with
    /// one.
    Allowed,
    /// A slot whose original changes no file, or a `use` of a module
    /// without one.
    NotInOriginal,
    /// A helper function, type or method.
    Helper,
}

/// A runtime function that changes files and the original's calls it
/// stands for (the last part of the frontend's record, `MkdirAll` of
/// `os.MkdirAll`).
struct WriteCall {
    runtime: &'static str,
    /// The original's calls it may stand for, by the last part of the
    /// frontend's record; the runtime functions of the same originals
    /// are one family, counted together.
    originals: &'static [&'static str],
}

impl WriteCall {
    fn family(&self) -> String {
        self.originals.join(", ")
    }
}

/// Per family of runtime file functions ([`WriteCall::family`]), the most
/// calls one run through an item makes: the branches of an `if` and the
/// arms of a `match` count as the largest of them (`if append {
/// rt_append_file(..) } else { rt_write_file(..) }` is one call, as the
/// original's `writeFileSync(p, d, append ? .. : ..)` is), all else adds
/// up, and a loop's body counts once, as the frontend records the call in
/// it once. A macro's arguments are read as expressions, or else every
/// call in its tokens counts.
fn path_counts(tokens: &TokenStream, known: &[WriteCall]) -> BTreeMap<String, usize> {
    struct Counter<'k> {
        known: &'k [WriteCall],
        counts: BTreeMap<String, usize>,
    }
    impl<'k> Counter<'k> {
        fn name(&mut self, name: &str) {
            if let Some(call) = self.known.iter().find(|c| c.runtime == name) {
                *self.counts.entry(call.family()).or_default() += 1;
            }
        }
        /// The counts of one branch, apart.
        fn branch(&self, visit: impl FnOnce(&mut Counter<'k>)) -> BTreeMap<String, usize> {
            let mut apart = Counter {
                known: self.known,
                counts: BTreeMap::new(),
            };
            visit(&mut apart);
            apart.counts
        }
        /// Adds the largest of `branches`, family by family.
        fn add_most(&mut self, branches: Vec<BTreeMap<String, usize>>) {
            let mut most: BTreeMap<String, usize> = BTreeMap::new();
            for counts in branches {
                for (family, n) in counts {
                    let at = most.entry(family).or_default();
                    *at = (*at).max(n);
                }
            }
            for (family, n) in most {
                *self.counts.entry(family).or_default() += n;
            }
        }
    }
    impl<'ast> syn::visit::Visit<'ast> for Counter<'_> {
        fn visit_expr_call(&mut self, call: &'ast syn::ExprCall) {
            if let syn::Expr::Path(p) = &*call.func
                && let Some(last) = p.path.segments.last()
            {
                self.name(&last.ident.unraw().to_string());
            }
            syn::visit::visit_expr_call(self, call);
        }
        fn visit_expr_method_call(&mut self, call: &'ast syn::ExprMethodCall) {
            self.name(&call.method.unraw().to_string());
            syn::visit::visit_expr_method_call(self, call);
        }
        fn visit_expr_if(&mut self, e: &'ast syn::ExprIf) {
            self.visit_expr(&e.cond);
            let then = self.branch(|c| c.visit_block(&e.then_branch));
            let other = match &e.else_branch {
                Some((_, other)) => self.branch(|c| c.visit_expr(other)),
                None => BTreeMap::new(),
            };
            self.add_most(vec![then, other]);
        }
        fn visit_expr_match(&mut self, e: &'ast syn::ExprMatch) {
            self.visit_expr(&e.expr);
            let arms = e
                .arms
                .iter()
                .map(|arm| self.branch(|c| c.visit_arm(arm)))
                .collect();
            self.add_most(arms);
        }
        fn visit_macro(&mut self, mac: &'ast syn::Macro) {
            let parse = syn::punctuated::Punctuated::<syn::Expr, syn::Token![,]>::parse_terminated;
            match parse.parse2(mac.tokens.clone()) {
                Ok(args) => {
                    for arg in &args {
                        self.visit_expr(arg);
                    }
                }
                Err(_) => {
                    let writes: Vec<&str> = self.known.iter().map(|c| c.runtime).collect();
                    for call in rt_write_calls(mac.tokens.clone(), &writes).0 {
                        self.name(&call);
                    }
                }
            }
        }
    }
    let mut counter = Counter {
        known,
        counts: BTreeMap::new(),
    };
    if let Ok(item) = syn::parse2::<syn::Item>(tokens.clone()) {
        syn::visit::Visit::visit_item(&mut counter, &item);
    } else if let Ok(item) = syn::parse2::<syn::ImplItem>(tokens.clone()) {
        syn::visit::Visit::visit_impl_item(&mut counter, &item);
    }
    counter.counts
}

const TS_WRITE_CALLS: &[WriteCall] = &[
    WriteCall {
        runtime: "rt_write_file",
        originals: &["writeFileSync", "appendFileSync"],
    },
    WriteCall {
        runtime: "rt_append_file",
        originals: &["writeFileSync", "appendFileSync"],
    },
    WriteCall {
        runtime: "rt_mkdir",
        originals: &["mkdirSync"],
    },
];

const GO_WRITE_CALLS: &[WriteCall] = &[
    WriteCall {
        runtime: "rt_write_file",
        originals: &["WriteFile"],
    },
    WriteCall {
        runtime: "rt_open_file",
        originals: &["OpenFile"],
    },
    WriteCall {
        runtime: "rt_mkdir",
        originals: &["Mkdir"],
    },
    WriteCall {
        runtime: "rt_mkdir_all",
        originals: &["MkdirAll"],
    },
    WriteCall {
        runtime: "rt_create",
        originals: &["Create"],
    },
];

/// Java: one runtime call for one call of the original, by the member's
/// name. `new FileWriter(..)`, `new FileOutputStream(..)` and `new
/// PrintWriter(..)` are all `new` in the records and `rt_open` or
/// `rt_open_with` here, so they are one family; `Files.write` is two
/// functions, by its argument.
const JAVA_WRITE_CALLS: &[WriteCall] = &[
    WriteCall {
        runtime: "rt_open",
        originals: &["new"],
    },
    WriteCall {
        runtime: "rt_open_with",
        originals: &["new"],
    },
    WriteCall {
        runtime: "rt_create_new_file",
        originals: &["createNewFile"],
    },
    WriteCall {
        runtime: "rt_mkdir",
        originals: &["mkdir"],
    },
    WriteCall {
        runtime: "rt_mkdirs",
        originals: &["mkdirs"],
    },
    WriteCall {
        runtime: "rt_write",
        originals: &["write"],
    },
    WriteCall {
        runtime: "rt_write_lines",
        originals: &["write"],
    },
    WriteCall {
        runtime: "rt_write_string",
        originals: &["writeString"],
    },
    WriteCall {
        runtime: "rt_new_buffered_writer",
        originals: &["newBufferedWriter"],
    },
    WriteCall {
        runtime: "rt_create_file",
        originals: &["createFile"],
    },
    WriteCall {
        runtime: "rt_create_directory",
        originals: &["createDirectory"],
    },
    WriteCall {
        runtime: "rt_create_directories",
        originals: &["createDirectories"],
    },
];

/// The name of the function a record's call is of: `MkdirAll` of
/// `os.MkdirAll`, and of Java's member with its parameter types
/// (`java.nio.file.Files.write(Path,byte[],OpenOption[])`) `write`.
fn original_name(call: &str) -> &str {
    let name = call.split('(').next().unwrap_or(call);
    name.rsplit('.').next().unwrap_or(name)
}

/// Python: `Path.rt_mkdir(parents, exist_ok, mode)` (no records, so
/// neither `originals` nor counts are compared).
const PY_WRITE_CALLS: &[WriteCall] = &[WriteCall {
    runtime: "rt_mkdir",
    originals: &["mkdir"],
}];

/// The runtime functions in `writes` an item calls, one name per call,
/// and those it names without calling them (`let w =
/// go::os::rt_mkdir;`). `use` declarations are left out (`check` refuses
/// a renaming one).
fn rt_write_calls(tokens: TokenStream, writes: &[&str]) -> (Vec<String>, Vec<String>) {
    fn walk(tokens: TokenStream, writes: &[&str], calls: &mut Vec<String>, bare: &mut Vec<String>) {
        let trees: Vec<TokenTree> = tokens.into_iter().collect();
        let mut i = 0;
        while i < trees.len() {
            match &trees[i] {
                TokenTree::Ident(word) if word == "use" => {
                    while i < trees.len()
                        && !matches!(&trees[i], TokenTree::Punct(p) if p.as_char() == ';')
                    {
                        i += 1;
                    }
                }
                TokenTree::Ident(word) => {
                    let text = word.to_string();
                    let name = text.strip_prefix("r#").unwrap_or(&text);
                    let called = matches!(
                        trees.get(i + 1),
                        Some(TokenTree::Group(args)) if args.delimiter() == Delimiter::Parenthesis
                    );
                    if writes.contains(&name) {
                        if called {
                            calls.push(name.to_string());
                        } else {
                            bare.push(name.to_string());
                        }
                    }
                }
                TokenTree::Group(group) => walk(group.stream(), writes, calls, bare),
                _ => {}
            }
            i += 1;
        }
    }
    let (mut calls, mut bare) = (Vec::new(), Vec::new());
    walk(tokens, writes, &mut calls, &mut bare);
    (calls, bare)
}

/// The runtime write functions an item calls in a closure, a nested
/// function or a nested `impl` (the item's own body is not one). A
/// macro's arguments are read as expressions; tokens that are none count
/// when they hold `|`, `fn` or `move`.
///
/// `tries`: the closure given to `jvm::attempt(|| ..)`, the body of a Java
/// `try`, is not one either: the runtime calls it once, where it stands.
fn rt_in_closures(tokens: &TokenStream, writes: &[&str], tries: bool) -> BTreeSet<String> {
    /// The body of the `try` this call is.
    fn try_body(call: &syn::ExprCall) -> Option<&syn::Expr> {
        let syn::Expr::Path(p) = &*call.func else {
            return None;
        };
        let mut names = p.path.segments.iter().rev().map(|s| &s.ident);
        if names.next()? != "attempt" || names.next()? != "jvm" || call.args.len() != 1 {
            return None;
        }
        match call.args.first()? {
            syn::Expr::Closure(c) => Some(&c.body),
            _ => None,
        }
    }
    struct Finder<'w> {
        writes: &'w [&'w str],
        tries: bool,
        depth: usize,
        found: BTreeSet<String>,
    }
    impl Finder<'_> {
        fn name(&mut self, name: &str) {
            if self.depth > 0 && self.writes.contains(&name) {
                self.found.insert(name.to_string());
            }
        }
    }
    impl<'ast> syn::visit::Visit<'ast> for Finder<'_> {
        fn visit_expr_closure(&mut self, c: &'ast syn::ExprClosure) {
            self.depth += 1;
            syn::visit::visit_expr_closure(self, c);
            self.depth -= 1;
        }
        fn visit_item_fn(&mut self, f: &'ast syn::ItemFn) {
            self.depth += 1;
            syn::visit::visit_item_fn(self, f);
            self.depth -= 1;
        }
        fn visit_impl_item_fn(&mut self, f: &'ast syn::ImplItemFn) {
            self.depth += 1;
            syn::visit::visit_impl_item_fn(self, f);
            self.depth -= 1;
        }
        // A trait's default method, in a trait declared in the body (issue
        // #71: one more way to run a write as often as it is called).
        fn visit_trait_item_fn(&mut self, f: &'ast syn::TraitItemFn) {
            self.depth += 1;
            syn::visit::visit_trait_item_fn(self, f);
            self.depth -= 1;
        }
        fn visit_expr_call(&mut self, call: &'ast syn::ExprCall) {
            if self.tries
                && let Some(body) = try_body(call)
            {
                self.visit_expr(body);
                return;
            }
            if let syn::Expr::Path(p) = &*call.func
                && let Some(last) = p.path.segments.last()
            {
                self.name(&last.ident.unraw().to_string());
            }
            syn::visit::visit_expr_call(self, call);
        }
        fn visit_expr_method_call(&mut self, call: &'ast syn::ExprMethodCall) {
            self.name(&call.method.unraw().to_string());
            syn::visit::visit_expr_method_call(self, call);
        }
        fn visit_macro(&mut self, mac: &'ast syn::Macro) {
            let parse = syn::punctuated::Punctuated::<syn::Expr, syn::Token![,]>::parse_terminated;
            match parse.parse2(mac.tokens.clone()) {
                Ok(args) => {
                    for arg in &args {
                        syn::visit::Visit::visit_expr(self, arg);
                    }
                }
                Err(_) => {
                    let mut flat = Vec::new();
                    flatten(mac.tokens.clone(), &mut flat);
                    let closure_like = mac
                        .tokens
                        .clone()
                        .into_iter()
                        .any(|t| matches!(&t, TokenTree::Punct(p) if p.as_char() == '|'))
                        || flat
                            .iter()
                            .any(|t| matches!(t, Tok::Ident(w) if w == "fn" || w == "move"));
                    if self.depth > 0 || closure_like {
                        for call in rt_write_calls(mac.tokens.clone(), self.writes).0 {
                            self.found.insert(call);
                        }
                    }
                }
            }
        }
    }
    // The module's own import makes `jvm` the runtime (`jvm_rules`), unless
    // the item gives the name to something else: then it stands somewhere
    // without `::` after it.
    let mut flat = Vec::new();
    flatten(tokens.clone(), &mut flat);
    let runtime = flat.iter().enumerate().all(|(i, t)| {
        !matches!(t, Tok::Ident(w) if w == "jvm") || matches!(flat.get(i + 1), Some(Tok::PathSep))
    });
    let mut finder = Finder {
        writes,
        tries: tries && runtime,
        depth: 0,
        found: BTreeSet::new(),
    };
    if let Ok(item) = syn::parse2::<syn::Item>(tokens.clone()) {
        match &item {
            syn::Item::Fn(f) => syn::visit::Visit::visit_block(&mut finder, &f.block),
            other => syn::visit::Visit::visit_item(&mut finder, other),
        }
    } else if let Ok(item) = syn::parse2::<syn::ImplItem>(tokens.clone()) {
        match &item {
            syn::ImplItem::Fn(f) => syn::visit::Visit::visit_block(&mut finder, &f.block),
            other => syn::visit::Visit::visit_impl_item(&mut finder, other),
        }
    }
    finder.found
}

/// Issue #71: the arguments of a macro that are not read as expressions
/// (`vec![x; n]`, a custom syntax) in a slot that writes files: a write
/// there is not counted per run (`vec![rt_..(..); 3]` writes three
/// times), and a `let` there is not seen by the other checks. One problem
/// per macro, by its name.
fn opaque_macro_problems(tokens: &TokenStream, writes: &[&str]) -> Vec<String> {
    struct Finder<'w> {
        writes: &'w [&'w str],
        problems: Vec<String>,
    }
    impl<'ast> syn::visit::Visit<'ast> for Finder<'_> {
        fn visit_macro(&mut self, mac: &'ast syn::Macro) {
            let parse = syn::punctuated::Punctuated::<syn::Expr, syn::Token![,]>::parse_terminated;
            if let Ok(args) = parse.parse2(mac.tokens.clone()) {
                for arg in &args {
                    syn::visit::Visit::visit_expr(self, arg);
                }
                return;
            }
            let name = mac
                .path
                .segments
                .last()
                .map_or(String::new(), |s| s.ident.unraw().to_string());
            let mut calls = rt_write_calls(mac.tokens.clone(), self.writes).0;
            calls.sort();
            calls.dedup();
            if !calls.is_empty() {
                self.problems.push(format!(
                    "식으로 읽히지 않는 매크로 인자(`{name}!`) 안에서는 파일을 바꾸는 런타임 함수를 부를 수 없습니다(몇 번 부르는지 셀 수 없습니다): {}. 매크로 밖에서 부르세요",
                    calls.join(", ")
                ));
            }
            let mut flat = Vec::new();
            flatten(mac.tokens.clone(), &mut flat);
            if flat
                .iter()
                .any(|t| matches!(t, Tok::Ident(w) if w == "let"))
            {
                self.problems.push(format!(
                    "파일을 바꾸는 함수에서는 식으로 읽히지 않는 매크로 인자(`{name}!`) 안에 let을 둘 수 없습니다. 값을 매크로 밖에서 묶어 넘기세요"
                ));
            }
        }
    }
    let mut finder = Finder {
        writes,
        problems: Vec::new(),
    };
    if let Ok(item) = syn::parse2::<syn::Item>(tokens.clone()) {
        syn::visit::Visit::visit_item(&mut finder, &item);
    } else if let Ok(item) = syn::parse2::<syn::ImplItem>(tokens.clone()) {
        syn::visit::Visit::visit_impl_item(&mut finder, &item);
    }
    finder.problems
}

/// Python: the source has a function literal, a `lambda` or a nested
/// `def`.
fn python_function_literal(source: &str) -> bool {
    let defs = source
        .lines()
        .filter(|line| {
            let line = line.trim_start();
            line.starts_with("def ") || line.starts_with("async def ")
        })
        .count();
    defs > 1
        || source
            .split(|ch: char| !(ch.is_alphanumeric() || ch == '_'))
            .any(|w| w == "lambda")
}

/// A `type` alias or a `use .. as` that names a skeleton type under
/// another name (`type Tx = crate::report::Text`, `use
/// crate::report::Text as Tx`): what it is, for the problem. Paths must
/// start at the crate (`crate`, `super`, `self` or a module) for a `use`;
/// an alias of one name is the module's own type.
fn skeleton_type_rename(
    tokens: &TokenStream,
    types: &BTreeSet<String>,
    modules: &BTreeSet<String>,
) -> Option<String> {
    struct Renames<'a> {
        types: &'a BTreeSet<String>,
        modules: &'a BTreeSet<String>,
        found: Option<String>,
    }
    impl Renames<'_> {
        fn rooted(&self, first: &str) -> bool {
            matches!(first, "crate" | "super" | "self") || self.modules.contains(first)
        }
    }
    impl<'ast> syn::visit::Visit<'ast> for Renames<'_> {
        fn visit_item_use(&mut self, u: &'ast syn::ItemUse) {
            fn walk(tree: &syn::UseTree, prefix: &mut Vec<String>, r: &mut Renames<'_>) {
                match tree {
                    syn::UseTree::Path(p) => {
                        prefix.push(p.ident.unraw().to_string());
                        walk(&p.tree, prefix, r);
                        prefix.pop();
                    }
                    syn::UseTree::Rename(n) => {
                        let name = n.ident.unraw().to_string();
                        if r.types.contains(&name)
                            && n.rename != n.ident
                            && prefix.first().is_some_and(|f| r.rooted(f))
                        {
                            r.found =
                                Some(format!("use {}::{name} as {}", prefix.join("::"), n.rename));
                        }
                    }
                    syn::UseTree::Group(g) => {
                        for t in &g.items {
                            walk(t, prefix, r);
                        }
                    }
                    syn::UseTree::Name(_) | syn::UseTree::Glob(_) => {}
                }
            }
            walk(&u.tree, &mut Vec::new(), self);
        }
        fn visit_item_type(&mut self, t: &'ast syn::ItemType) {
            let mut base = &*t.ty;
            while let syn::Type::Reference(syn::TypeReference { elem, .. })
            | syn::Type::Paren(syn::TypeParen { elem, .. })
            | syn::Type::Group(syn::TypeGroup { elem, .. }) = base
            {
                base = elem;
            }
            if let syn::Type::Path(p) = base
                && p.qself.is_none()
                && let Some(last) = p.path.segments.last()
            {
                let name = last.ident.unraw().to_string();
                let first = p.path.segments[0].ident.unraw().to_string();
                if self.types.contains(&name)
                    && t.ident != name
                    && (p.path.segments.len() == 1 || self.rooted(&first))
                {
                    self.found = Some(format!("type {} = {}", t.ident, p.to_token_stream()));
                }
            }
            syn::visit::visit_item_type(self, t);
        }
    }
    let mut renames = Renames {
        types,
        modules,
        found: None,
    };
    if let Ok(item) = syn::parse2::<syn::Item>(tokens.clone()) {
        syn::visit::Visit::visit_item(&mut renames, &item);
    } else if let Ok(item) = syn::parse2::<syn::ImplItem>(tokens.clone()) {
        syn::visit::Visit::visit_impl_item(&mut renames, &item);
    }
    renames.found
}

fn flatten(tokens: TokenStream, out: &mut Vec<Tok>) {
    let mut iter = tokens.into_iter().peekable();
    while let Some(tree) = iter.next() {
        match tree {
            // `r#process` is `process` (the crate check reads it so too).
            TokenTree::Ident(ident) => {
                let text = ident.to_string();
                let name = text.strip_prefix("r#").unwrap_or(&text);
                out.push(Tok::Ident(name.to_string()));
            }
            TokenTree::Punct(p) if p.as_char() == ':' && p.spacing() == Spacing::Joint => {
                if let Some(TokenTree::Punct(next)) = iter.peek()
                    && next.as_char() == ':'
                {
                    iter.next();
                    out.push(Tok::PathSep);
                } else {
                    out.push(Tok::Other);
                }
            }
            TokenTree::Punct(p) if p.as_char() == '>' => out.push(Tok::Gt),
            TokenTree::Punct(p) if p.as_char() == '!' => out.push(Tok::Bang),
            TokenTree::Punct(_) | TokenTree::Literal(_) => out.push(Tok::Other),
            TokenTree::Group(group) => {
                if group.delimiter() != Delimiter::None {
                    out.push(Tok::Other);
                }
                flatten(group.stream(), out);
                out.push(Tok::Close);
            }
        }
    }
}

#[cfg(test)]
mod tests;
