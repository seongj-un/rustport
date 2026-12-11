//! Reading the model's answer: Rust code blocks, parsed with `syn`, each
//! function matched to its slot and checked before it goes into the crate.
//!
//! An answer is refused function by function (`docs/convert.md`):
//! - a signature the rules wrote must come back unchanged (receiver,
//!   parameter names and types, return type);
//! - no `unsafe` or `extern`, no crate outside the allowed list, no process
//!   started (`std::process` beyond exiting; a Python crate no
//!   `std::process` at all, the runtime exits), no network, and no file
//!   written unless the original (TypeScript or Python) function writes
//!   files;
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
    Filled, RUNTIME_C_WRITES, RUNTIME_GO_WRITES, RUNTIME_JS_WRITES, RUNTIME_PY_WRITES, Skeleton,
    Slot, SlotKind,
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
        // The answer's own functions and constants (an item the skeleton
        // has is dropped for the skeleton's): a permission argument may
        // not be one, or is checked through its value (PR #70 review).
        let mut helper_fns = BTreeSet::new();
        let mut helper_consts: BTreeMap<String, Vec<syn::Expr>> = BTreeMap::new();
        for item in &file.items {
            let (name, value) = match item {
                syn::Item::Fn(f) if !table.free.contains_key(f.sig.ident.to_string().as_str()) => {
                    (f.sig.ident.unraw().to_string(), None)
                }
                syn::Item::Const(c) => (c.ident.unraw().to_string(), Some(&*c.expr)),
                syn::Item::Static(s) => (s.ident.unraw().to_string(), Some(&*s.expr)),
                _ => continue,
            };
            if in_scope_names.contains(&name) {
                continue;
            }
            match value {
                None => {
                    helper_fns.insert(mode_key(&name));
                }
                Some(value) => helper_consts
                    .entry(mode_key(&name))
                    .or_default()
                    .push(value.clone()),
            }
        }
        let reader = Reader {
            ask,
            helper_fns,
            helper_consts,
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
    /// The functions the answer adds to the module, by [`mode_key`].
    helper_fns: BTreeSet<String>,
    /// The constants and statics the answer adds, by [`mode_key`], with
    /// their values.
    helper_consts: BTreeMap<String, Vec<syn::Expr>>,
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
        // Values the original does not give are said only when every
        // recorded mode is there (below); otherwise that problem says
        // what to pass.
        let mut value_problems = Vec::new();
        if slot.writes_files {
            let (form, values) = self.rt_write_problems(slot, &tokens);
            problems.extend(form);
            value_problems = values;
        }
        let before_modes = problems.len();
        // The permission bits the original gives a file or folder must
        // reach the `rt_` call: a missing `Some(0o600)` makes the file
        // with the default mode, which no case output shows. (C writes
        // octal as `0644`, read here as decimal: not checked.)
        // Only what the `rt_` calls get counts (a stray `384` elsewhere
        // does not), and a mode the original gives by a name (`{ mode:
        // FILE_MODE }`, issue #31; TypeScript also `{ mode: fileMode }` and
        // `{ mode }`, issue #35) needs that name there, compared without
        // case or `_` (`fileMode` is `file_mode` in Rust). An options
        // object the function passes whole (`OPTS` with `const OPTS = {
        // mode: 0o600 }`) needs its name or every mode it gives. A name and
        // what the original binds it to (`MODE = 0o600`) stand for each
        // other, and an answer name bound to a literal (`let mode =
        // 0o600;`) counts as the literal (issue #37).
        // TypeScript compares with what the frontend's type checker
        // recorded for each call (`file_modes`, issue #41); Python reads
        // the source.
        if slot.writes_files && !self.ask.skeleton.is_c() {
            let (mut given, names) = rt_passed_through_bindings(&tokens);
            let bound = answer_int_bindings(tokens.clone());
            given.extend(names.iter().filter_map(|n| bound.get(n).copied()));
            let keys: BTreeSet<String> = names.iter().map(|n| mode_key(n)).collect();
            let passed = Passed {
                given: &given,
                keys: &keys,
                bound: &bound,
            };
            if self.ask.skeleton.is_python() {
                problems.extend(self.python_mode_problems(slot, &passed));
            } else {
                // Go compares with what `go/types` resolved for each call,
                // as TypeScript does with its checker (stage 4 decision 7).
                problems.extend(recorded_mode_problems(slot, &passed, self.lang()));
            }
        }
        if problems.len() == before_modes {
            problems.extend(value_problems);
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
        } else {
            "TypeScript"
        }
    }

    /// Python: the permission bits a function's source gives that the
    /// answer's `rt_` calls do not pass (issues #29, #31, #35, #37): the
    /// values and SCREAMING_CASE names of the whole source, each name met
    /// by itself or by what the source binds it to, and the options
    /// constants it names.
    fn python_mode_problems(&self, slot: &Slot, passed: &Passed<'_>) -> Vec<String> {
        let mut problems = Vec::new();
        let bindings = mode_bindings(&slot.ts_source);
        let no_literals = BTreeSet::new();
        let passes_name = |name: &str| {
            let literals = bindings.get(name).map_or(&no_literals, |b| &b.literals);
            passed.name(name, literals)
        };
        let passes_binding = |name: &str| {
            bindings
                .get(name)
                .is_some_and(|b| passed.all(&b.literals, &b.names))
        };
        for mode in original_modes(&slot.ts_source).difference(passed.given) {
            let by_name = bindings
                .iter()
                .any(|(name, b)| b.literals.contains(mode) && passes_name(name));
            if !by_name {
                problems.push(format!(
                    "원본 {} 함수가 권한 {mode:#o}를 주는데 응답에 그 값이 없습니다. rt_ 함수의 mode 인자로 Some({mode:#o})를 넘겨 주세요",
                    self.lang()
                ));
            }
        }
        for name in mode_names(&slot.ts_source) {
            if !passes_name(&name) && !passes_binding(&name) {
                problems.push(format!(
                    "원본 {} 함수가 권한을 {name}로 주는데 응답의 rt_ 호출 인자에 {name}가 없습니다. rt_ 함수의 mode 인자로 Some({name})를 넘겨 주세요",
                    self.lang()
                ));
            }
        }
        for (constant, modes, names) in mode_constants(self.ask.skeleton, slot) {
            let whole = passed.keys.contains(&mode_key(constant));
            let each = modes.is_subset(passed.given)
                && names.iter().all(|n| passed.keys.contains(&mode_key(n)));
            if !whole && !each {
                let what: Vec<String> = modes
                    .iter()
                    .map(|m| format!("{m:#o}"))
                    .chain(names.iter().cloned())
                    .collect();
                problems.push(format!(
                    "원본 {} 함수가 넘기는 옵션 {constant}가 권한 {}를 주는데 응답의 rt_ 호출 인자에 그 값이 없습니다. rt_ 함수의 mode 인자로 넘겨 주세요",
                    self.lang(),
                    what.join(", ")
                ));
            }
        }
        problems
    }

    /// Issue #69: the runtime's file-changing calls in a slot whose
    /// original changes files. Each is called where it is named (not
    /// taken as a value, which would hide the calls and their arguments);
    /// in TypeScript and Go a slot makes no more calls of one function
    /// than the frontend recorded calls of its original (`os.MkdirAll`
    /// for `rt_mkdir_all`), and gives the permission bits only where the
    /// original does; and the permission argument is one literal or one
    /// name the original gives (`as`, `Some(..)`, parentheses and an `if`
    /// choosing between such are fine), never an expression that makes
    /// other bits (`REPORT_PERM as u32 | 0o002`). Python, with no
    /// records, compares with the modes and words of the function's
    /// source; C passes no permission bits (`fopen`).
    /// The problems of form (calls, counts, argument shapes) and those of
    /// value (a literal or name the original does not give).
    fn rt_write_problems(&self, slot: &Slot, tokens: &TokenStream) -> (Vec<String>, Vec<String>) {
        let mut problems = Vec::new();
        let mut values = Vec::new();
        let (calls, bare) = rt_write_calls(tokens.clone(), self.runtime_writes());
        for name in bare.iter().collect::<BTreeSet<_>>() {
            problems.push(format!(
                "파일을 바꾸는 런타임 함수는 이름을 쓴 그 자리에서 바로 불러야 합니다(함수 값으로 담거나 넘길 수 없습니다): {name}"
            ));
        }
        // A write in a closure or a nested function runs as often as it is
        // called, past the count below (PR #70 review): taken only where
        // the frontend recorded the original's write in a function
        // literal (Go `func(..) {..}`, a TypeScript arrow or function
        // expression; Python a `lambda` or nested `def` in the source; C
        // has none).
        let in_closures = rt_in_closures(tokens, self.runtime_writes());
        if !in_closures.is_empty() && !self.function_literal_writes(slot) {
            problems.push(format!(
                "원본 {} 함수의 파일 쓰기는 함수 리터럴(클로저) 안에 있지 않으므로, 클로저나 중첩 함수 안에서 파일을 바꾸는 런타임 함수를 부를 수 없습니다: {}. 자리 함수 본문에서 바로 부르세요",
                self.lang(),
                in_closures.into_iter().collect::<Vec<_>>().join(", ")
            ));
        }
        let lang = self.lang();
        let skeleton = self.ask.skeleton;
        let known: &[WriteCall] = if skeleton.is_go() {
            GO_WRITE_CALLS
        } else if skeleton.is_python() {
            PY_WRITE_CALLS
        } else if skeleton.is_c() {
            return (problems, values);
        } else {
            TS_WRITE_CALLS
        };
        let recorded = !skeleton.is_python();
        // A mode the frontend could not follow refuses the answer anyway
        // (`recorded_mode_problems`, issue #43): that one problem says it.
        let unknown = slot.file_modes.iter().any(|r| {
            r.mode
                .as_ref()
                .is_some_and(|m| m.names.is_empty() && m.literals.is_empty() && m.parts.is_empty())
        });
        if recorded && unknown {
            return (problems, values);
        }
        // By family: the originals a runtime function may stand for
        // (TypeScript's writeFileSync with `flag: "a"` is rt_append_file).
        let mut allowed: BTreeMap<String, AllowedModes> = BTreeMap::new();
        if recorded {
            for record in &slot.file_modes {
                let last = record.call.rsplit('.').next().unwrap_or(&record.call);
                let Some(call) = known.iter().find(|c| c.originals.contains(&last)) else {
                    continue;
                };
                let entry = allowed.entry(call.family()).or_default();
                entry.calls += 1;
                entry.chains.extend(
                    record
                        .options
                        .as_deref()
                        .map(option_chains)
                        .unwrap_or_default(),
                );
                if let Some(mode) = &record.mode {
                    entry.computed |=
                        mode.names.is_empty() && mode.literals.is_empty() && !mode.parts.is_empty();
                    // The original makes the mode with an operator (`perm
                    // | 0o100`, `o.mode ?? 0o600`): so may the answer.
                    entry.operators |= !mode.parts.is_empty();
                    let local = mode
                        .from
                        .iter()
                        .any(|f| matches!(f.as_str(), "local" | "destructuring" | "assignment"));
                    // A package variable or a module constant, which the
                    // skeleton may give as a function (`opts()`).
                    let global = mode.from.iter().any(|f| f == "global" || f == "constant");
                    // A member's last name or a callee's (`c.perm()`): no
                    // name of the original's, which the answer may bind.
                    let member = mode.from.iter().any(|f| f == "member" || f == "call");
                    for name in &mode.names {
                        if local {
                            entry.local_keys.insert(mode_key(name));
                        }
                        if member {
                            entry.member_keys.insert(mode_key(name));
                        }
                        if global {
                            entry.global_keys.insert(mode_key(name));
                        }
                    }
                    entry
                        .member_keys
                        .extend(mode.parts.iter().map(|n| mode_key(n)));
                    entry.literals.extend(mode.literals.iter().copied());
                    entry
                        .keys
                        .extend(mode.names.iter().chain(&mode.parts).map(|n| mode_key(n)));
                }
            }
        } else {
            let mut python = AllowedModes::default();
            python.literals.extend(original_modes(&slot.ts_source));
            for binding in mode_bindings(&slot.ts_source).values() {
                python.literals.extend(binding.literals.iter().copied());
            }
            let mut constants = Vec::new();
            for (constant, modes, names) in mode_constants(skeleton, slot) {
                python.literals.extend(modes);
                constants.push(constant.to_string());
                constants.extend(names.iter().cloned());
            }
            // PR #70 review: the names that can give the mode, not every
            // word of the source; those the source binds in the function
            // are its locals.
            python
                .keys
                .extend(python_mode_keys(&slot.ts_source, &constants));
            python.keys.extend(
                mode_bindings(&slot.ts_source)
                    .into_keys()
                    .map(|n| mode_key(&n)),
            );
            python.local_keys = python_bound_names(&slot.ts_source)
                .intersection(&python.keys)
                .cloned()
                .collect();
            python.python = true;
            for call in known {
                allowed.insert(call.family(), python.clone());
            }
        }
        let source_literals = source_mode_literals(&slot.ts_source);
        for entry in allowed.values_mut() {
            entry.source_literals = source_literals.clone();
        }
        let mut bindings = answer_bindings(tokens);
        for (key, values) in &self.helper_consts {
            bindings
                .entry(key.clone())
                .or_default()
                .extend(values.iter().map(|v| AnswerBinding::Value(Some(v.clone()))));
        }
        let none = AllowedModes::default();
        let memo = NameMemo::default();
        for call in &calls {
            // The first few say what to change; past them, the answer is
            // refused anyway.
            if problems.len() + values.len() >= 3 {
                break;
            }
            let Some(known) = known.iter().find(|c| c.runtime == call.name) else {
                continue;
            };
            let Some(at) = known.mode_argument else {
                continue;
            };
            let allows = allowed.get(&known.family()).unwrap_or(&none);
            // The original computes the mode from these names
            // (`parseInt(text, 8)`): the answer computes it too, and
            // `recorded_mode_problems` asks for every name.
            if allows.computed {
                continue;
            }
            let arguments =
                syn::punctuated::Punctuated::<syn::Expr, syn::Token![,]>::parse_terminated
                    .parse2(call.arguments.clone());
            let Some(argument) = arguments.as_ref().ok().and_then(|a| a.iter().nth(at)) else {
                continue;
            };
            let written = argument.to_token_stream().to_string();
            let family = known.family();
            let ctx = ModeCtx {
                memo: &memo,
                family: &family,
                widened: false,
                allows,
                bindings: &bindings,
                helper_fns: &self.helper_fns,
                lang,
                call: &call.name,
                written: &written,
                method: slot.owner.is_some(),
                ts: !skeleton.is_go() && !skeleton.is_python(),
            };
            match mode_value(argument, &ctx, &BTreeSet::new(), 0) {
                Ok(()) => {}
                Err((false, message)) => problems.push(message),
                Err((true, message)) => values.push(message),
            }
        }
        if recorded {
            for (family, most) in path_counts(tokens, known) {
                let calls = allowed.get(&family).map_or(0, |a| a.calls);
                if most > calls {
                    let runtimes: Vec<&str> = known
                        .iter()
                        .filter(|c| c.family() == family)
                        .map(|c| c.runtime)
                        .collect();
                    problems.push(format!(
                        "원본 {lang} 함수의 {family} 호출은 {calls}번인데 응답은 한 실행 경로에서 {}를 {most}번 부릅니다. 원본의 호출마다 한 번씩만 부르세요",
                        runtimes.join(", ")
                    ));
                }
            }
        }
        (problems, values)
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

    /// Whether the original writes in a function literal: Go and
    /// TypeScript as the frontend recorded each call, Python by a `lambda`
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
        } else {
            "js::read_file_utf8, js::read_stdin_utf8, js::exists, js::rt_write_file, js::rt_append_file, js::rt_mkdir"
        };
        format!(
            "파일 시스템 모듈(std::fs, std::os::*::fs)은 쓸 수 없습니다. 파일은 런타임으로 읽고 바꿉니다: {runtime}"
        )
    }
}

