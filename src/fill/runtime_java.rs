//! The part of the JVM runtime a prompt of a Java crate describes.
//!
//! The runtime has some hundred files, most of them for a part of the JDK a
//! given program never touches. A prompt shows the files that hold what the
//! program uses ([`JavaUsed`]), what the crate's own types and signatures
//! name, and what those need: the types that a used function takes and gives,
//! and the type a handle stands on (a `Stack` is a `List`).
//!
//! What is shown is complete in itself: a function that takes or gives a type
//! of a file left out is left out too. The program does not call it, or that
//! file would be there.
//!
//! Many types have the same methods, which one macro writes in the runtime:
//! the first type shows them, the others name it.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::sync::OnceLock;

use proc_macro2::{Delimiter, Group, TokenStream, TokenTree};
use quote::ToTokens;
use syn::parse::{ParseStream, Parser};

use crate::skeleton::{JavaUsed, RUNTIME_JVM, squash};

use super::prompt::{derives, doc_lines, is_public, test_only};

/// Every body needs these: the arithmetic and the macros, what each object
/// can do and what null can, texts and exceptions. The system prompt names
/// what is in them.
const ALWAYS: &[&str] = &["mod", "object", "objects", "string", "throw", "throwable"];

/// Public items that only the code of the rules uses: `src/main.rs`, what an
/// exception of the program is made with, the fields of enum constants.
const UNLISTED: &[&str] = &[
    "Constants",
    "as_class",
    "declared_as",
    "fields",
    "run_main",
    "uncaught",
    "uncaught_text",
    "with_fields",
];

/// The bounds of the arithmetic (`jvm::div`, `math::max`): numbers, as the
/// documentation there says. They ask for no file.
const NUMBERS: &[&str] = &["Int", "Num"];

/// Traits every type of the runtime has, or that say nothing to a body.
const SILENT: &[&str] = &["Object", "Clone", "Debug", "Drop", "Eq", "Hash", "Error"];

/// The signatures, with their documentation, of what a body may use of
/// `crate::jvm`. `said`: what the prompt says about the crate, where it names
/// types and functions of the runtime (`jvm::List`, `jvm::files::write`).
pub(super) fn outline(used: &JavaUsed, said: &str) -> String {
    let runtime = runtime();
    let files = shown(runtime, used, said);
    let mut out = String::new();
    let mut told: BTreeMap<&str, &Made> = BTreeMap::new();
    for file in &runtime.files {
        // One that only writes what others call has nothing to show.
        let nothing = file.items.is_empty() && file.traits.is_empty();
        if !files.contains(file.stem) || nothing {
            continue;
        }
        let there = |name: &String| runtime.homes.get(name).is_none_or(|h| files.contains(h));
        let kept = |decl: &&Decl| decl.types.iter().all(there);
        let _ = writeln!(out, "// {} ({})", file.module, file.path);
        for item in &file.items {
            let decls: Vec<&Decl> = item.decls.iter().filter(kept).collect();
            if decls.is_empty() {
                continue;
            }
            if let Some(made) = &item.made {
                if let Some(first) = told.get(made.by.as_str()) {
                    let _ = writeln!(out, "// {}", made.like(first));
                    continue;
                }
                told.insert(&made.by, made);
            }
            match &item.head {
                None => decls.iter().for_each(|d| out.push_str(&d.text)),
                Some(head) => {
                    let _ = writeln!(out, "{head} {{");
                    for line in decls.iter().flat_map(|d| d.text.lines()) {
                        let _ = writeln!(out, "    {line}");
                    }
                    out.push_str("}\n");
                }
            }
        }
        let traits = file.traits.iter();
        let traits = traits.filter(|t| t.types.iter().all(there));
        out.push_str(&trait_lines(traits.map(|t| (&t.of, &t.is))));
        out.push('\n');
    }
    out
}

/// One line for the types that have the same traits.
fn trait_lines<'t>(traits: impl Iterator<Item = (&'t String, &'t String)>) -> String {
    let mut by_type: Vec<(String, String)> = Vec::new();
    for (of, is) in traits {
        match by_type.iter_mut().find(|(ty, _)| ty == of) {
            Some((_, all)) => all.extend([", ", is]),
            None => by_type.push((of.clone(), is.clone())),
        }
    }
    let mut lines: Vec<(String, String)> = Vec::new();
    for (of, all) in by_type {
        match lines.iter_mut().find(|(_, same)| *same == all) {
            Some((types, _)) => types.extend([", ", &of]),
            None => lines.push((of, all)),
        }
    }
    let line = |(types, traits): &(String, String)| format!("// {types}: {traits}\n");
    lines.iter().map(line).collect()
}

/// The files to show, by stem.
fn shown<'r>(runtime: &'r Runtime, used: &'r JavaUsed, said: &'r str) -> BTreeSet<&'r str> {
    let mut files: Vec<&File> = ALWAYS
        .iter()
        .filter_map(|stem| runtime.file(stem))
        .collect();
    let mut types: Vec<&str> = used.types.iter().map(String::as_str).collect();
    for name in named(said) {
        match runtime.file(name).filter(|f| f.open) {
            Some(file) => files.push(file),
            None => types.push(name),
        }
    }
    for function in &used.functions {
        let own = runtime.file(function.file);
        files.extend(own);
        types.extend(own.into_iter().flat_map(|f| f.of(&function.name)));
        // A handle hands on what the type it stands on has.
        let mut of = function.of.as_deref();
        while let Some(file) = of.and_then(|of| runtime.home(of)) {
            types.extend(file.of(&function.name));
            of = file.stands_on.as_deref();
        }
    }
    let mut found = BTreeSet::new();
    loop {
        files.extend(types.drain(..).filter_map(|t| runtime.home(t)));
        let Some(file) = files.pop() else {
            return found;
        };
        if found.insert(file.stem) {
            types.extend(file.stands_on.as_deref());
            types.extend(file.inside.iter().map(String::as_str));
        }
    }
}

