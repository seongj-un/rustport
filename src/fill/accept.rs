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
        let reader = Reader {
            ask,
            module: &module,
            code: &block.code,
            line_starts: std::iter::once(0)
                .chain(block.code.match_indices('\n').map(|(i, _)| i + 1))
                .collect(),
            local_roots: local_roots(ask.skeleton, &module, &file),
            in_scope: in_scope(ask.skeleton, &module),
            table: SlotTable::new(ask.skeleton, &module, header.as_ref()),
            imported: RefCell::new(
                answer
                    .uses
                    .iter()
                    .filter(|(m, _)| *m == module)
                    .filter_map(|(_, l)| use_leaf_name(l))
                    .collect(),
            ),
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
                let problems = self.check(u.to_token_stream(), self.module_writes());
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
        let problems = self.check(tokens.clone(), self.module_writes());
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
        let known = self_name.as_ref().is_some_and(|name| {
            self.table.owners.contains(name.as_str()) || self.table.declared.contains(name)
        });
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
            if imp.trait_.is_some() && known {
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
                    let problems = self.check(f.to_token_stream(), self.module_writes());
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
        let mut problems = self.check(tokens.clone(), slot.writes_files);
        // Issue #57: Python's `$` (not MULTILINE) also matches before one
        // final newline, which only the runtime's helpers reproduce.
        if slot.regex_helper && !calls_regex_helper(&tokens) {
            problems.push(REGEX_HELPER_PROBLEM.to_string());
        }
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
            let (mut given, names) = rt_call_arguments(tokens.clone());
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

    fn check(&self, tokens: TokenStream, writes_files: bool) -> Vec<String> {
        let mut problems = BTreeSet::new();
        // Every `use`, also inside a function body or an `impl` block.
        problems.extend(nested_use_problems(&tokens));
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
                // them (`names::value`).
                w if !writes_files && self.runtime_writes().contains(&w) => {
                    problems.insert(format!(
                        "원본 {} 함수가 파일을 바꾸지 않으므로 파일을 바꾸는 런타임 함수를 쓸 수 없습니다: {w}",
                        self.lang()
                    ));
                }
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
        // `go::println!`: the macro's path starts at another module.
        let runtime = runtime_macros
            && i >= 2
            && matches!(flat[i - 1], Tok::PathSep)
            && matches!(&flat[i - 2], Tok::Ident(root) if root != "std" && root != "core");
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
    struct Uses(bool, bool);
    impl<'ast> syn::visit::Visit<'ast> for Uses {
        fn visit_item_use(&mut self, u: &'ast syn::ItemUse) {
            fn walk(tree: &syn::UseTree, under_io: bool, found: &mut Uses) {
                match tree {
                    syn::UseTree::Path(p) => walk(&p.tree, p.ident.unraw() == "io", found),
                    syn::UseTree::Name(n) => {
                        found.0 |=
                            under_io && STD_STREAMS.contains(&n.ident.unraw().to_string().as_str());
                    }
                    syn::UseTree::Rename(r) => {
                        let name = r.ident.unraw().to_string();
                        found.0 |= under_io && STD_STREAMS.contains(&name.as_str());
                        found.1 |= name == "io" || (under_io && name == "self");
                    }
                    syn::UseTree::Glob(_) => found.0 |= under_io,
                    syn::UseTree::Group(g) => {
                        for t in &g.items {
                            walk(t, under_io, found);
                        }
                    }
                }
            }
            walk(&u.tree, false, self);
        }
    }
    let mut uses = Uses(false, false);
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

/// What the answer's `rt_` calls get as arguments (`js::rt_write_file(p,
/// d, Some(0o600))`): the integer literal values and the identifiers in
/// their argument lists, nested groups included.
fn rt_call_arguments(tokens: TokenStream) -> (BTreeSet<u64>, BTreeSet<String>) {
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