/// Python and C crates use no `std::process` at all (decision 7: only
/// the runtime exits, after writing out what waits): `std::process`, and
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

/// The printing macros and std::io's streams, refused with `message`
/// (`c_standard_streams`, `go_standard_streams`). With `runtime_macros`, a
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

/// The permission bits the original gives what it makes: every octal
/// literal (`0o600`) and every number right after `mode:` or `mode=`
/// (`{ mode: 384 }`, `mkdir(mode=0o700)`). The model's `rt_` calls must
/// pass the same values (issue #29).
fn original_modes(source: &str) -> BTreeSet<u64> {
    let bytes = source.as_bytes();
    let word_before =
        |i: usize| i > 0 && (bytes[i - 1].is_ascii_alphanumeric() || bytes[i - 1] == b'_');
    let number_at = |i: usize| {
        let rest = &source[i..];
        let end = rest
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .unwrap_or(rest.len());
        int_value(&rest[..end])
    };
    let mut found = BTreeSet::new();
    for (i, _) in source.match_indices("0o").chain(source.match_indices("0O")) {
        if !word_before(i) && !(i > 0 && bytes[i - 1] == b'.') {
            found.extend(number_at(i));
        }
    }
    for (i, _) in source.match_indices("mode") {
        let rest = source[i + 4..].trim_start();
        if word_before(i)
            || !(rest.starts_with(':') || rest.starts_with('='))
            || rest.starts_with("==")
        {
            continue;
        }
        let value = rest[1..].trim_start();
        if value.starts_with(|c: char| c.is_ascii_digit()) {
            found.extend(number_at(source.len() - value.len()));
        }
    }
    found
}