/// The names right after `jvm::` in a text.
fn named(text: &str) -> BTreeSet<&str> {
    let end = |rest: &str| {
        let part = |c: char| c.is_alphanumeric() || c == '_';
        rest.find(|c| !part(c)).unwrap_or(rest.len())
    };
    text.match_indices("jvm::")
        .map(|(at, word)| &text[at + word.len()..])
        .map(|rest| &rest[..end(rest)])
        .collect()
}

/// The runtime, read once.
struct Runtime {
    /// In the order of [`RUNTIME_JVM`].
    files: Vec<File>,
    /// The file of each type and trait of `jvm`, by its name.
    homes: BTreeMap<String, &'static str>,
}

impl Runtime {
    fn file(&self, stem: &str) -> Option<&File> {
        self.files.iter().find(|f| f.stem == stem)
    }

    /// The file that has the type or trait.
    fn home(&self, name: &str) -> Option<&File> {
        self.file(self.homes.get(name)?)
    }
}

struct File {
    path: &'static str,
    /// `list`, and `mod` for `src/jvm.rs`.
    stem: &'static str,
    /// `crate::jvm::integer`, or `crate::jvm` for a file whose types `jvm`
    /// gives out itself.
    module: String,
    /// Whether `jvm::<stem>` is a path a body can write.
    open: bool,
    items: Vec<Shown>,
    traits: Vec<Trait>,
    /// The type its own type stands on (`Deref`).
    stands_on: Option<String>,
    /// The types that its enums, aliases and traits show.
    inside: BTreeSet<String>,
}

/// That a type has a trait.
struct Trait {
    of: String,
    /// `From<LinkedList<T>>`, `IntoIterator<Item = T>`.
    is: String,
    /// The types of the runtime both name.
    types: BTreeSet<String>,
}

impl File {
    /// The types that the functions of this name take and give.
    fn of<'f>(&'f self, name: &'f str) -> impl Iterator<Item = &'f str> {
        let decls = self.items.iter().flat_map(|i| &i.decls);
        decls
            .filter(move |d| d.name.as_deref() == Some(name))
            .flat_map(|d| d.types.iter().map(String::as_str))
    }
}

/// An item, or the methods of an `impl`.
struct Shown {
    /// `impl<T: Object> List<T>`.
    head: Option<String>,
    decls: Vec<Decl>,
    made: Option<Made>,
}

struct Decl {
    /// With its documentation.
    text: String,
    /// Of a function.
    name: Option<String>,
    /// The types of the runtime it names.
    types: BTreeSet<String>,
}

/// The call of the runtime's macro that wrote the methods.
#[derive(Clone)]
struct Made {
    by: String,
    args: Vec<String>,
}

impl Made {
    /// What a second type has, in the words of the first.
    fn like(&self, first: &Made) -> String {
        let name = |c: char| c.is_alphanumeric();
        let pairs: Vec<String> = std::iter::zip(&self.args, &first.args)
            .skip(1)
            .filter(|(a, b)| a != b && a.starts_with(name) && b.starts_with(name))
            .map(|(a, b)| format!("{a} for {b}"))
            .collect();
        let with = match pairs.is_empty() {
            true => String::new(),
            false => format!(", with {}", pairs.join(", ")),
        };
        format!(
            "{} has the same methods as {} above{with}.",
            self.args[0], first.args[0]
        )
    }
}

fn runtime() -> &'static Runtime {
    static RUNTIME: OnceLock<Runtime> = OnceLock::new();
    RUNTIME.get_or_init(|| read(RUNTIME_JVM))
}

fn read(files: &[(&'static str, &'static str)]) -> Runtime {
    let parsed: Vec<(&'static str, &'static str, syn::File)> = files
        .iter()
        .filter_map(|(path, text)| Some((*path, stem(path), syn::parse_file(text).ok()?)))
        .collect();
    let mut open = BTreeSet::new();
    let mut given: BTreeMap<String, &'static str> = BTreeMap::new();
    let mut macros = Macros::default();
    for (_, name, file) in &parsed {
        macros.read(&file.items);
        for item in &file.items {
            match item {
                syn::Item::Mod(m) if *name == "mod" && is_public(&m.vis) => {
                    open.insert(m.ident.to_string());
                }
                syn::Item::Use(u) if *name == "mod" && is_public(&u.vis) && !hidden(&u.attrs) => {
                    let mut names = Vec::new();
                    use_names(&u.tree, &mut names);
                    let from = match &u.tree {
                        syn::UseTree::Path(p) => p.ident.to_string(),
                        _ => continue,
                    };
                    let home = parsed.iter().find(|(_, stem, _)| *stem == from);
                    let Some((_, home, _)) = home else { continue };
                    given.extend(names.into_iter().map(|(_, name)| (name, *home)));
                }
                _ => {}
            }
        }
    }
    let homes = given
        .iter()
        .filter(|(name, _)| {
            name.starts_with(char::is_uppercase) && !NUMBERS.contains(&name.as_str())
        })
        .map(|(name, home)| (name.clone(), *home))
        .collect();
    let shown = parsed
        .iter()
        .map(|(path, stem, file)| {
            let open = *stem == "mod" || open.contains(*stem);
            let public = public_names(&file.items);
            let mut reader = Reader {
                macros: &macros,
                homes: &homes,
                visible: &|name| match open {
                    true => public.contains(name),
                    false => given.get(name) == Some(stem),
                },
                items: Vec::new(),
                stands_on: None,
                inside: BTreeSet::new(),
                traits: Vec::new(),
            };
            if *stem == "mod" {
                reader.given_macros(&file.items);
            }
            reader.items(&file.items, None);
            File {
                path,
                stem,
                module: match open && *stem != "mod" {
                    true => format!("crate::jvm::{stem}"),
                    false => "crate::jvm".to_string(),
                },
                open: open && *stem != "mod",
                items: reader.items,
                traits: reader.traits,
                stands_on: reader.stands_on,
                inside: reader.inside,
            }
        })
        .collect();
    Runtime {
        files: shown,
        homes,
    }
}