/// What the answer's `rt_` calls pass, for the mode checks: their integer
/// literals (with the literal each passed name is bound to), their names
/// by [`mode_key`], and the literals the answer binds names to.
struct Passed<'a> {
    given: &'a BTreeSet<u64>,
    keys: &'a BTreeSet<String>,
    bound: &'a BTreeMap<String, u64>,
}

impl Passed<'_> {
    /// `name` reaches a call, and the answer binds it to none but
    /// `literals` (to anything when there are none).
    fn name(&self, name: &str, literals: &BTreeSet<u64>) -> bool {
        self.keys.contains(&mode_key(name))
            && (literals.is_empty()
                || self
                    .bound
                    .iter()
                    .all(|(n, v)| mode_key(n) != mode_key(name) || literals.contains(v)))
    }

    /// Every one of `literals` and `names` reaches a call (and there is
    /// one).
    fn all(&self, literals: &BTreeSet<u64>, names: &BTreeSet<String>) -> bool {
        (!literals.is_empty() || !names.is_empty())
            && literals.is_subset(self.given)
            && names.iter().all(|n| self.keys.contains(&mode_key(n)))
    }
}

/// TypeScript: the file-making calls whose permission bits the answer's
/// `rt_` calls do not pass, as the frontend recorded them (issue #41). A
/// call with no mode asks for nothing; otherwise one of its `names`
/// (unless the answer binds it to a literal the original does not), or
/// every one of its `literals` and `parts`. A mode the frontend could not
/// follow leaves nothing to pass and is refused (issue #43); `convert`
/// stops before asking for such a function (issue #45). The frontend
/// counts the calls from the syntax tree: every call named
/// `writeFileSync`, `appendFileSync` or `mkdirSync` that is not a project
/// declaration's has a record, an unresolved one an unknown record. Go:
/// the same from the Go frontend's records of `os.WriteFile`,
/// `os.OpenFile`, `os.Mkdir`, `os.MkdirAll` and `os.Create` (`lang` names
/// the language in the problems).
fn recorded_mode_problems(slot: &Slot, passed: &Passed<'_>, lang: &str) -> Vec<String> {
    let mut problems = Vec::new();
    for record in &slot.file_modes {
        let Some(mode) = &record.mode else { continue };
        let literals: BTreeSet<u64> = mode.literals.iter().copied().collect();
        let parts: BTreeSet<String> = mode.parts.iter().cloned().collect();
        if mode.names.iter().any(|n| passed.name(n, &literals)) || passed.all(&literals, &parts) {
            continue;
        }
        if mode.names.is_empty() && literals.is_empty() && parts.is_empty() {
            let message = format!(
                "원본 {lang} 함수의 {}({}번째 줄)가 권한을 `{}`로 주는데 프런트엔드가 그 권한이 어디서 오는지 알아내지 못했습니다. 권한을 확인할 수 없어 이 응답을 받지 않습니다",
                record.call,
                record.line,
                record.options.as_deref().unwrap_or("")
            );
            if !problems.contains(&message) {
                problems.push(message);
            }
            continue;
        }
        let mut ways = Vec::new();
        if !mode.names.is_empty() {
            ways.push(format!("{} 중 하나를", mode.names.join(", ")));
        }
        let each: Vec<String> = literals
            .iter()
            .map(|v| format!("{v:#o}"))
            .chain(parts.iter().cloned())
            .collect();
        if !each.is_empty() {
            ways.push(format!("{}를 모두", each.join(", ")));
        }
        let message = format!(
            "원본 {lang} 함수의 {}({}번째 줄)가 권한을 `{}`로 주는데 응답의 rt_ 호출 인자에 그 권한이 없습니다. rt_ 함수의 mode 인자에 {} 넣어 주세요(이름은 대소문자와 _를 가리지 않습니다)",
            record.call,
            record.line,
            record.options.as_deref().unwrap_or(""),
            ways.join(" 또는 ")
        );
        if !problems.contains(&message) {
            problems.push(message);
        }
    }
    problems
}

fn is_word_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'$'
}

/// The index of the quote that closes the string or template literal
/// opened at byte `open` (past the end when it does not close).
fn string_end(bytes: &[u8], open: usize) -> usize {
    let quote = bytes[open];
    let mut i = open + 1;
    while i < bytes.len() && bytes[i] != quote {
        if bytes[i] == b'\\' {
            i += 1;
        }
        i += 1;
    }
    i
}

/// What a source binds one name to: the integer literals and the names in
/// the expressions it assigns (issue #37).
#[derive(Debug, Default, PartialEq)]
struct Binding {
    literals: BTreeSet<u64>,
    /// By their last part (`perms.FILE_MODE` is `FILE_MODE`).
    names: BTreeSet<String>,
}

/// The names a source binds in statements of their own (`const mode =
/// 0o600`, `let m: number = secret ? 0o600 : 0o644`, Python `DIR_MODE =
/// 0o700`), with the literals and names of every expression bound to each
/// (merged when bound more than once). String literals are skipped.
fn mode_bindings(source: &str) -> BTreeMap<String, Binding> {
    let ident = |s: &str| {
        s.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_' || c == '$')
            && s.bytes().all(is_word_byte)
    };
    let mut out: BTreeMap<String, Binding> = BTreeMap::new();
    // A statement may follow `{` on the same line (`{ const mode = 0o600;`).
    for piece in source.split([';', '\n', '{', '}']) {
        let mut text = piece.trim();
        for keyword in ["export ", "const ", "let ", "var "] {
            text = text.strip_prefix(keyword).map_or(text, str::trim_start);
        }
        let Some((left, right)) = text.split_once('=') else {
            continue;
        };
        if right.starts_with(['=', '>']) {
            continue;
        }
        let name = left.split(':').next().unwrap_or("").trim();
        if !ident(name) {
            continue;
        }
        let binding = words_binding(right);
        let merged = out.entry(name.to_string()).or_default();
        merged.literals.extend(binding.literals);
        merged.names.extend(binding.names);
    }
    out
}

/// Words that are values, not names (`undefined`, Python `None`).
const NOT_NAMES: [&str; 9] = [
    "true",
    "false",
    "null",
    "undefined",
    "None",
    "True",
    "False",
    "this",
    "new",
];

/// The integer literals and names of an expression outside its object
/// literals (`secret ? 0o600 : 0o644` gives 0o600, 0o644 and `secret`;
/// `perms.FILE_MODE` gives `FILE_MODE`), string literals skipped.
fn words_binding(text: &str) -> Binding {
    let ident = |s: &str| {
        s.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_' || c == '$')
            && s.bytes().all(is_word_byte)
    };
    let mut binding = Binding::default();
    let bytes = text.as_bytes();
    let (mut depth, mut i) = (0usize, 0);
    while i < bytes.len() {
        match bytes[i] {
            b'"' | b'\'' | b'`' => {
                i = string_end(bytes, i) + 1;
                continue;
            }
            b'{' => depth += 1,
            b'}' => depth = depth.saturating_sub(1),
            _ => {}
        }
        let start = i;
        while i < bytes.len() && (is_word_byte(bytes[i]) || bytes[i] == b'.') {
            i += 1;
        }
        if i == start {
            i += 1;
            continue;
        }
        if depth > 0 {
            continue;
        }
        let word = text[start..i].trim_end_matches('.');
        if let Some(value) = int_value(word) {
            binding.literals.insert(value);
        } else if let Some(last) = word.rsplit('.').next()
            && ident(last)
            && !NOT_NAMES.contains(&last)
        {
            binding.names.insert(last.to_string());
        }
    }
    binding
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

/// The integer literals the answer binds names to in a statement of
/// their own (`let mode = 0o600;`, `let m: u32 = 0o600;`, `const MODE:
/// u32 = 0o600;`): a mode passed by such a name is that literal (issue
/// #37).
fn answer_int_bindings(tokens: TokenStream) -> BTreeMap<String, u64> {
    fn walk(tokens: TokenStream, out: &mut BTreeMap<String, u64>) {
        let trees: Vec<TokenTree> = tokens.into_iter().collect();
        let punct = |t: Option<&TokenTree>, c: char| matches!(t, Some(TokenTree::Punct(p)) if p.as_char() == c);
        for (i, tree) in trees.iter().enumerate() {
            match tree {
                TokenTree::Group(group) => walk(group.stream(), out),
                TokenTree::Ident(word)
                    if matches!(word.to_string().as_str(), "let" | "const" | "static") =>
                {
                    let mut j = i + 1;
                    if matches!(trees.get(j), Some(TokenTree::Ident(m)) if m == "mut") {
                        j += 1;
                    }
                    let Some(TokenTree::Ident(name)) = trees.get(j) else {
                        continue;
                    };
                    // Past the type, if any, to `=`; a `;` first means none.
                    let Some(eq) = (j + 1..trees.len())
                        .find(|k| punct(trees.get(*k), '=') || punct(trees.get(*k), ';'))
                    else {
                        continue;
                    };
                    if !punct(trees.get(eq), '=') || !punct(trees.get(eq + 2), ';') {
                        continue;
                    }
                    if let Some(TokenTree::Literal(literal)) = trees.get(eq + 1)
                        && let Some(value) = int_value(&literal.to_string())
                    {
                        out.insert(name.to_string(), value);
                    }
                }
                _ => {}
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(tokens, &mut out);
    out
}

/// Python: the names a text gives permission bits by, a SCREAMING_CASE
/// name right after `mode:` or `mode=` (`{"mode": FILE_MODE}`,
/// `mkdir(mode=DIR_MODE)`, `perms.FILE_MODE` by its last part, issue #31).
/// Lowercase names are left out: `open(p, mode=m)` takes an open mode, not
/// permission bits. (TypeScript reads the frontend's records, issue #41.)
fn mode_names(source: &str) -> BTreeSet<String> {
    let bytes = source.as_bytes();
    let mut found = BTreeSet::new();
    for (i, _) in source.match_indices("mode") {
        let before = i > 0 && (bytes[i - 1].is_ascii_alphanumeric() || bytes[i - 1] == b'_');
        if before {
            continue;
        }
        let rest = source[i + 4..].trim_start();
        let gives = rest.starts_with(':') || (rest.starts_with('=') && !rest.starts_with("=="));
        if !gives {
            continue;
        }
        let value = rest[1..].trim_start();
        let end = value
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '.'))
            .unwrap_or(value.len());
        let name = value[..end].rsplit('.').next().unwrap_or("");
        let screaming = name.starts_with(|c: char| c.is_ascii_uppercase())
            && name
                .chars()
                .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_');
        if screaming {
            found.insert(name.to_string());
        }
    }
    found
}

/// A name as the mode checks compare it: without case and `_`, so the
/// original's `fileMode` and `FILE_MODE` match Rust's `file_mode` (issue
/// #35).
fn mode_key(name: &str) -> String {
    name.chars()
        .filter(|c| *c != '_')
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

/// Python: the project constants a function names whose source gives
/// permission bits (`OPTS = {"mode": 0o600}`, passed whole, issue #35):
/// (name, modes, mode names).
fn mode_constants<'s>(
    skeleton: &'s Skeleton,
    slot: &Slot,
) -> Vec<(&'s str, BTreeSet<u64>, BTreeSet<String>)> {
    let words: BTreeSet<&str> = slot
        .ts_source
        .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '$'))
        .filter(|w| !w.is_empty())
        .collect();
    skeleton
        .slots
        .iter()
        .filter(|s| {
            s.id != slot.id
                && matches!(s.kind, SlotKind::Constant | SlotKind::SharedConstant)
                && words.contains(s.ts_name.as_str())
        })
        .filter_map(|s| {
            let modes = original_modes(&s.ts_source);
            let names = mode_names(&s.ts_source);
            (!modes.is_empty() || !names.is_empty()).then_some((s.ts_name.as_str(), modes, names))
        })
        .collect()
}

/// The integer literals and identifiers of some tokens, groups included.
fn arguments(tokens: TokenStream, values: &mut BTreeSet<u64>, names: &mut BTreeSet<String>) {
    for tree in tokens {
        match tree {
            TokenTree::Group(group) => arguments(group.stream(), values, names),
            TokenTree::Literal(literal) => values.extend(int_value(&literal.to_string())),
            TokenTree::Ident(ident) => {
                names.insert(ident.to_string());
            }
            TokenTree::Punct(_) => {}
        }
    }
}

/// What the `rt_` calls of an item pass ([`rt_call_arguments`]), and
/// what the answer binds the names they pass to, as far as it goes (PR
/// #70 review: `let mode = perm | 0o100; rt_mkdir_all(dir, mode)` passes
/// `perm` and 0o100).
fn rt_passed_through_bindings(tokens: &TokenStream) -> (BTreeSet<u64>, BTreeSet<String>) {
    let (mut given, mut names) = rt_call_arguments(tokens.clone());
    let bindings = answer_bindings(tokens);
    let mut todo: Vec<String> = names.iter().cloned().collect();
    let mut seen = BTreeSet::new();
    while let Some(name) = todo.pop() {
        if !seen.insert(mode_key(&name)) {
            continue;
        }
        for binding in bindings
            .get(&mode_key(&name))
            .map(Vec::as_slice)
            .unwrap_or(&[])
        {
            if let AnswerBinding::Value(Some(value)) = binding {
                let mut inner = BTreeSet::new();
                arguments(value.to_token_stream(), &mut given, &mut inner);
                for n in inner {
                    if names.insert(n.clone()) {
                        todo.push(n);
                    }
                }
            }
        }
    }
    (given, names)
}

/// What the answer's `rt_` calls get as arguments (`js::rt_write_file(p,
/// d, Some(0o600))`): the integer literal values and the identifiers in
/// their argument lists, nested groups included.
fn rt_call_arguments(tokens: TokenStream) -> (BTreeSet<u64>, BTreeSet<String>) {
    fn walk(tokens: TokenStream, values: &mut BTreeSet<u64>, names: &mut BTreeSet<String>) {
        let trees: Vec<TokenTree> = tokens.into_iter().collect();
        for (i, tree) in trees.iter().enumerate() {
            match tree {
                TokenTree::Ident(ident) if ident.to_string().starts_with("rt_") => {
                    if let Some(TokenTree::Group(args)) = trees.get(i + 1)
                        && args.delimiter() == Delimiter::Parenthesis
                    {
                        arguments(args.stream(), values, names);
                    }
                }
                TokenTree::Group(group) => walk(group.stream(), values, names),
                _ => {}
            }
        }
    }
    let (mut values, mut names) = (BTreeSet::new(), BTreeSet::new());
    walk(tokens, &mut values, &mut names);
    (values, names)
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

/// A runtime function that changes files, the original's call it stands
/// for (the last part of the frontend's record, `MkdirAll` of
/// `os.MkdirAll`) and the index of its permission argument.
struct WriteCall {
    runtime: &'static str,
    /// The original's calls it may stand for, by the last part of the
    /// frontend's record; the runtime functions of the same originals
    /// are one family, counted together.
    originals: &'static [&'static str],
    mode_argument: Option<usize>,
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
                        self.name(&call.name);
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
        mode_argument: Some(2),
    },
    WriteCall {
        runtime: "rt_append_file",
        originals: &["writeFileSync", "appendFileSync"],
        mode_argument: Some(2),
    },
    WriteCall {
        runtime: "rt_mkdir",
        originals: &["mkdirSync"],
        mode_argument: Some(2),
    },
];

const GO_WRITE_CALLS: &[WriteCall] = &[
    WriteCall {
        runtime: "rt_write_file",
        originals: &["WriteFile"],
        mode_argument: Some(2),
    },
    WriteCall {
        runtime: "rt_open_file",
        originals: &["OpenFile"],
        mode_argument: Some(2),
    },
    WriteCall {
        runtime: "rt_mkdir",
        originals: &["Mkdir"],
        mode_argument: Some(1),
    },
    WriteCall {
        runtime: "rt_mkdir_all",
        originals: &["MkdirAll"],
        mode_argument: Some(1),
    },
    WriteCall {
        runtime: "rt_create",
        originals: &["Create"],
        mode_argument: None,
    },
];