fn stem(path: &'static str) -> &'static str {
    let name = path.rsplit('/').next().unwrap_or(path);
    match name.strip_suffix(".rs").unwrap_or(name) {
        "jvm" => "mod",
        name => name,
    }
}

/// `a as b` and `c` of a `use`, as (`a`, `b`) and (`c`, `c`).
fn use_names(tree: &syn::UseTree, names: &mut Vec<(String, String)>) {
    match tree {
        syn::UseTree::Path(p) => use_names(&p.tree, names),
        syn::UseTree::Group(g) => g.items.iter().for_each(|t| use_names(t, names)),
        syn::UseTree::Name(n) => names.push((n.ident.to_string(), n.ident.to_string())),
        syn::UseTree::Rename(r) => names.push((r.ident.to_string(), r.rename.to_string())),
        syn::UseTree::Glob(_) => {}
    }
}

fn public_names(items: &[syn::Item]) -> BTreeSet<String> {
    let named = |item: &syn::Item| match item {
        syn::Item::Fn(i) if is_public(&i.vis) => Some(i.sig.ident.to_string()),
        syn::Item::Struct(i) if is_public(&i.vis) => Some(i.ident.to_string()),
        syn::Item::Enum(i) if is_public(&i.vis) => Some(i.ident.to_string()),
        syn::Item::Trait(i) if is_public(&i.vis) => Some(i.ident.to_string()),
        syn::Item::Type(i) if is_public(&i.vis) => Some(i.ident.to_string()),
        syn::Item::Const(i) if is_public(&i.vis) => Some(i.ident.to_string()),
        _ => None,
    };
    items.iter().filter_map(named).collect()
}

/// Not for a body: of the runtime's tests, or `#[doc(hidden)]`.
fn hidden(attrs: &[syn::Attribute]) -> bool {
    let doc = |a: &syn::Attribute| {
        a.path().is_ident("doc") && a.meta.to_token_stream().to_string().contains("hidden")
    };
    test_only(attrs) || attrs.iter().any(doc)
}

/// Reads the items of one file.
struct Reader<'a> {
    macros: &'a Macros,
    homes: &'a BTreeMap<String, &'static str>,
    /// Whether a public item of the file has a path outside of it.
    visible: &'a dyn Fn(&str) -> bool,
    items: Vec<Shown>,
    stands_on: Option<String>,
    inside: BTreeSet<String>,
    traits: Vec<Trait>,
}