/// Python: only `Path.rt_mkdir(parents, exist_ok, mode)` takes
/// permission bits (no records: `originals` is not compared).
const PY_WRITE_CALLS: &[WriteCall] = &[WriteCall {
    runtime: "rt_mkdir",
    originals: &["mkdir"],
    mode_argument: Some(2),
}];

/// What the permission arguments of one family's calls may be: the
/// literals and names (by [`mode_key`]) the original gives, and the
/// number of the original's calls.
#[derive(Debug, Clone, Default)]
struct AllowedModes {
    literals: BTreeSet<u64>,
    keys: BTreeSet<String>,
    calls: usize,
    /// A record's mode is computed from names only (`parseInt(text, 8)`:
    /// parts, no name, no literal).
    computed: bool,
    /// A record has parts: the original makes the mode with an operator,
    /// so the answer may use `|`, `.unwrap_or(..)`, `match` and `if let`.
    operators: bool,
    /// Names the original binds in the function itself (a local): the
    /// answer binds them too.
    local_keys: BTreeSet<String>,
    /// Package variables: the answer may read one through its cell
    /// function (`report_perm()`).
    global_keys: BTreeSet<String>,
    /// The last names of members (`o.mode`) and the names a computed mode
    /// is made of (`perm` of `perm | 0o100`): the answer's local of that
    /// name is checked through its values, which keep to the record.
    member_keys: BTreeSet<String>,
    /// The chains of names in the records' options text (`cfg.Mode`,
    /// `c.perm()`), by [`mode_key`], a call marked `()`.
    chains: Vec<Vec<String>>,
    /// Python: no records; names and chains are the source's words.
    python: bool,
    /// The permission literals the function's source has anywhere
    /// (`0o755` of `let mode = 0o755; mode &= ~0o077`): what a local the
    /// frontend could not follow may be bound to.
    source_literals: BTreeSet<u64>,
}

/// The permission literals of a function's source: those
/// [`original_modes`] reads, and Go's octal `0644`.
fn source_mode_literals(source: &str) -> BTreeSet<u64> {
    let mut found = original_modes(source);
    let bytes = source.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let starts = bytes[i] == b'0'
            && (i == 0
                || !(bytes[i - 1].is_ascii_alphanumeric()
                    || bytes[i - 1] == b'_'
                    || bytes[i - 1] == b'.'));
        if !starts {
            i += 1;
            continue;
        }
        let end = bytes[i..]
            .iter()
            .position(|b| !(b.is_ascii_alphanumeric() || *b == b'_'))
            .map_or(bytes.len(), |n| i + n);
        let digits = source[i + 1..end].replace('_', "");
        if !digits.is_empty()
            && digits.bytes().all(|b| (b'0'..=b'7').contains(&b))
            && let Ok(value) = u64::from_str_radix(&digits, 8)
        {
            found.insert(value);
        }
        i = end.max(i + 1);
    }
    found
}

/// A call of a runtime function that changes files.
struct RtCall {
    name: String,
    arguments: TokenStream,
}

/// The calls of the runtime functions in `writes` in an item, and the
/// names of those it names without calling them (`let w =
/// go::os::rt_mkdir;`). `use` declarations are left out (`check` refuses
/// a renaming one).
fn rt_write_calls(tokens: TokenStream, writes: &[&str]) -> (Vec<RtCall>, Vec<String>) {
    fn walk(tokens: TokenStream, writes: &[&str], calls: &mut Vec<RtCall>, bare: &mut Vec<String>) {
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
                    if writes.contains(&name) {
                        match trees.get(i + 1) {
                            Some(TokenTree::Group(args))
                                if args.delimiter() == Delimiter::Parenthesis =>
                            {
                                calls.push(RtCall {
                                    name: name.to_string(),
                                    arguments: args.stream(),
                                });
                            }
                            _ => bare.push(name.to_string()),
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

/// What a name holds where the answer binds it (PR #70 review).
#[derive(Clone)]
enum AnswerBinding {
    /// `let name = value;`, `name = value;`, `name |= value;`, a `const`
    /// or `static` (no value for `let name;`).
    Value(Option<syn::Expr>),
    /// A pattern (`if let`, `match`, `for`, a closure's or a nested
    /// function's parameter) or a nested function's name: what it holds
    /// is not read here.
    Pattern(&'static str),
}

/// The names an item binds in its body, by [`mode_key`]: its own
/// signature's parameters are left out (they are the original's), the
/// arguments of macros are read as expressions.
fn answer_bindings(tokens: &TokenStream) -> BTreeMap<String, Vec<AnswerBinding>> {
    struct Binder(BTreeMap<String, Vec<AnswerBinding>>);
    fn pat_names(pat: &syn::Pat) -> Vec<String> {
        struct Names(Vec<String>);
        impl<'ast> syn::visit::Visit<'ast> for Names {
            fn visit_pat_ident(&mut self, p: &'ast syn::PatIdent) {
                self.0.push(p.ident.unraw().to_string());
                syn::visit::visit_pat_ident(self, p);
            }
        }
        let mut names = Names(Vec::new());
        syn::visit::Visit::visit_pat(&mut names, pat);
        names.0
    }
    fn single_name(expr: &syn::Expr) -> Option<String> {
        match expr {
            syn::Expr::Path(p) if p.qself.is_none() && p.path.segments.len() == 1 => {
                Some(p.path.segments[0].ident.unraw().to_string())
            }
            _ => None,
        }
    }
    impl Binder {
        fn add(&mut self, name: &str, binding: AnswerBinding) {
            self.0.entry(mode_key(name)).or_default().push(binding);
        }
        fn pattern(&mut self, pat: &syn::Pat, how: &'static str) {
            for name in pat_names(pat) {
                self.add(&name, AnswerBinding::Pattern(how));
            }
        }
    }
    impl<'ast> syn::visit::Visit<'ast> for Binder {
        fn visit_local(&mut self, l: &'ast syn::Local) {
            let simple = match &l.pat {
                syn::Pat::Ident(p) if p.subpat.is_none() => Some(&p.ident),
                syn::Pat::Type(t) => match &*t.pat {
                    syn::Pat::Ident(p) if p.subpat.is_none() => Some(&p.ident),
                    _ => None,
                },
                _ => None,
            };
            match simple {
                Some(ident) => self.add(
                    &ident.unraw().to_string(),
                    AnswerBinding::Value(l.init.as_ref().map(|init| (*init.expr).clone())),
                ),
                None => self.pattern(&l.pat, "let 패턴"),
            }
            syn::visit::visit_local(self, l);
        }
        fn visit_expr_assign(&mut self, a: &'ast syn::ExprAssign) {
            if let Some(name) = single_name(&a.left) {
                self.add(&name, AnswerBinding::Value(Some((*a.right).clone())));
            }
            syn::visit::visit_expr_assign(self, a);
        }
        fn visit_expr_binary(&mut self, b: &'ast syn::ExprBinary) {
            use syn::BinOp::*;
            let assigns = matches!(
                b.op,
                AddAssign(_)
                    | SubAssign(_)
                    | MulAssign(_)
                    | DivAssign(_)
                    | RemAssign(_)
                    | BitXorAssign(_)
                    | BitAndAssign(_)
                    | BitOrAssign(_)
                    | ShlAssign(_)
                    | ShrAssign(_)
            );
            if assigns && let Some(name) = single_name(&b.left) {
                self.add(&name, AnswerBinding::Value(Some((*b.right).clone())));
            }
            syn::visit::visit_expr_binary(self, b);
        }
        fn visit_expr_closure(&mut self, c: &'ast syn::ExprClosure) {
            for input in &c.inputs {
                self.pattern(input, "클로저 매개변수");
            }
            syn::visit::visit_expr_closure(self, c);
        }
        fn visit_expr_let(&mut self, l: &'ast syn::ExprLet) {
            self.pattern(&l.pat, "if let 패턴");
            syn::visit::visit_expr_let(self, l);
        }
        fn visit_arm(&mut self, a: &'ast syn::Arm) {
            self.pattern(&a.pat, "match 패턴");
            syn::visit::visit_arm(self, a);
        }
        fn visit_expr_for_loop(&mut self, f: &'ast syn::ExprForLoop) {
            self.pattern(&f.pat, "for 패턴");
            syn::visit::visit_expr_for_loop(self, f);
        }
        fn visit_item_fn(&mut self, f: &'ast syn::ItemFn) {
            self.add(
                &f.sig.ident.unraw().to_string(),
                AnswerBinding::Pattern("함수 이름"),
            );
            for input in &f.sig.inputs {
                if let syn::FnArg::Typed(t) = input {
                    self.pattern(&t.pat, "함수 매개변수");
                }
            }
            syn::visit::visit_item_fn(self, f);
        }
        fn visit_item_const(&mut self, k: &'ast syn::ItemConst) {
            self.add(
                &k.ident.unraw().to_string(),
                AnswerBinding::Value(Some((*k.expr).clone())),
            );
            syn::visit::visit_item_const(self, k);
        }
        fn visit_item_static(&mut self, s: &'ast syn::ItemStatic) {
            self.add(
                &s.ident.unraw().to_string(),
                AnswerBinding::Value(Some((*s.expr).clone())),
            );
            syn::visit::visit_item_static(self, s);
        }
        fn visit_macro(&mut self, mac: &'ast syn::Macro) {
            let parse = syn::punctuated::Punctuated::<syn::Expr, syn::Token![,]>::parse_terminated;
            if let Ok(args) = parse.parse2(mac.tokens.clone()) {
                for arg in &args {
                    syn::visit::Visit::visit_expr(self, arg);
                }
            }
        }
    }
    let mut binder = Binder(BTreeMap::new());
    if let Ok(item) = syn::parse2::<syn::Item>(tokens.clone()) {
        match &item {
            syn::Item::Fn(f) => syn::visit::Visit::visit_block(&mut binder, &f.block),
            other => syn::visit::Visit::visit_item(&mut binder, other),
        }
    } else if let Ok(item) = syn::parse2::<syn::ImplItem>(tokens.clone()) {
        match &item {
            syn::ImplItem::Fn(f) => syn::visit::Visit::visit_block(&mut binder, &f.block),
            other => syn::visit::Visit::visit_impl_item(&mut binder, other),
        }
    }
    binder.0
}

/// What one permission argument is checked against.
#[derive(Clone, Copy)]
struct ModeCtx<'a> {
    allows: &'a AllowedModes,
    bindings: &'a BTreeMap<String, Vec<AnswerBinding>>,
    /// Functions the answer adds (by [`mode_key`]).
    helper_fns: &'a BTreeSet<String>,
    lang: &'a str,
    /// The runtime function and the argument as the answer wrote it, for
    /// the problems.
    call: &'a str,
    written: &'a str,
    /// The slot is a method: `self` stands for the original's receiver.
    method: bool,
    /// TypeScript: the options object's `.mode` may end a chain.
    ts: bool,
    /// The names already found to keep to the record, by (family,
    /// literals widened to the source's, [`mode_key`]): each name is read
    /// once however many calls and bindings name it (`m = m | 1` 2000
    /// times).
    memo: &'a NameMemo,
    family: &'a str,
    widened: bool,
}

/// [`ModeCtx::memo`]: the names found good, those being read (a name met
/// again while it is read adds nothing new), and the names met so while
/// the current one is read (a name read through such a one is not known
/// good on its own).
#[derive(Default)]
struct NameMemo {
    good: RefCell<HashSet<(String, bool, String)>>,
    reading: RefCell<HashSet<(String, bool, String)>>,
    cycles: RefCell<BTreeSet<(String, bool, String)>>,
}

/// Issue #69 and the PR #70 review: whether a permission argument gives
/// only what the original gives that kind of call. `Err((value, why))`:
/// `value` for a literal or name the original does not give (said only
/// when every recorded mode is there), otherwise a form the check does not
/// take.
/// - a literal must be one of the record's;
/// - a name the original binds outside the function (a constant, a
///   parameter, a field) must not be bound again by the answer (`let`,
///   a pattern, a closure's or nested function's parameter, a nested or
///   helper function); a name the original binds in the function, and a
///   name of the answer's own, is checked through every value the answer
///   gives it (`let`, `=`, `|=`, a `const`), down to literals and record
///   names; a local whose value the frontend could not follow to
///   literals (argv, env, a parse) is taken as the answer binds it;
/// - a chain (`cfg.dir_mode`, `self.perm()`, `make_options().mode`) must
///   be one of the records' option texts as a whole (`self` for the
///   receiver, TypeScript's options object may add `.mode`); a package
///   variable may be read through its cell function (`report_perm()`);
/// - `as`, `Some`, parentheses, a one-expression block, `None` and an
///   `if` between such are taken; `|`, `.unwrap_or(..)`, `match` and
///   `if let` only where the original makes the mode with an operator.
fn mode_value(
    expr: &syn::Expr,
    c: &ModeCtx<'_>,
    derived: &BTreeSet<String>,
    depth: usize,
) -> Result<(), (bool, String)> {
    let form = |why: &str| -> Result<(), (bool, String)> {
        Err((
            false,
            format!(
                "{}의 권한 인자는 원본 {} 함수가 준 이름 하나(`as u32` 가능)나 리터럴 하나로 써야 합니다{}. {why}(응답: `{}`)",
                c.call,
                c.lang,
                if c.allows.operators {
                    "(원본이 연산으로 권한을 주므로 기록의 이름과 리터럴을 `|`, `.unwrap_or(..)`, `match`, `if let`으로 묶는 것도 됩니다)"
                } else {
                    ""
                },
                c.written
            ),
        ))
    };
    let not_record = |what: &str| -> Result<(), (bool, String)> {
        Err((
            true,
            format!(
                "{}의 권한 인자 `{what}`는 원본 {} 함수가 그 호출의 권한으로 쓰는 이름이 아닙니다(응답: `{}`)",
                c.call, c.lang, c.written
            ),
        ))
    };
    if depth > 8 {
        return form("이름을 너무 여러 번 거쳤습니다");
    }
    let operators = |what: &str| -> Result<(), (bool, String)> {
        if c.allows.operators {
            Ok(())
        } else {
            form(&format!(
                "원본이 연산 없이 권한을 주므로 {what}는 받지 않습니다"
            ))
        }
    };
    let block = |b: &syn::Block, derived: &BTreeSet<String>| -> Result<(), (bool, String)> {
        match b.stmts.as_slice() {
            [syn::Stmt::Expr(e, None)] => mode_value(e, c, derived, depth),
            _ => form("블록은 식 하나만 담아야 합니다"),
        }
    };
    let with_pattern = |pat: &syn::Pat| -> BTreeSet<String> {
        struct Names(BTreeSet<String>);
        impl<'ast> syn::visit::Visit<'ast> for Names {
            fn visit_pat_ident(&mut self, p: &'ast syn::PatIdent) {
                self.0.insert(mode_key(&p.ident.unraw().to_string()));
                syn::visit::visit_pat_ident(self, p);
            }
        }
        let mut names = Names(derived.clone());
        syn::visit::Visit::visit_pat(&mut names, pat);
        names.0
    };
    match expr {
        syn::Expr::Lit(lit) => {
            let value = match &lit.lit {
                syn::Lit::Int(int) => int_value(&int.to_string()),
                _ => None,
            };
            let Some(value) = value else {
                return form("정수 리터럴이 아닙니다");
            };
            if c.allows.literals.contains(&value) {
                return Ok(());
            }
            let given: Vec<String> = c
                .allows
                .literals
                .iter()
                .map(|v| format!("{v:#o}"))
                .collect();
            Err((
                true,
                format!(
                    "{}에 원본 {} 함수가 주지 않은 권한 {value:#o}를 넘겼습니다(응답: `{}`). 원본이 그 호출에 주는 권한: {}",
                    c.call,
                    c.lang,
                    c.written,
                    if given.is_empty() {
                        "이름으로만 줌".to_string()
                    } else {
                        given.join(", ")
                    }
                ),
            ))
        }
        syn::Expr::Paren(p) => mode_value(&p.expr, c, derived, depth),
        syn::Expr::Group(g) => mode_value(&g.expr, c, derived, depth),
        syn::Expr::Cast(k) if matches!(&*k.ty, syn::Type::Path(_)) => {
            mode_value(&k.expr, c, derived, depth)
        }
        syn::Expr::Call(call)
            if call.args.len() == 1
                && matches!(&*call.func, syn::Expr::Path(p) if p.qself.is_none() && p.path.is_ident("Some")) =>
        {
            mode_value(&call.args[0], c, derived, depth)
        }
        syn::Expr::Path(p) if p.qself.is_none() && p.path.is_ident("None") => Ok(()),
        syn::Expr::Block(b) if b.label.is_none() => block(&b.block, derived),
        // Every side is read, and a value the original does not give is
        // said before a form (a local the frontend could not follow takes
        // the answer's own forms, never its values).
        syn::Expr::If(i) => {
            let Some((_, other)) = &i.else_branch else {
                return form("else 없는 if는 받지 않습니다");
            };
            let mut results = Vec::new();
            if let syn::Expr::Let(l) = &*i.cond {
                results.push(operators("if let"));
                results.push(mode_value(&l.expr, c, derived, depth));
                results.push(block(&i.then_branch, &with_pattern(&l.pat)));
            } else {
                results.push(block(&i.then_branch, derived));
            }
            results.push(mode_value(other, c, derived, depth));
            worst(results)
        }
        syn::Expr::Match(m) => {
            let mut results = vec![operators("match"), mode_value(&m.expr, c, derived, depth)];
            for arm in &m.arms {
                results.push(mode_value(&arm.body, c, &with_pattern(&arm.pat), depth));
            }
            worst(results)
        }
        syn::Expr::Binary(b) if matches!(b.op, syn::BinOp::BitOr(_)) => worst(vec![
            operators("`|`"),
            mode_value(&b.left, c, derived, depth),
            mode_value(&b.right, c, derived, depth),
        ]),
        syn::Expr::MethodCall(m) if m.method == "unwrap_or" && m.args.len() == 1 => worst(vec![
            operators("`.unwrap_or(..)`"),
            mode_value(&m.receiver, c, derived, depth),
            mode_value(&m.args[0], c, derived, depth),
        ]),
        other => {
            let Some(mut chain) = name_chain(other) else {
                return form("연산이나 다른 식은 받지 않습니다");
            };
            let shown = chain.join(".");
            // Reading a cell (`report_perm().get()`, a Go package variable
            // a flag writes) or a copy of the value.
            while chain.len() > 1
                && chain
                    .last()
                    .is_some_and(|l| matches!(l.as_str(), "get()" | "clone()" | "borrow()"))
            {
                chain.pop();
            }
            match chain.as_slice() {
                [name] if !name.ends_with("()") => name_value(name, c, derived, depth),
                [call] => {
                    let key = mode_key(call.trim_end_matches("()"));
                    if c.helper_fns.contains(&key) || c.bindings.contains_key(&key) {
                        return form(&format!(
                            "`{call}`는 응답이 만든 함수나 클로저입니다. 원본이 그 호출에 주는 이름이나 리터럴을 쓰세요"
                        ));
                    }
                    if c.allows.global_keys.contains(&key) || chain_known(&chain, c) {
                        Ok(())
                    } else {
                        not_record(&shown)
                    }
                }
                _ if chain_known(&chain, c) => Ok(()),
                _ => not_record(&shown),
            }
        }
    }
}

/// The first value problem of the results, else the first problem of
/// form.
fn worst(results: Vec<Result<(), (bool, String)>>) -> Result<(), (bool, String)> {
    let mut form = None;
    for result in results {
        match result {
            Ok(()) => {}
            Err((true, message)) => return Err((true, message)),
            Err((false, message)) => {
                form.get_or_insert(message);
            }
        }
    }
    form.map_or(Ok(()), |message| Err((false, message)))
}

/// Python: the names that may give a permission (no frontend records):
/// the words in the arguments of `mkdir` and `makedirs` calls, the words
/// the source binds those to (one step), the names `mode=` gives and the
/// options constants the function names.
fn python_mode_keys(source: &str, constants: &[String]) -> BTreeSet<String> {
    let words = |text: &str| -> Vec<String> {
        text.split(|ch: char| !(ch.is_alphanumeric() || ch == '_'))
            .filter(|w| w.starts_with(|ch: char| ch.is_alphabetic() || ch == '_'))
            .map(str::to_string)
            .collect()
    };
    let mut direct = BTreeSet::new();
    for call in ["mkdir(", "makedirs("] {
        for (at, _) in source.match_indices(call) {
            let rest = &source[at + call.len()..];
            let mut depth = 1usize;
            let end = rest
                .char_indices()
                .find(|&(_, ch)| {
                    match ch {
                        '(' | '[' | '{' => depth += 1,
                        ')' | ']' | '}' => depth -= 1,
                        _ => {}
                    }
                    depth == 0
                })
                .map_or(rest.len(), |(i, _)| i);
            direct.extend(words(&rest[..end]));
        }
    }
    let mut keys: BTreeSet<String> = direct.iter().map(|w| mode_key(w)).collect();
    for line in source.lines() {
        let Some((left, right)) = assignment(line) else {
            continue;
        };
        if words(left).iter().any(|w| direct.contains(w)) {
            keys.extend(words(right).iter().map(|w| mode_key(w)));
        }
    }
    keys.extend(mode_names(source).iter().map(|n| mode_key(n)));
    keys.extend(constants.iter().map(|n| mode_key(n)));
    keys
}

/// The two sides of a Python assignment line (`a = b`, `a: int = b`, `a
/// |= b`), not a comparison or a keyword argument inside a call.
fn assignment(line: &str) -> Option<(&str, &str)> {
    let bytes = line.as_bytes();
    let mut depth = 0i32;
    for (i, &b) in bytes.iter().enumerate() {
        match b {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => depth -= 1,
            b'=' if depth == 0 => {
                let before = i.checked_sub(1).map(|j| bytes[j]);
                let after = bytes.get(i + 1).copied();
                if after == Some(b'=') || matches!(before, Some(b'=' | b'!' | b'<' | b'>')) {
                    return None;
                }
                let left = &line[..i];
                let left = left.trim_end_matches(['|', '&', '+', '-', '*', '/', '%', '^']);
                return Some((left, &line[i + 1..]));
            }
            _ => {}
        }
    }
    None
}

/// Python: the names the function's source binds (its parameters, an
/// assignment's targets, `for` and `as` names), by [`mode_key`].
fn python_bound_names(source: &str) -> BTreeSet<String> {
    let ident = |w: &str| {
        let w = w.trim();
        let w = w.split(':').next().unwrap_or(w).trim();
        let w = w.trim_start_matches('*');
        (w.starts_with(|ch: char| ch.is_alphabetic() || ch == '_')
            && w.chars().all(|ch| ch.is_alphanumeric() || ch == '_'))
        .then(|| mode_key(w))
    };
    let mut out = BTreeSet::new();
    for line in source.lines() {
        let line = line.trim();
        if let Some(rest) = line
            .strip_prefix("def ")
            .or_else(|| line.strip_prefix("async def "))
            && let Some((_, params)) = rest.split_once('(')
        {
            let params = params.rsplit_once(')').map_or(params, |(p, _)| p);
            out.extend(
                params
                    .split(',')
                    .filter_map(|p| ident(p.split('=').next().unwrap_or(p))),
            );
            continue;
        }
        if let Some(rest) = line.strip_prefix("for ")
            && let Some((targets, _)) = rest.split_once(" in ")
        {
            out.extend(
                targets
                    .trim_matches(['(', ')'])
                    .split(',')
                    .filter_map(ident),
            );
        }
        if let Some((_, name)) = line.rsplit_once(" as ") {
            out.extend(ident(name.trim_end_matches(':')));
        }
        if let Some((left, _)) = assignment(line)
            && !left.contains(['.', '['])
        {
            out.extend(left.trim_matches(['(', ')']).split(',').filter_map(ident));
        }
    }
    out
}

/// A name in a permission argument ([`mode_value`]), each read once
/// ([`NameMemo`]).
fn name_value(
    name: &str,
    c: &ModeCtx<'_>,
    derived: &BTreeSet<String>,
    depth: usize,
) -> Result<(), (bool, String)> {
    let key = mode_key(name);
    if derived.contains(&key) {
        return Ok(());
    }
    let id = (c.family.to_string(), c.widened, key.clone());
    if c.memo.good.borrow().contains(&id) {
        return Ok(());
    }
    // Met again while it is read: its other values are read there.
    if c.memo.reading.borrow().contains(&id) {
        c.memo.cycles.borrow_mut().insert(id);
        return Ok(());
    }
    c.memo.reading.borrow_mut().insert(id.clone());
    let outer = std::mem::take(&mut *c.memo.cycles.borrow_mut());
    let result = name_value_once(name, &key, c, depth);
    let mut mine = std::mem::take(&mut *c.memo.cycles.borrow_mut());
    mine.remove(&id);
    c.memo.reading.borrow_mut().remove(&id);
    if result.is_ok() && mine.is_empty() {
        c.memo.good.borrow_mut().insert(id);
    }
    let mut cycles = c.memo.cycles.borrow_mut();
    cycles.extend(outer);
    cycles.extend(mine);
    result
}

fn name_value_once(
    name: &str,
    key: &str,
    c: &ModeCtx<'_>,
    depth: usize,
) -> Result<(), (bool, String)> {
    let key = key.to_string();
    let rebound = |how: &str| -> Result<(), (bool, String)> {
        Err((
            false,
            format!(
                "{}의 권한 인자 `{name}`를 응답이 다시 묶었습니다({how}). 원본 {} 함수는 이 이름을 함수 안에서 묶지 않으므로 다시 묶지 말고 그대로 넘기세요(응답: `{}`)",
                c.call, c.lang, c.written
            ),
        ))
    };
    if c.helper_fns.contains(&key) {
        return rebound("보조 함수 이름");
    }
    let binds = c.bindings.get(&key).map(Vec::as_slice).unwrap_or(&[]);
    // The original binds it in the function too, to a value the frontend
    // could not follow to literals (argv, env, a parse): a value of
    // another form is the answer's way to compute it, but a literal or a
    // name is still checked.
    let mut unfollowed = false;
    if c.allows.keys.contains(&key) {
        if binds.is_empty() {
            return Ok(());
        }
        let local = c.allows.local_keys.contains(&key);
        if !local && !c.allows.member_keys.contains(&key) {
            let how = binds
                .iter()
                .find_map(|b| match b {
                    AnswerBinding::Pattern(how) => Some(*how),
                    AnswerBinding::Value(_) => None,
                })
                .unwrap_or("let이나 대입");
            return rebound(how);
        }
        unfollowed = local && c.allows.literals.is_empty();
    } else if binds.is_empty() {
        return Err((
            true,
            format!(
                "{}의 권한 인자 `{name}`는 원본 {} 함수가 그 호출의 권한으로 쓰는 이름이 아닙니다(응답: `{}`)",
                c.call, c.lang, c.written
            ),
        ));
    }
    // Unfollowed, its values may be the literals the source has anywhere.
    let widened;
    let c = if unfollowed {
        widened = AllowedModes {
            literals: c.allows.source_literals.clone(),
            ..c.allows.clone()
        };
        &ModeCtx {
            allows: &widened,
            widened: true,
            ..*c
        }
    } else {
        c
    };
    for binding in binds {
        match binding {
            AnswerBinding::Pattern(_) if unfollowed => {}
            AnswerBinding::Pattern(how) => {
                return Err((
                    false,
                    format!(
                        "{}의 권한 인자 `{name}`는 let이나 대입으로 값을 준 이름이어야 합니다({how}로 묶음)(응답: `{}`)",
                        c.call, c.written
                    ),
                ));
            }
            AnswerBinding::Value(Some(value)) => {
                match mode_value(value, c, &BTreeSet::new(), depth + 1) {
                    Err((false, _)) if unfollowed => {}
                    other => other?,
                }
            }
            AnswerBinding::Value(None) => {}
        }
    }
    Ok(())
}

/// The chain is one of the records' option texts as a whole.
fn chain_known(chain: &[String], c: &ModeCtx<'_>) -> bool {
    let keyed: Vec<String> = chain
        .iter()
        .map(|segment| match segment.strip_suffix("()") {
            Some(name) => format!("{}()", mode_key(name)),
            None => mode_key(segment),
        })
        .collect();
    if c.allows.python {
        return keyed
            .iter()
            .all(|k| c.allows.keys.contains(k.trim_end_matches("()")));
    }
    let same = |answer: &[String], original: &[String]| {
        answer.len() == original.len()
            && answer.iter().zip(original).enumerate().all(|(i, (a, o))| {
                a == o
                    || (i == 0 && c.method && a == "self")
                    || (i == 0
                        && a.strip_suffix("()") == Some(o.as_str())
                        && c.allows.global_keys.contains(o))
            })
    };
    c.allows.chains.iter().any(|original| {
        same(&keyed, original)
            || (c.ts
                && keyed.len() > 1
                && keyed.last().is_some_and(|l| l == "mode")
                && same(&keyed[..keyed.len() - 1], original))
    })
}

/// The chains of names in an option text (`cfg.Mode`, `c.perm()`, `{
/// mode: o.mode ?? 0o600 }`), by [`mode_key`], a call without arguments
/// marked `()`.
fn option_chains(text: &str) -> Vec<Vec<String>> {
    let chars: Vec<char> = text.chars().collect();
    let starts = |ch: char| ch.is_alphabetic() || ch == '_' || ch == '$';
    let inner = |ch: char| ch.is_alphanumeric() || ch == '_' || ch == '$';
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        if !starts(chars[i]) || (i > 0 && (inner(chars[i - 1]) || chars[i - 1] == '.')) {
            i += 1;
            continue;
        }
        let mut chain = Vec::new();
        loop {
            let from = i;
            while i < chars.len() && inner(chars[i]) {
                i += 1;
            }
            let mut segment = mode_key(&chars[from..i].iter().collect::<String>());
            let mut j = i;
            while chars.get(j) == Some(&' ') {
                j += 1;
            }
            if chars.get(j) == Some(&'(') {
                let mut k = j + 1;
                while chars.get(k) == Some(&' ') {
                    k += 1;
                }
                if chars.get(k) == Some(&')') {
                    segment.push_str("()");
                    i = k + 1;
                }
            }
            chain.push(segment);
            let mut j = i;
            for skip in ['!', '?'] {
                if chars.get(j) == Some(&skip) {
                    j += 1;
                }
            }
            if chars.get(j) == Some(&'.') && chars.get(j + 1).is_some_and(|ch| starts(*ch)) {
                i = j + 1;
                continue;
            }
            break;
        }
        out.push(chain);
    }
    out
}

/// `MODE`, `crate::modes::FILE_MODE` (its last segment), `cfg.dir_mode`,
/// `opts().mode`, `self.perm()`, `*perm`: the names as written, a call
/// without arguments marked `()`.
fn name_chain(expr: &syn::Expr) -> Option<Vec<String>> {
    let last = |p: &syn::ExprPath| {
        (p.qself.is_none())
            .then(|| p.path.segments.last().map(|s| s.ident.unraw().to_string()))
            .flatten()
    };
    match expr {
        syn::Expr::Path(p) => Some(vec![last(p)?]),
        syn::Expr::Call(c) if c.args.is_empty() => match &*c.func {
            syn::Expr::Path(p) => Some(vec![format!("{}()", last(p)?)]),
            _ => None,
        },
        syn::Expr::MethodCall(m) if m.args.is_empty() && m.turbofish.is_none() => {
            let mut chain = name_chain(&m.receiver)?;
            chain.push(format!("{}()", m.method.unraw()));
            Some(chain)
        }
        syn::Expr::Field(f) => {
            let syn::Member::Named(member) = &f.member else {
                return None;
            };
            let mut chain = name_chain(&f.base)?;
            chain.push(member.unraw().to_string());
            Some(chain)
        }
        syn::Expr::Unary(u) if matches!(u.op, syn::UnOp::Deref(_)) => name_chain(&u.expr),
        syn::Expr::Paren(p) => name_chain(&p.expr),
        _ => None,
    }
}

/// The runtime write functions an item calls in a closure, a nested
/// function or a nested `impl` (the item's own body is not one). A
/// macro's arguments are read as expressions; tokens that are none count
/// when they hold `|`, `fn` or `move`.
fn rt_in_closures(tokens: &TokenStream, writes: &[&str]) -> BTreeSet<String> {
    struct Finder<'w> {
        writes: &'w [&'w str],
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
                            self.found.insert(call.name);
                        }
                    }
                }
            }
        }
    }
    let mut finder = Finder {
        writes,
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

/// The value of an integer literal in Rust, TypeScript or Python
/// (`0o600`, `0x1FF`, `384`, `0o600u32`, `1_000`); None for anything else.
fn int_value(literal: &str) -> Option<u64> {
    let text = literal.replace('_', "").to_ascii_lowercase();
    let (digits, radix) = match text.get(..2) {
        Some("0o") => (&text[2..], 8),
        Some("0x") => (&text[2..], 16),
        Some("0b") => (&text[2..], 2),
        _ => (text.as_str(), 10),
    };
    // A Rust suffix (`u32`, `i64`, `usize`); `u` and `i` are no digits.
    let digits = &digits[..digits.find(['u', 'i']).unwrap_or(digits.len())];
    u64::from_str_radix(digits, radix).ok()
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