impl Reader<'_> {
    fn items(&mut self, items: &[syn::Item], made: Option<&Made>) {
        for item in items {
            let mut item = item.clone();
            match &mut item {
                syn::Item::Fn(f) if self.shows(&f.vis, &f.attrs, &f.sig.ident) => {
                    let name = f.sig.ident.to_string();
                    let text = format!("pub {};\n", signature(&f.sig));
                    let text = documented(&f.attrs, "") + &text;
                    self.decl(text, Some(name), f.sig.to_token_stream());
                }
                syn::Item::Struct(s) if self.shows(&s.vis, &s.attrs, &s.ident) => {
                    let docs = std::mem::take(&mut s.attrs);
                    s.attrs = derives(&docs);
                    let all = std::mem::replace(&mut s.fields, syn::Fields::Unit);
                    let private = !all.is_empty();
                    if let syn::Fields::Named(mut fields) = all {
                        let named = std::mem::take(&mut fields.named);
                        fields.named = named.into_iter().filter(|f| is_public(&f.vis)).collect();
                        if !fields.named.is_empty() {
                            s.fields = syn::Fields::Named(fields);
                        }
                    }
                    if private && s.fields.is_empty() {
                        let head = s.to_token_stream().to_string();
                        let head = head.trim_end_matches([';', ' ']);
                        let text = format!("{head} {{ /* private */ }}");
                        self.push(&docs, &text);
                        continue;
                    }
                    self.push(&docs, &s.to_token_stream().to_string());
                }
                syn::Item::Enum(e) if self.shows(&e.vis, &e.attrs, &e.ident) => {
                    let docs = std::mem::take(&mut e.attrs);
                    e.attrs = derives(&docs);
                    e.variants.iter_mut().for_each(|v| v.attrs.clear());
                    self.inside.extend(self.types(e.variants.to_token_stream()));
                    self.push(&docs, &e.to_token_stream().to_string());
                }
                syn::Item::Type(t) if self.shows(&t.vis, &t.attrs, &t.ident) => {
                    let docs = std::mem::take(&mut t.attrs);
                    self.inside.extend(self.types(t.ty.to_token_stream()));
                    self.push(&docs, &t.to_token_stream().to_string());
                }
                syn::Item::Const(c) if self.shows(&c.vis, &c.attrs, &c.ident) => {
                    let text = format!("pub const {}: {};", c.ident, c.ty.to_token_stream());
                    self.push(&c.attrs, &text);
                }
                syn::Item::Trait(t) if self.shows(&t.vis, &t.attrs, &t.ident) => {
                    let docs = std::mem::take(&mut t.attrs);
                    let inner = std::mem::take(&mut t.items);
                    let head = t.to_token_stream().to_string();
                    let head = squash(head.trim_end().trim_end_matches(['{', '}', ' ']));
                    let mut text = documented(&docs, "");
                    let _ = writeln!(text, "{} {{", bare(&head));
                    for item in inner {
                        let syn::TraitItem::Fn(f) = item else {
                            continue;
                        };
                        if !hidden(&f.attrs) {
                            self.inside.extend(self.types(f.sig.to_token_stream()));
                            text.push_str(&documented(&f.attrs, "    "));
                            let _ = writeln!(text, "    {};", signature(&f.sig));
                        }
                    }
                    text.push_str("}\n");
                    self.decl(text, None, TokenStream::new());
                }
                syn::Item::Impl(imp) if !hidden(&imp.attrs) => self.block(imp, made),
                syn::Item::Macro(m) if m.ident.is_none() => {
                    if let Some((text, made)) = self.macros.expand(&m.mac)
                        && let Ok(file) = syn::parse2::<syn::File>(text)
                    {
                        self.items(&file.items, Some(&made));
                    }
                }
                _ => {}
            }
        }
    }

    fn shows(&self, vis: &syn::Visibility, attrs: &[syn::Attribute], name: &syn::Ident) -> bool {
        let name = name.to_string();
        is_public(vis)
            && !hidden(attrs)
            && !UNLISTED.contains(&name.as_str())
            && (self.visible)(&name)
    }

    fn push(&mut self, docs: &[syn::Attribute], tokens: &str) {
        let text = format!("{}{}\n", documented(docs, ""), bare(&squash(tokens)));
        self.decl(text, None, TokenStream::new());
    }

    fn decl(&mut self, text: String, name: Option<String>, named: TokenStream) {
        let types = match name {
            Some(_) => self.types(named),
            // A type is there for what it is, whatever it is made of.
            None => BTreeSet::new(),
        };
        self.items.push(Shown {
            head: None,
            decls: vec![Decl { text, name, types }],
            made: None,
        });
    }

    fn types(&self, tokens: TokenStream) -> BTreeSet<String> {
        let mut names = Vec::new();
        idents(tokens, &mut names);
        names.retain(|n| self.homes.contains_key(n));
        names.into_iter().collect()
    }

    fn block(&mut self, imp: &syn::ItemImpl, made: Option<&Made>) {
        let mut of = Vec::new();
        idents(imp.self_ty.to_token_stream(), &mut of);
        of.retain(|n| n != "super");
        let listed = |n: &&String| !UNLISTED.contains(&n.as_str());
        let own = |n: &String| (self.visible)(n) && listed(&n);
        let own = of.first().is_none_or(own);
        // `collect` of a `Stream` is written beside the `Collector`.
        let others = of.first().filter(listed);
        let others = others.filter(|n| !own && self.homes.contains_key(*n));
        let ty = bare(&squash(&imp.self_ty.to_token_stream().to_string()));
        if let Some((_, path, _)) = &imp.trait_ {
            let Some(last) = path.segments.last() else {
                return;
            };
            let known = of.first().is_none_or(|n| {
                self.homes.contains_key(n) || n.starts_with(char::is_lowercase) || n == "Option"
            });
            let name = last.ident.to_string();
            if SILENT.contains(&name.as_str()) || !own && !known {
                return;
            }
            if !self.homes.contains_key(&name) && !in_std(&name) {
                return;
            }
            let mut text = bare(&squash(&path.to_token_stream().to_string()));
            for item in &imp.items {
                let syn::ImplItem::Type(t) = item else {
                    continue;
                };
                if name == "Deref" {
                    let mut names = Vec::new();
                    idents(t.ty.to_token_stream(), &mut names);
                    self.stands_on = names.into_iter().find(|n| self.homes.contains_key(n));
                }
                if t.ident == "Target" || t.ident == "Item" {
                    let is = bare(&squash(&t.ty.to_token_stream().to_string()));
                    text = format!("{text}<{} = {is}>", t.ident);
                }
            }
            let mut types = self.types(path.to_token_stream());
            types.extend(self.types(imp.self_ty.to_token_stream()));
            self.traits.push(Trait {
                of: ty,
                is: text,
                types,
            });
            return;
        }
        if !own && others.is_none() {
            return;
        }
        let mut decls = Vec::new();
        self.methods(&imp.items, &mut decls);
        for decl in &mut decls {
            decl.types.extend(others.cloned());
        }
        if decls.is_empty() {
            return;
        }
        let generics = squash(&imp.generics.to_token_stream().to_string());
        self.items.push(Shown {
            head: Some(bare(&format!("impl{generics} {ty}"))),
            decls,
            made: made.cloned(),
        });
    }

    /// The public methods, also those a macro inside the block writes.
    fn methods(&self, items: &[syn::ImplItem], decls: &mut Vec<Decl>) {
        for item in items {
            match item {
                syn::ImplItem::Fn(f)
                    if is_public(&f.vis)
                        && !hidden(&f.attrs)
                        && !UNLISTED.contains(&f.sig.ident.to_string().as_str()) =>
                {
                    let text = signature(&f.sig);
                    decls.push(Decl {
                        text: format!("{}pub {text};\n", documented(&f.attrs, "")),
                        name: Some(f.sig.ident.to_string()),
                        types: self.types(f.sig.to_token_stream()),
                    });
                }
                syn::ImplItem::Const(c) if is_public(&c.vis) && !hidden(&c.attrs) => {
                    let ty = bare(&squash(&c.ty.to_token_stream().to_string()));
                    decls.push(Decl {
                        text: format!("{}pub const {}: {ty};\n", documented(&c.attrs, ""), c.ident),
                        name: None,
                        types: self.types(c.ty.to_token_stream()),
                    });
                }
                syn::ImplItem::Macro(m) => {
                    if let Some((text, _)) = self.macros.expand(&m.mac)
                        && let Ok(block) = syn::parse2::<syn::ItemImpl>(quote_block(text))
                    {
                        self.methods(&block.items, decls);
                    }
                }
                _ => {}
            }
        }
    }

    /// The macros `jvm` gives out: `jvm::concat!`.
    fn given_macros(&mut self, items: &[syn::Item]) {
        let mut names = Vec::new();
        for item in items {
            if let syn::Item::Use(u) = item
                && !hidden(&u.attrs)
            {
                use_names(&u.tree, &mut names);
            }
        }
        for item in items {
            let syn::Item::Macro(m) = item else { continue };
            let Some(ident) = &m.ident else { continue };
            if let Some((_, name)) = names.iter().find(|(from, _)| ident == from) {
                let text = format!("{}jvm::{name}!(..);\n", documented(&m.attrs, ""));
                self.decl(text, None, TokenStream::new());
            }
        }
    }
}

/// Traits of Rust's own that say how a value can be used.
fn in_std(name: &str) -> bool {
    [
        "Default",
        "Deref",
        "Display",
        "From",
        "FromIterator",
        "IntoIterator",
        "Iterator",
        "Ord",
        "PartialEq",
        "PartialOrd",
    ]
    .contains(&name)
}

fn quote_block(items: TokenStream) -> TokenStream {
    let mut block: TokenStream = "impl X".parse().unwrap_or_default();
    block.extend([TokenTree::Group(Group::new(Delimiter::Brace, items))]);
    block
}

fn signature(sig: &syn::Signature) -> String {
    let mut sig = sig.clone();
    for input in &mut sig.inputs {
        if let syn::FnArg::Typed(arg) = input
            && let syn::Pat::Ident(name) = &mut *arg.pat
        {
            name.mutability = None;
        }
    }
    sig.inputs.pop_punct();
    bare(&squash(&sig.to_token_stream().to_string()))
}

/// The names of the runtime's own files are not paths of the crate: a
/// `super::List` there is `jvm::List`.
fn bare(text: &str) -> String {
    text.replace("super::", "")
        .replace("# [", "#[")
        .replace(" ;", ";")
}

fn documented(attrs: &[syn::Attribute], indent: &str) -> String {
    let lines = doc_lines(attrs);
    let line = |l: &String| format!("{indent}///{}\n", unlinked(l));
    lines.iter().map(line).collect()
}

/// A line of documentation with the names its links show, not their targets:
/// `of` for the one to `Path::of`.
fn unlinked(line: &str) -> String {
    let mut out = String::new();
    let mut rest = line;
    while let Some(at) = rest.find("[`") {
        let (before, link) = rest.split_at(at);
        out.push_str(before);
        let Some(end) = link.find("`]") else {
            rest = link;
            break;
        };
        out.push_str(&link[1..=end]);
        rest = &link[end + 2..];
        if let Some(target) = rest.strip_prefix('(').and_then(|r| r.find(')')) {
            rest = &rest[target + 2..];
        }
    }
    out + rest
}

fn idents(tokens: TokenStream, names: &mut Vec<String>) {
    for token in tokens {
        match token {
            TokenTree::Ident(i) => names.push(i.to_string()),
            TokenTree::Group(g) => idents(g.stream(), names),
            _ => {}
        }
    }
}

/// The macros the runtime writes its own items with: each has one rule.
#[derive(Default)]
struct Macros {
    rules: BTreeMap<String, (Vec<TokenTree>, TokenStream)>,
}

/// What the variables of a macro stand for in one call.
#[derive(Default, Clone)]
struct Bound {
    one: BTreeMap<String, TokenStream>,
    /// Of each `$(..)*`, by its first variable.
    many: BTreeMap<String, Vec<Bound>>,
}

impl Macros {
    fn read(&mut self, items: &[syn::Item]) {
        for item in items {
            let syn::Item::Macro(m) = item else { continue };
            let Some(name) = &m.ident else { continue };
            let mut groups = m.mac.tokens.clone().into_iter().filter_map(|t| match t {
                TokenTree::Group(g) => Some(g.stream()),
                _ => None,
            });
            if let (Some(takes), Some(gives), None) = (groups.next(), groups.next(), groups.next())
            {
                let takes = takes.into_iter().collect();
                self.rules.insert(name.to_string(), (takes, gives));
            }
        }
    }

    /// The items a call of a macro of the runtime writes. `None` for any
    /// other macro.
    fn expand(&self, call: &syn::Macro) -> Option<(TokenStream, Made)> {
        let name = call.path.segments.last()?.ident.to_string();
        let (takes, gives) = self.rules.get(&name)?;
        let bind = |input: ParseStream| bind(takes, input);
        let bound = bind.parse2(call.tokens.clone()).ok()?;
        let args = arguments(call.tokens.clone());
        Some((fill(gives.clone(), &bound), Made { by: name, args }))
    }
}

/// The arguments of a call, at its commas.
fn arguments(tokens: TokenStream) -> Vec<String> {
    let mut args = vec![TokenStream::new()];
    for token in tokens {
        match (&token, args.last_mut()) {
            (TokenTree::Punct(p), _) if p.as_char() == ',' => args.push(TokenStream::new()),
            (_, Some(last)) => last.extend([token]),
            _ => {}
        }
    }
    args.iter().map(|a| squash(&a.to_string())).collect()
}

/// `$name` at the start of `tokens`.
fn variable(tokens: &[TokenTree]) -> Option<String> {
    match tokens {
        [TokenTree::Punct(p), TokenTree::Ident(name), ..] if p.as_char() == '$' => {
            Some(name.to_string())
        }
        _ => None,
    }
}

/// `$(..)`, what stands between two rounds, and how many tokens it all is.
fn repeated(tokens: &[TokenTree]) -> Option<(&Group, Option<&TokenTree>, usize)> {
    let [TokenTree::Punct(p), TokenTree::Group(group), rest @ ..] = tokens else {
        return None;
    };
    let ends = |t: &TokenTree| matches!(t, TokenTree::Punct(p) if "*+?".contains(p.as_char()));
    match rest {
        _ if p.as_char() != '$' => None,
        [end, ..] if ends(end) => Some((group, None, 3)),
        [between, end, ..] if ends(end) => Some((group, Some(between), 4)),
        _ => None,
    }
}

fn bind(mut takes: &[TokenTree], input: ParseStream) -> syn::Result<Bound> {
    let mut bound = Bound::default();
    while let Some(first) = takes.first() {
        if let Some((group, between, len)) = repeated(takes) {
            let inner: Vec<TokenTree> = group.stream().into_iter().collect();
            let mut rounds = Vec::new();
            while !input.is_empty() {
                rounds.push(bind(&inner, input)?);
                if let Some(between) = between {
                    if !next_is(input, between) {
                        break;
                    }
                    input.parse::<TokenTree>()?;
                }
            }
            let mut names = Vec::new();
            idents(group.stream(), &mut names);
            bound
                .many
                .insert(names.first().cloned().unwrap_or_default(), rounds);
            takes = &takes[len..];
            continue;
        }
        if let (Some(name), [_, _, _, TokenTree::Ident(kind), ..]) = (variable(takes), takes) {
            let tokens = match kind.to_string().as_str() {
                "ident" => input.parse::<syn::Ident>()?.to_token_stream(),
                "ty" => input.parse::<syn::Type>()?.to_token_stream(),
                "expr" => input.parse::<syn::Expr>()?.to_token_stream(),
                "literal" => input.parse::<syn::Lit>()?.to_token_stream(),
                _ => input.parse::<TokenTree>()?.to_token_stream(),
            };
            bound.one.insert(name, tokens);
            takes = &takes[4..];
            continue;
        }
        match (first, input.parse::<TokenTree>()?) {
            (TokenTree::Group(takes), TokenTree::Group(given)) => {
                let inner: Vec<TokenTree> = takes.stream().into_iter().collect();
                let bind = |input: ParseStream| bind(&inner, input);
                let inside = bind.parse2(given.stream())?;
                bound.one.extend(inside.one);
                bound.many.extend(inside.many);
            }
            (takes, given) if takes.to_string() == given.to_string() => {}
            (_, given) => return Err(syn::Error::new(given.span(), "another token")),
        }
        takes = &takes[1..];
    }
    Ok(bound)
}

fn next_is(input: ParseStream, token: &TokenTree) -> bool {
    let next = input.fork().parse::<TokenTree>();
    next.is_ok_and(|next| next.to_string() == token.to_string())
}

fn fill(gives: TokenStream, bound: &Bound) -> TokenStream {
    let gives: Vec<TokenTree> = gives.into_iter().collect();
    let mut gives = &gives[..];
    let mut out = TokenStream::new();
    while let Some(first) = gives.first() {
        if let Some((group, between, len)) = repeated(gives) {
            let mut names = Vec::new();
            idents(group.stream(), &mut names);
            // The rounds around these have the variable too, one level down.
            let with = |has: &dyn Fn(&Bound) -> bool| {
                let mut all = bound.many.values();
                all.find(|rounds| rounds.iter().any(has))
            };
            let rounds = names.iter().find_map(|n| {
                with(&|b| b.one.contains_key(n)).or_else(|| with(&|b| b.many.contains_key(n)))
            });
            for (i, round) in rounds.into_iter().flatten().enumerate() {
                if let Some(between) = between.filter(|_| i > 0) {
                    out.extend([between.clone()]);
                }
                let mut inner = bound.clone();
                inner.one.extend(round.one.clone());
                inner.many.extend(round.many.clone());
                out.extend(fill(group.stream(), &inner));
            }
            gives = &gives[len..];
            continue;
        }
        if let Some(given) = variable(gives).and_then(|name| bound.one.get(&name)) {
            out.extend(given.clone());
            gives = &gives[2..];
            continue;
        }
        out.extend([match first {
            TokenTree::Group(g) => {
                let mut filled = Group::new(g.delimiter(), fill(g.stream(), bound));
                filled.set_span(g.span());
                TokenTree::Group(filled)
            }
            other => other.clone(),
        }]);
        gives = &gives[1..];
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(calls: &[(&'static str, &str, &str)], types: &[&str]) -> JavaUsed {
        let call = |(file, name, of): &(&'static str, &str, &str)| crate::skeleton::JavaFunction {
            file,
            name: name.to_string(),
            of: Some(of.to_string()).filter(|of| !of.is_empty()),
        };
        JavaUsed {
            functions: calls.iter().map(call).collect(),
            types: types.iter().map(|t| t.to_string()).collect(),
        }
    }

    fn files(outline: &str) -> Vec<&str> {
        let heads = outline.lines().filter(|l| l.starts_with("// crate::jvm"));
        heads
            .filter_map(|l| l.split_once("(src/")?.1.strip_suffix(".rs)"))
            .map(|path| path.strip_prefix("jvm/").unwrap_or(path))
            .collect()
    }

    const FIRST: [&str; 6] = [
        "jvm",
        "jvm/object",
        "jvm/objects",
        "jvm/string",
        "jvm/throw",
        "jvm/throwable",
    ];

    #[test]
    fn a_program_that_uses_nothing_sees_what_every_body_needs() {
        let outline = outline(&JavaUsed::default(), "");
        assert_eq!(files(&outline), FIRST.map(|f| f.trim_start_matches("jvm/")));
        for there in [
            "\njvm::concat!(..);\n",
            "\npub fn div<T: Int>(a: T, b: T) -> Result<T, Throwable>;\n",
            "\n#[derive(Clone)] pub struct JString { /* private */ }\n",
            "    pub fn char_at(&self, index: i32) -> Result<u16, Throwable>;\n",
            "\npub fn attempt<T>(body: impl FnOnce() -> Result<T, Throwable>) -> Result<T, Throwable>;\n",
            "\n// JString: PartialEq, PartialEq<str>, PartialEq<&str>, Ord, PartialOrd, Default, From<&str>,",
        ] {
            assert!(outline.contains(there), "{there}\n{outline}");
        }
        // Of `src/main.rs`, of the rules, of the runtime itself; and a
        // function with a type of a file that is not there.
        for not in [
            "run_main",
            "seal_mode_caps",
            "uncaught",
            "declared_as",
            "PLAIN",
            "unsupported",
            "super::",
            "[`",
            "to_char_array",
        ] {
            assert!(!outline.contains(not), "{not}\n{outline}");
        }
    }

    /// What the crate's code names is there, however it names it.
    #[test]
    fn a_name_in_the_crate_brings_its_file() {
        let said = "pub fn f(a: &jvm::Array<i32>) -> jvm::Stack<i32>;\nIt is `jvm::files::exists(&p)`, not jvm::div or jvm::nothing.";
        let outline = outline(&JavaUsed::default(), said);
        let there = files(&outline);
        for file in ["array", "stack", "list", "files", "path"] {
            assert_eq!(there.contains(&file), file != "path", "{file}: {there:?}");
        }
        // A `Stack` is a `List`, and `Path` is not there.
        assert!(
            outline.contains("// Stack<T>: std::ops::Deref<Target = List<T>>"),
            "{outline}"
        );
        assert!(
            outline.contains("// crate::jvm::files (src/jvm/files.rs)\n\n"),
            "{outline}"
        );
        assert!(
            outline.contains("    pub fn to_char_array(&self) -> Array<u16>;\n"),
            "{outline}"
        );
    }

    /// The types a function takes and gives come with it when the program
    /// calls it, and it is left out when it does not.
    #[test]
    fn a_called_function_brings_its_types() {
        let list = |calls: &[(&'static str, &str, &str)]| outline(&of(calls, &["List"]), "");
        let without = list(&[("list", "size", "List")]);
        assert!(!without.contains("Stream"), "{without}");
        assert!(
            without.contains("    pub fn size(&self) -> i32;\n"),
            "{without}"
        );
        let with = list(&[("list", "stream", "List")]);
        assert!(
            with.contains("    pub fn stream(&self) -> Stream<'static, T>;\n"),
            "{with}"
        );
        assert!(files(&with).contains(&"stream"));
        assert!(!files(&with).contains(&"int_stream"), "{:?}", files(&with));
        // `ArrayList` has only the constructors: the function is a list's,
        // and a `LinkedList` has it from there.
        for of in ["List", "LinkedList"] {
            let with = list(&[("array_list", "stream", of)]);
            assert!(files(&with).contains(&"stream"), "{of}: {:?}", files(&with));
        }
    }

    /// `PrintWriter::new(w)` takes what becomes a `PrintTarget`.
    #[test]
    fn a_type_brings_what_it_shows_inside() {
        let call = ("print_writer", "new", "PrintWriter");
        let outline = outline(&of(&[call], &["PrintWriter"]), "");
        let there = files(&outline);
        for file in ["writer", "output_stream"] {
            assert!(there.contains(&file), "{file}: {there:?}");
        }
        assert!(
            outline.contains("pub enum PrintTarget { Writer(Writer), Stream(OutputStream), }"),
            "{outline}"
        );
        // `BufferedWriter` and the others are of files that are not there.
        assert!(
            outline
                .contains("// PrintTarget: From<Writer>, From<PrintWriter>, From<OutputStream>\n"),
            "{outline}"
        );
    }

    /// One macro writes the methods of every collection: they are there once.
    #[test]
    fn what_a_macro_writes_for_many_types_is_there_once() {
        let outline_of = |types: &[&str]| outline(&of(&[], types), "");
        let size = "    pub fn size(&self) -> i32;\n";
        let set = outline_of(&["Set"]);
        assert!(set.contains("\nimpl<T: Object> Set<T> {\n"), "{set}");
        assert_eq!(set.matches(size).count(), 1, "{set}");
        let both = outline_of(&["Set", "List", "Queue"]);
        assert_eq!(both.matches(size).count(), 1, "{both}");
        assert!(
            both.contains("\n// Set has the same methods as List above.\n"),
            "{both}"
        );
        assert!(
            both.contains("\n// Queue has the same methods as List above.\n"),
            "{both}"
        );
        // The types that differ are said.
        let streams = outline_of(&["IntStream", "LongStream"]);
        assert!(
            streams.contains(
                "\n// LongStream has the same methods as IntStream above, with i64 for i32"
            ),
            "{streams}"
        );
        // The methods a macro writes inside a block of a type.
        assert!(outline_of(&["Deque"]).contains("    pub fn poll_first(&self) -> Option<T>;\n"));
    }

    /// Every macro of the runtime can be read, or a type would lack its
    /// methods here and nobody would know.
    #[test]
    fn every_call_of_a_macro_of_the_runtime_is_written_out() {
        fn has_variable(tokens: TokenStream) -> bool {
            tokens.into_iter().any(|t| match t {
                TokenTree::Group(g) => has_variable(g.stream()),
                TokenTree::Punct(p) => p.as_char() == '$',
                _ => false,
            })
        }
        struct Calls<'m>(&'m Macros, Vec<String>);
        impl<'a> syn::visit::Visit<'a> for Calls<'_> {
            fn visit_macro(&mut self, call: &'a syn::Macro) {
                let name = call.path.segments.last().unwrap().ident.to_string();
                if self.0.rules.contains_key(&name) {
                    let Some((written, _)) = self.0.expand(call) else {
                        panic!("{name}! {}", call.tokens);
                    };
                    assert!(!has_variable(written), "{name}! {}", call.tokens);
                    self.1.push(name);
                }
            }
        }
        let files: Vec<syn::File> = RUNTIME_JVM
            .iter()
            .map(|(_, text)| syn::parse_file(text).unwrap())
            .collect();
        let mut macros = Macros::default();
        files.iter().for_each(|f| macros.read(&f.items));
        let mut calls = Calls(&macros, Vec::new());
        for file in &files {
            syn::visit::visit_file(&mut calls, file);
        }
        for name in [
            "collection_handle",
            "queue_methods",
            "number_stream",
            "initial",
        ] {
            assert!(calls.1.iter().any(|n| n == name), "{name}");
        }
    }

    /// Issue #344: a program that uses any one member of the JDK sees the
    /// function for it, and nothing it sees names a type that is not there.
    #[test]
    fn every_member_of_the_jdk_is_in_the_outline_of_its_program() {
        let runtime = runtime();
        let members = crate::skeleton::of_each_java_member();
        assert!(members.len() > 500, "{}", members.len());
        let mut wrong = Vec::new();
        for (member, used) in &members {
            let outline = outline(used, "");
            let there: BTreeSet<&str> = files(&outline).into_iter().collect();
            let code: Vec<&str> = outline
                .lines()
                .filter(|l| !l.trim_start().starts_with("//"))
                .collect();
            let part = |c: char| c.is_alphanumeric() || c == '_';
            let words = code.iter().flat_map(|l| l.split(|c| !part(c)));
            let names: BTreeSet<&str> = words.collect();
            for function in &used.functions {
                if !names.contains(function.name.as_str()) {
                    wrong.push(format!("{member}: no {}", function.name));
                }
            }
            let lost = |n: &&&str| runtime.homes.get(**n).is_some_and(|h| !there.contains(h));
            wrong.extend(names.iter().filter(lost).map(|n| format!("{member}: {n}")));
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }

    /// A body may call what changes a file under the name in the outline.
    /// `rt_open_path` is of the private `disk`: only the runtime calls it.
    #[test]
    fn what_changes_files_is_there_and_what_is_inside_is_not() {
        let mut all = JavaUsed::default();
        for (_, used) in crate::skeleton::of_each_java_member() {
            all.functions.extend(used.functions);
            all.types.extend(used.types);
        }
        let outline = outline(
            &all,
            "static ALL: jvm::Constants<i32> = jvm::Constants::new();",
        );
        for name in crate::skeleton::RUNTIME_JVM_WRITES {
            let is_there = outline.contains(&format!("pub fn {name}("))
                || outline.contains(&format!("pub fn {name}<"));
            assert_eq!(is_there, *name != "rt_open_path", "{name}");
        }
        for name in UNLISTED {
            let word = |c: char| !c.is_alphanumeric() && c != '_';
            let mut names = outline
                .lines()
                .filter(|l| !l.trim_start().starts_with("//"));
            assert!(!names.any(|l| l.split(word).any(|w| w == *name)), "{name}");
        }
        assert!(!outline.contains("rt_open_path"));
    }

    /// `for (Path name : p)` and `EnumSet.of(a)`, whose value is a `Set`.
    #[test]
    fn the_names_of_a_path_and_the_makers_of_an_enum_set_are_there() {
        let path = outline(&of(&[("path", "iterator", "Path")], &["Path"]), "");
        for line in [
            "    pub fn iterator(&self) -> Iterator<Path>;\n",
            "    pub fn for_each(&self, action: impl FnMut(Path) -> Result<(), Throwable>) -> Result<(), Throwable>;\n",
            "// &Path, Path: IntoIterator<Item = Path>\n",
        ] {
            assert!(path.contains(line), "{line}\n{path}");
        }
        // `copyOf` takes a `Collection`, which only a program that calls it
        // sees.
        let copy =
            "    pub fn copy_of<E: Enum>(c: &impl ToCollection<E>) -> Result<Set<E>, Throwable>;\n";
        for (name, copies) in [("of", false), ("copy_of", true)] {
            let set = outline(&of(&[("enum_set", name, "Set")], &["Set"]), "");
            for line in [
                "pub struct EnumSet;\n",
                "    pub fn of<E: Enum>(elements: impl IntoIterator<Item = E>) -> Set<E>;\n",
            ] {
                assert!(set.contains(line), "{line}\n{set}");
            }
            assert_eq!(set.contains(copy), copies, "{name}\n{set}");
        }
    }

    #[test]
    fn a_link_of_the_documentation_is_its_name() {
        for (line, shown) in [
            (
                " As in [`of`](Path::of), [`Self::at`].",
                " As in `of`, `Self::at`.",
            ),
            (" `Path::of(\"a\", &[`", " `Path::of(\"a\", &[`"),
            (
                " [`new`](Throwable::new) (a [`Writer`])",
                " `new` (a `Writer`)",
            ),
            (" `x[0]` (or none)", " `x[0]` (or none)"),
        ] {
            assert_eq!(unlinked(line), shown);
        }
    }

    /// What the fixed text tells a model to write is there to be called.
    #[test]
    fn the_names_in_the_system_prompt_are_in_the_runtime() {
        let runtime = runtime();
        let all = JavaUsed {
            functions: BTreeSet::new(),
            types: runtime.homes.keys().cloned().collect(),
        };
        let stems = runtime.files.iter().map(|f| format!("jvm::{} ", f.stem));
        let whole = outline(&all, &stems.collect::<String>());
        let text = crate::fill::prompt::SYSTEM_JAVA;
        let part = |c: char| c.is_alphanumeric() || c == '_';
        let mut seen = 0;
        for after in text.split("jvm::").skip(1) {
            let end = after.find(|c| !part(c) && c != ':').unwrap();
            // The colon of the sentence is no part of the name.
            let end = after[..end].trim_end_matches(':').len();
            let path: Vec<&str> = after[..end].split("::").filter(|p| !p.is_empty()).collect();
            let name = path.last().unwrap();
            let there = if after[end..].starts_with('!') {
                whole.contains(&format!("jvm::{name}!(..);\n"))
            } else {
                let kinds = ["fn", "struct", "enum", "type", "trait"];
                let item = |kind| {
                    let start = format!("pub {kind} {name}");
                    let next = |(at, _): (usize, &str)| whole[at + start.len()..].chars().next();
                    whole
                        .match_indices(&start)
                        .any(|m| next(m).is_some_and(|c| !part(c)))
                };
                kinds.into_iter().any(item)
            };
            assert!(there, "jvm::{}", &after[..end]);
            seen += 1;
        }
        assert!(seen > 30, "{seen}");
        // The names of what makes a file, also where the text has no path.
        for name in text
            .split(|c| !part(c))
            .filter(|n| n.starts_with("rt_") && *n != "rt_")
        {
            assert!(whole.contains(&format!("pub fn {name}")), "{name}");
        }
    }
}
