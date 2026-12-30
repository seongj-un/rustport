//! What the program asks of the JDK and the runtime does not have or cannot
//! tell, with its place in the sources.

use std::cell::OnceCell;
use std::collections::{BTreeMap, BTreeSet};

use crate::ir::{self, Import, JvmKind, LibraryUse, Module, Program, Type, Unsupported};

use super::decls::{Decls, Form, Id};
use super::library;
use super::source::{Kind, Token};

pub(super) fn outside(program: &Program, decls: &Decls) -> Vec<Unsupported> {
    let mut found = Vec::new();
    let mut told = BTreeSet::new();
    for LibraryUse {
        member,
        file,
        line,
        regex,
    } in &program.library_uses
    {
        // The runtime has no regular expressions, and its `split` takes the
        // patterns that are none.
        let split = member.starts_with("java.lang.String.split(");
        let reason = match regex {
            Some(regex) if split && !library::is_fixed_text(regex) => {
                format!("the JVM runtime has no String.split with the pattern {regex:?}")
            }
            _ if !library::has(member) && told.insert(member) => {
                format!("the JVM runtime has no {member}")
            }
            _ => continue,
        };
        found.push(in_file(decls, file, *line, reason));
    }
    // A member without a place stops too.
    for member in &program.library_calls {
        if !library::has(member)
            && told.insert(member)
            && let Some(id) = decls.ids().next()
        {
            let reason = format!("the JVM runtime has no {member}");
            found.push(at(decls, id, decls[id].line(), reason));
        }
    }
    found.extend(kept_by_the_jdk(decls));
    let asking = Asking::new(program, decls);
    if let Some(reason) = asking.mixed_arrays() {
        let deep = |u: &&LibraryUse| u.member.starts_with("java.util.Arrays.deepEquals(");
        for LibraryUse { file, line, .. } in program.library_uses.iter().filter(deep) {
            let reason = format!("Arrays.deepEquals with {reason}");
            found.push(in_file(decls, file, *line, reason));
        }
    }
    let steady = Steady::of(program, decls);
    let fills = |member: &String| member.ends_with(".toArray(Object[])");
    let fills = program.library_calls.iter().any(fills);
    for (id, code) in decls.ids().zip(asking.code()) {
        found.extend(asking.asked(id, &code));
        let fields = decls[id].fields().into_iter().chain(decls[id].statics());
        let fields: BTreeSet<&str> = fields.map(|f| f.name.as_str()).collect();
        let filled = filled_arrays(&code, &fields, &steady).into_iter();
        for line in filled.filter(|_| fills) {
            let reason = "toArray with an array that may be longer than the collection: the JVM runtime gives a new one";
            found.push(at(decls, id, line, reason.into()));
        }
    }
    found
}

/// The classes of the JDK that an exception or an enum can be below, each with
/// the methods that an interface can have a default one for and how many
/// parameters those have. The other classes there have no more of them:
/// `tests/skeleton_java.rs` asks the JDK.
const KEPT: &[(&str, &[(&str, usize)])] = &[
    (
        "java.lang.Throwable",
        &[
            ("addSuppressed", 1),
            ("fillInStackTrace", 0),
            ("getCause", 0),
            ("getLocalizedMessage", 0),
            ("getMessage", 0),
            ("getStackTrace", 0),
            ("getSuppressed", 0),
            ("initCause", 1),
            ("printStackTrace", 0),
            ("printStackTrace", 1),
            ("setStackTrace", 1),
        ],
    ),
    (
        "java.nio.file.FileSystemException",
        &[("getFile", 0), ("getOtherFile", 0), ("getReason", 0)],
    ),
    (
        "java.lang.Enum",
        &[
            ("compareTo", 1),
            ("describeConstable", 0),
            ("getDeclaringClass", 0),
            ("name", 0),
            ("ordinal", 0),
        ],
    ),
];

/// The exceptions and enums with a default method of an interface that their
/// class in the JDK has too. A method of a class comes first in Java, and that
/// class is none of the program's: `implementation` finds the default one.
fn kept_by_the_jdk(decls: &Decls) -> Vec<Unsupported> {
    let mut found = Vec::new();
    for id in decls.ids() {
        let is_below = |up: &str| match decls[id].form {
            Form::Exception => {
                let class = decls[id].class();
                class.is_some_and(|c| c.error_chain.iter().any(|e| e == up))
            }
            Form::Enum => up == "java.lang.Enum",
            _ => false,
        };
        let told = decls.superclass(id).map(|up| decls.above(up));
        let told = told.unwrap_or_default();
        for up in decls.above(id).into_iter().filter(|up| !told.contains(up)) {
            if decls[up].jvm.kind != JvmKind::Interface {
                continue;
            }
            for (i, m) in decls[up].methods.iter().enumerate() {
                let params = m.func.map_or(0, |f| f.params.len());
                let has = |(class, methods): &&(&str, &[(&str, usize)])| {
                    methods.contains(&(m.java, params)) && is_below(class)
                };
                if let Some((class, _)) = KEPT.iter().find(has)
                    && decls.implementation(id, m.group) == Some((up, i))
                {
                    let reason = format!(
                        "the default {} of {}, which {} has from {class}",
                        m.signature, decls[up].name, decls[id].name
                    );
                    found.push(at(decls, id, decls[id].line(), reason));
                }
            }
        }
    }
    found
}

fn at(decls: &Decls, id: Id, line: u32, construct: String) -> Unsupported {
    in_file(decls, decls[id].file, line, construct)
}

pub(super) fn in_file(decls: &Decls, file: &str, line: u32, construct: String) -> Unsupported {
    let there = |id: &Id| {
        let span = &decls[*id].snippet().span;
        decls[*id].file == file && (span.line..=span.end_line).contains(&line)
    };
    let excerpt = decls.ids().find(there).map(|id| decls[id].excerpt(line));
    Unsupported {
        file: file.to_string(),
        line,
        column: 1,
        construct,
        excerpt: excerpt.unwrap_or_default(),
    }
}

/// What the names in the code are.
struct Asking<'a, 'p> {
    decls: &'a Decls<'p>,
    modules: BTreeMap<&'p str, &'p Module>,
    /// The types of the program by their names with the package, and those in
    /// each of them by their own. Methods can have some of one name.
    whole: BTreeMap<String, Id>,
    inside: BTreeMap<(Id, &'p str), Vec<Id>>,
    type_params: BTreeSet<&'p str>,
    /// The `[]` that a variable of each name has at least.
    arrays: BTreeMap<&'p str, usize>,
    /// The types like `Integer` that the program has arrays of, and those
    /// like `int`.
    boxes: BTreeSet<&'static str>,
    numbers: BTreeSet<&'static str>,
    /// It asks a collection or a stream for an `Object[]`, which is an array
    /// of what is in it here.
    has_to_array: bool,
}

impl<'a, 'p> Asking<'a, 'p> {
    fn new(program: &'p Program, decls: &'a Decls<'p>) -> Asking<'a, 'p> {
        let modules = program.modules.iter().map(|m| (m.file.as_str(), m));
        let mut asking = Asking {
            decls,
            modules: modules.collect(),
            whole: BTreeMap::new(),
            inside: BTreeMap::new(),
            type_params: BTreeSet::new(),
            arrays: declared(decls),
            boxes: BTreeSet::new(),
            numbers: numbers_of(&program.library_calls),
            has_to_array: program.library_calls.iter().any(|m| gives_objects(m)),
        };
        for id in decls.ids() {
            let decl = &decls[id];
            let whole = asking.with_package(id, decl.name);
            asking.whole.insert(whole, id);
            if let (Some(outer), Some(name)) = (asking.outer(id), decl.simple()) {
                asking.inside.entry((outer, name)).or_default().push(id);
            }
            let methods = decl.methods.iter().filter_map(|m| m.func);
            let functions = methods.chain(&decl.jvm.constructors);
            let params = functions.flat_map(|f| &f.type_params);
            let params = params.chain(decl.type_params());
            asking.type_params.extend(params.map(String::as_str));
        }
        // `Integer[]` in a statement, and in what a type says it has.
        for tokens in decls.ids().map(|id| &decls[id].tokens) {
            for (i, t) in tokens.iter().enumerate() {
                // `T[]` can be one of any of them.
                let any = asking.type_params.contains(t.text);
                let named = |of: &&&str| any || **of == t.text;
                let mut boxes = BOXES.iter().filter(named).peekable();
                let number = PRIMITIVES.iter().find(|p| **p == t.text);
                if (boxes.peek().is_some() || number.is_some()) && has_arrays(&tokens[i + 1..]) {
                    asking.boxes.extend(boxes);
                    asking.numbers.extend(number);
                }
            }
        }
        for id in decls.ids() {
            ir::each_type(decls[id].item, &mut |ty| {
                if let Type::JvmArray { element } = ty {
                    asking.boxes.extend(boxed(element));
                    asking.numbers.extend(primitive(element));
                }
            });
        }
        asking
    }

    /// The words of each type without those of the types in it, which its
    /// source has too: Java looks for the names in them from there.
    fn code(&self) -> Vec<Vec<Token<'p>>> {
        let mut inner: BTreeMap<Id, Vec<Id>> = BTreeMap::new();
        for id in self.decls.ids() {
            if let Some(outer) = self.outer(id) {
                inner.entry(outer).or_default().push(id);
            }
        }
        let code = self.decls.ids().map(|id| {
            let mut inner = inner.remove(&id).unwrap_or_default();
            inner.sort_by_key(|id| {
                let span = &self.decls[*id].snippet().span;
                (span.line, span.column)
            });
            let mut rest = &self.decls[id].tokens[..];
            let mut code = Vec::new();
            for within in inner.into_iter().map(|id| &self.decls[id].tokens) {
                let mut places = rest.windows(within.len().max(1));
                if let Some(at) = places.position(|there| there == within) {
                    code.extend(&rest[..at]);
                    rest = &rest[at + within.len()..];
                }
            }
            code.extend(rest);
            code
        });
        code.collect()
    }

    /// `o instanceof ArrayList`, `(LinkedList<String>) o` and `case Runnable
    /// r`, where the runtime cannot tell what the object is. It knows the one
    /// Rust type of an object. That is not the class that Java looks at for a
    /// list, a set or a map, which are a `List`, a `Set` or a `Map` whatever
    /// made them, and it says nothing of the interfaces of the JDK and of the
    /// arrays that the object also is.
    fn asked(&self, id: Id, tokens: &[Token]) -> Vec<Unsupported> {
        let mut found = Vec::new();
        for (i, t) in tokens.iter().enumerate() {
            let word = match t.text {
                "instanceof" => "instanceof",
                "case" => "a case of",
                "(" => "a cast to",
                _ => continue,
            };
            let from = i + 1 + usize::from(tokens.get(i + 1).is_some_and(|t| t.is("final")));
            let Some((name, end)) = type_name(&tokens[from..]) else {
                continue;
            };
            let after = &tokens[from + end..];
            let arrays = array_marks(after);
            let reasons = if word == "a cast to" {
                let is_type = after.get(2 * arrays).is_some_and(|t| t.is(")"));
                let value = after.get(2 * arrays + 1..).filter(|_| is_type);
                let reason = value.and_then(|value| match arrays {
                    0 => self.wrong_cast(id, &name, value),
                    _ if self.is_array(value) => None,
                    // One with other elements stops the program there.
                    1 if self.is_object(id, &name) => None,
                    _ => self.untold_array(&name, arrays),
                });
                reason.map(|r| (t.line, r)).into_iter().collect()
            } else if after.first().is_some_and(|t| t.is("(")) {
                self.parts(id, &name, after)
            } else {
                let binds = |n: &Token| n.kind == Kind::Word && !n.is("when");
                let is_type = arrays > 0 || after.first().is_some_and(binds);
                let reason = match arrays {
                    _ if word != "instanceof" && !is_type => None,
                    0 => self.untold(id, &name),
                    _ => self.untold_array(&name, arrays),
                };
                reason.map(|r| (t.line, r)).into_iter().collect()
            };
            for (line, reason) in reasons {
                found.push(at(self.decls, id, line, format!("{word} {reason}")));
            }
        }
        found
    }

    /// Why the patterns in `Box(ArrayList<?> a, Box(var b))` cannot be
    /// written, each with its line; `tokens` starts with the parenthesis. One
    /// of the type that the record says is there asks nothing.
    fn parts(&self, id: Id, record: &str, tokens: &[Token]) -> Vec<(u32, String)> {
        let mut found = Vec::new();
        // The records around, and the place in the last one.
        let mut around = vec![(self.fields(id, record), 0)];
        let mut at = 1;
        while let (Some(t), Some((fields, place))) = (tokens.get(at), around.last_mut()) {
            match t.text {
                "," => *place += 1,
                ")" => {
                    around.pop();
                }
                "final" => {}
                _ => {
                    let Some((name, end)) = type_name(&tokens[at..]) else {
                        break;
                    };
                    let after = &tokens[at + end..];
                    let arrays = array_marks(after);
                    at += end + 2 * arrays;
                    if tokens.get(at).is_some_and(|t| t.is("(")) {
                        around.push((self.fields(id, &name), 0));
                    } else if name != "var" && name != "_" {
                        let there = fields.get(*place).copied();
                        let is_there = there.is_some_and(|ty| self.is_type(id, ty, &name, arrays));
                        let reason = match arrays {
                            _ if is_there => None,
                            0 => self.untold(id, &name),
                            _ => self.untold_array(&name, arrays),
                        };
                        found.extend(reason.map(|r| (t.line, r)));
                    }
                }
            }
            at += 1;
        }
        found
    }

    /// The types of what a record of the program has; none when the name can
    /// be more than one.
    fn fields(&self, id: Id, record: &str) -> Vec<&'p Type> {
        let Some(record) = self.own(id, record) else {
            return Vec::new();
        };
        let decl = &self.decls[record];
        let same = |outer: Id| self.inside.get(&(outer, decl.simple()?)).map(Vec::len);
        if self.outer(record).and_then(same) > Some(1) {
            return Vec::new();
        }
        decl.fields().into_iter().map(|f| &f.ty).collect()
    }

    /// Whether `ty` is what `name` with `arrays` times `[]` is in the code of
    /// `id`, but for its type arguments.
    fn is_type(&self, id: Id, ty: &Type, name: &str, arrays: usize) -> bool {
        match ty {
            Type::JvmNullable { target } => self.is_type(id, target, name, arrays),
            Type::JvmArray { element } => arrays > 0 && self.is_type(id, element, name, arrays - 1),
            _ if arrays > 0 => false,
            Type::Runtime { name: java, .. } => {
                library::java_type(name) == Some(java) && !self.shadowed(id, name, java)
            }
            Type::String => matches!(name, "String" | "java.lang.String"),
            Type::Named { file, name: of, .. } => {
                let own = self.own(id, name);
                own.is_some() && own == self.decls.find(file, of)
            }
            _ => primitive(ty) == Some(name),
        }
    }
}

const COLLECTIONS: &str = "the JVM runtime tells List, Set and Map only";
const OTHERS: &str = "the JVM runtime cannot tell whether an object is one";

fn is_told(java: &str) -> bool {
    matches!(java, "java.util.List" | "java.util.Set" | "java.util.Map")
}

impl Asking<'_, '_> {
    /// Why `(name) value` cannot be written.
    fn wrong_cast(&self, id: Id, name: &str, value: &[Token]) -> Option<String> {
        let first = value.first()?;
        if !first.is("(") && !matches!(first.kind, Kind::Word | Kind::Text) {
            return None;
        }
        let java = library::java_type(name).filter(|j| !self.shadowed(id, name, j))?;
        let reason = match library::is_function(java) {
            // `(Comparator<String>) (a, b) -> 0` says what a lambda is.
            true if is_lambda(value) => return None,
            true => OTHERS,
            false if is_told(java) || library::is_exact(java) => return None,
            false if library::has_parameters(java) => COLLECTIONS,
            false => OTHERS,
        };
        Some(format!("{java}: {reason}"))
    }

    /// Why nothing can say whether an object is a `name`.
    fn untold(&self, id: Id, name: &str) -> Option<String> {
        let Some(java) = library::java_type(name) else {
            let own = self.own(id, name).is_some();
            let error = name.ends_with("Exception") || name.ends_with("Error");
            let known = own || error || is_primitive(name) || self.type_params.contains(name);
            return (!known).then(|| format!("{name}: {OTHERS}"));
        };
        if self.shadowed(id, name, java) || is_told(java) || library::is_exact(java) {
            return None;
        }
        let collection = library::has_parameters(java) && !library::is_function(java);
        let reason = if collection { COLLECTIONS } else { OTHERS };
        Some(format!("{java}: {reason}"))
    }

    /// The same for an array. `Object[]` is every array of objects. `int[]` is
    /// no other array, but the runtime has the same type for `Integer[]`.
    fn untold_array(&self, name: &str, marks: usize) -> Option<String> {
        let boxed = box_of(name).filter(|_| marks == 1);
        let reason = match boxed {
            None => OTHERS.to_string(),
            Some(boxed) if self.boxes.contains(boxed) => {
                format!("the JVM runtime cannot tell one from a {boxed}[], which the program has")
            }
            Some(boxed) if self.has_to_array => {
                format!(
                    "the JVM runtime cannot tell one from the Object[] with each {boxed} that toArray() gives"
                )
            }
            Some(_) => return None,
        };
        Some(format!("{name}{}: {reason}", "[]".repeat(marks)))
    }

    /// Why nothing says whether two arrays have elements of one type: the
    /// program has an `int[]` and what the runtime cannot tell from one.
    fn mixed_arrays(&self) -> Option<String> {
        let mut numbers = self.numbers.iter();
        numbers.find_map(|number| self.untold_array(number, 1))
    }

    fn is_object(&self, id: Id, name: &str) -> bool {
        let java = library::java_type(name);
        java == Some("java.lang.Object") && !self.shadowed(id, name, "java.lang.Object")
    }

    /// Whether the value that `tokens` starts with has the type of an array in
    /// Java too, so that a cast of it asks no object what it is: `new Node[n]`,
    /// `items.clone()`, `list.toArray(..)`, `null`. A name is one when every
    /// variable of the program with that name is.
    fn is_array(&self, tokens: &[Token]) -> bool {
        let open = tokens.iter().take_while(|t| t.is("(")).count();
        let tokens = &tokens[open..];
        // `(a == b ? c : d)` is not its first name.
        let whole = |end: usize| open == 0 || tokens.get(end).is_some_and(|t| t.is(")"));
        match tokens.first() {
            Some(t) if t.is("null") => return whole(1),
            Some(t) if t.is("new") => {
                let made = type_name(&tokens[1..]);
                return made.is_some_and(|(_, end)| tokens.get(end + 1).is_some_and(|t| t.is("[")));
            }
            _ => {}
        }
        // `a.b(..).c[0]`: each name, whether it is called, and its indexes.
        let mut chain: Vec<(&str, bool, usize)> = Vec::new();
        let mut at = 0;
        while let Some(t) = tokens.get(at) {
            match (t.text, chain.last_mut()) {
                ("(", Some(last)) => last.1 = true,
                ("[", Some(last)) => last.2 += 1,
                (".", Some(_)) => {
                    at += 1;
                    continue;
                }
                _ if t.kind == Kind::Word && (at == 0 || tokens[at - 1].is(".")) => {
                    chain.push((t.text, false, 0));
                    at += 1;
                    continue;
                }
                _ => break,
            }
            let mut depth = 0;
            at += tokens[at..]
                .iter()
                .position(|t| {
                    match t.text {
                        "(" | "[" | "{" => depth += 1,
                        ")" | "]" | "}" => depth -= 1,
                        _ => {}
                    }
                    depth == 0
                })
                .map_or(tokens.len(), |end| end + 1);
        }
        if !whole(at) {
            return false;
        }
        if chain.len() > 1 {
            chain.pop_if(|last| *last == ("clone", true, 0));
        }
        let Some((name, called, indexes)) = chain.pop() else {
            return false;
        };
        if called {
            let of_arrays = chain.last().is_some_and(|before| before.0 == "Arrays");
            let copied = matches!(name, "copyOf" | "copyOfRange") && of_arrays;
            return indexes == 0 && (copied || name == "toArray");
        }
        self.arrays.get(name).is_some_and(|marks| *marks > indexes)
    }

    /// Whether `name` in the code of `id` is a type of the program and not the
    /// JDK's `java`.
    fn shadowed(&self, id: Id, name: &str, java: &str) -> bool {
        name != java && self.own(id, name).is_some()
    }

    /// The type of the program that `name` is in the code of `id`, looked for
    /// where Java does: around it and above those, in the imports of one
    /// name, in the package, and in the imports of all names.
    fn own(&self, id: Id, name: &str) -> Option<Id> {
        let inside = |outer: Id, name: &str| {
            let mut of = std::iter::once(outer).chain(self.decls.above(outer));
            of.find_map(|outer| self.inside.get(&(outer, name))?.first().copied())
        };
        let mut parts = name.split('.');
        let first = parts.next()?;
        let mut around = std::iter::successors(Some(id), |id| self.outer(*id));
        let near = around.find_map(|outer| {
            let itself = self.decls[outer].simple() == Some(first);
            itself.then_some(outer).or_else(|| inside(outer, first))
        });
        let far = || {
            let module = self.modules.get(self.decls[id].file)?;
            let imports = module.imports.iter();
            let is_one = |i: &&Import| i.names.iter().any(|n| n.alias == first);
            let of = |i: &Import| self.whole.get(&format!("{}.{first}", i.from)).copied();
            if let Some(import) = imports.clone().find(is_one) {
                return self.whole.get(&import.from).copied().or_else(|| of(import));
            }
            let beside = self.whole.get(&self.with_package(id, first)).copied();
            beside.or_else(|| imports.filter(|i| i.names.is_empty()).find_map(of))
        };
        match near.or_else(far) {
            Some(found) => parts.try_fold(found, inside),
            // `shop.stock.Item`.
            None => self.whole.get(name).copied().filter(|_| name.contains('.')),
        }
    }

    /// The type that one is written in.
    fn outer(&self, id: Id) -> Option<Id> {
        let outer = self.decls[id].jvm.outer.as_ref()?;
        self.decls.find(&outer.file, &outer.name)
    }

    /// `name` as a type of the package of `id`.
    fn with_package(&self, id: Id, name: &str) -> String {
        let module = self.modules.get(self.decls[id].file);
        match module.and_then(|m| m.package.as_ref()) {
            Some(package) => format!("{}.{name}", package.path),
            None => name.to_string(),
        }
    }
}

/// How many `[]` `tokens` starts with.
fn array_marks(tokens: &[Token]) -> usize {
    let (pairs, _) = tokens.as_chunks::<2>();
    let marks = pairs.iter().take_while(|p| p[0].is("[") && p[1].is("]"));
    marks.count()
}

/// Whether what follows the name of a type makes an array of it: `Integer[]
/// a`, `Integer... a`, `Integer a, b[]`.
fn has_arrays(after: &[Token]) -> bool {
    match after {
        [a, ..] if a.is("[") => return true,
        [a, b, ..] if a.is(".") && b.is(".") => return true,
        [a, b, ..] if a.kind == Kind::Word && !b.is("(") => {}
        _ => return false,
    }
    let (mut depth, mut has_value) = (0, false);
    for (i, t) in after.iter().enumerate() {
        let before = i.checked_sub(1).map(|i| &after[i]);
        match t.text {
            "=" => has_value = true,
            // `case Integer i -> { .. }`: no part of a value.
            "{" if depth == 0 && !has_value => return false,
            "(" | "[" | "{" => depth += 1,
            ")" | "]" | "}" if depth == 0 => return false,
            ")" | "]" | "}" => depth -= 1,
            ";" if depth == 0 => return false,
            // `Integer a, int[] b` has the type of the next one there.
            _ if depth == 0 && t.kind == Kind::Word && before.is_none_or(|b| b.is(",")) => {
                let marks = array_marks(&after[i + 1..]);
                let next = after.get(i + 1 + 2 * marks);
                if marks > 0 && next.is_none_or(|t| t.kind != Kind::Word) {
                    return true;
                }
            }
            _ => {}
        }
    }
    false
}

/// How many `[]` the types of the variables of each name have, at each place
/// that declares one: the fewest.
fn declared<'p>(decls: &Decls<'p>) -> BTreeMap<&'p str, usize> {
    let mut found = BTreeMap::new();
    for id in decls.ids() {
        for variable in declarations(&decls[id].tokens) {
            let fewest = found.entry(variable.name).or_insert(variable.marks);
            *fewest = variable.marks.min(*fewest);
        }
    }
    found
}

/// A variable at a place that declares it.
struct Variable<'p> {
    name: &'p str,
    /// How many `[]` it has.
    marks: usize,
    /// How many brackets the place is in: one for a field, that of its type.
    depth: usize,
}

/// A statement, or what is in a pair of brackets.
#[derive(Clone, Copy, Default)]
struct Statement {
    /// The `[]` of the type that its variables have.
    marks: Option<usize>,
    /// It is in the value of a variable, where a pattern can have a type too.
    in_a_value: bool,
}

/// The variables with a type that `tokens` declares.
fn declarations<'p>(tokens: &[Token<'p>]) -> Vec<Variable<'p>> {
    const BEFORE_A_VALUE: &[&str] = &[
        "return",
        "new",
        "else",
        "case",
        "throw",
        "assert",
        "yield",
        "instanceof",
        "do",
    ];
    let mut found = Vec::new();
    let mut statements = vec![Statement::default()];
    for (i, t) in tokens.iter().enumerate() {
        let depth = statements.len() - 1;
        let there = &mut statements[depth];
        match t.text {
            "=" => there.in_a_value = true,
            "," => there.in_a_value = false,
            ";" => *there = Statement::default(),
            "(" | "[" | "{" => statements.push(Statement::default()),
            ")" | "]" | "}" if depth > 0 => _ = statements.pop(),
            _ => {}
        }
        let (mut before, after) = (&tokens[..i], &tokens[i + 1..]);
        if t.kind != Kind::Word || after.first().is_some_and(|t| t.is("(")) {
            continue;
        }
        let there = &mut statements[depth];
        let own = array_marks(after);
        let mut declares = |marks: usize| {
            found.push(Variable {
                name: t.text,
                marks: marks + own,
                depth,
            });
        };
        // `List<String> first = all, second = first`.
        if let Some(marks) = there.marks
            && before.last().is_some_and(|t| t.is(","))
        {
            match &after[2 * own..] {
                [a, b, ..] if a.is("=") && b.is("=") => {}
                [a, ..] if ["=", ",", ";"].iter().any(|end| a.is(end)) => declares(marks),
                _ => {}
            }
            continue;
        }
        let mut marks = 0;
        if let [rest @ .., a, b, c] = before
            && [a, b, c].iter().all(|t| t.is("."))
        {
            before = rest;
            marks += 1;
        }
        while let [rest @ .., open, close] = before
            && open.is("[")
            && close.is("]")
        {
            before = rest;
            marks += 1;
        }
        let is_type = before.last().is_some_and(|t| {
            t.is(">") || t.kind == Kind::Word && !BEFORE_A_VALUE.contains(&t.text)
        });
        if is_type {
            declares(marks);
            if !there.in_a_value {
                there.marks = Some(marks);
            }
        }
    }
    found
}

/// `x -> ..`, `(a, b) -> ..` or `Main::run`, with parentheses around it too.
fn is_lambda(tokens: &[Token]) -> bool {
    let mut depth = 0usize;
    for t in tokens {
        match t.text {
            "(" => depth += 1,
            ")" if depth == 0 => return false,
            ")" => depth -= 1,
            "->" | "::" => return true,
            _ if depth == 0 && t.kind != Kind::Word && !t.is(".") => return false,
            ";" | "{" => return false,
            _ => {}
        }
    }
    false
}

/// `Map.Entry` of `Map.Entry<?, ?> e`, and how many tokens it has with its
/// arguments.
fn type_name(tokens: &[Token]) -> Option<(String, usize)> {
    let word = |i: usize| tokens.get(i).filter(|t| t.kind == Kind::Word);
    let mut name = word(0)?.text.to_string();
    let mut end = 1;
    while tokens.get(end).is_some_and(|t| t.is(".")) {
        name = format!("{name}.{}", word(end + 1)?.text);
        end += 2;
    }
    let mut depth = 0;
    while depth > 0 || tokens.get(end).is_some_and(|t| t.is("<")) {
        let t = tokens.get(end)?;
        match t.text {
            "<" => depth += 1,
            ">" => depth -= 1,
            "." | "," | "?" | "&" | "[" | "]" => {}
            _ if t.kind == Kind::Word => {}
            _ => return None,
        }
        end += 1;
        if depth == 0 {
            break;
        }
    }
    Some((name, end))
}

const PRIMITIVES: [&str; 8] = [
    "boolean", "byte", "short", "char", "int", "long", "float", "double",
];

/// The class of an object with a value of each of these.
const BOXES: [&str; 8] = [
    "Boolean",
    "Byte",
    "Short",
    "Character",
    "Integer",
    "Long",
    "Float",
    "Double",
];

fn primitive(ty: &Type) -> Option<&'static str> {
    Some(match ty {
        Type::Boolean => "boolean",
        Type::JvmInt { bits: 8 } => "byte",
        Type::JvmInt { bits: 16 } => "short",
        Type::JvmInt { bits: 32 } => "int",
        Type::JvmInt { .. } => "long",
        Type::JvmChar => "char",
        Type::JvmFloat { bits: 32 } => "float",
        Type::JvmFloat { .. } => "double",
        _ => return None,
    })
}

/// `Integer`, when `ty` is that.
fn boxed(ty: &Type) -> Option<&'static str> {
    match ty {
        Type::JvmNullable { target } => boxed(target),
        Type::JvmBoxed { of } => box_of(primitive(of)?),
        _ => None,
    }
}

fn is_primitive(name: &str) -> bool {
    PRIMITIVES.contains(&name)
}

fn box_of(primitive: &str) -> Option<&'static str> {
    let at = PRIMITIVES.iter().position(|p| *p == primitive)?;
    Some(BOXES[at])
}

/// Whether `member` is the `toArray()` of a collection or of a `Stream`, and
/// not that of an `IntStream`.
fn gives_objects(member: &str) -> bool {
    let of = member.strip_suffix(".toArray()");
    of.is_some_and(|of| of == "java.util.stream.Stream" || !of.starts_with("java.util.stream."))
}

/// The types like `int` that a member of the JDK in `calls` gives an array of.
fn numbers_of(calls: &[String]) -> BTreeSet<&'static str> {
    let gives = |member: &String| {
        let (of, name) = member.split_once('(')?.0.rsplit_once('.')?;
        Some(match (of, name) {
            (_, "toCharArray" | "toChars") => "char",
            (_, "getBytes" | "readAllBytes" | "readNBytes" | "toByteArray") => "byte",
            ("java.util.stream.IntStream", "toArray") => "int",
            ("java.util.stream.LongStream", "toArray") => "long",
            ("java.util.stream.DoubleStream", "toArray") => "double",
            _ => return None,
        })
    };
    calls.iter().filter_map(gives).collect()
}

/// The calls that give the same object each time.
struct Steady<'p> {
    /// The methods without parameters that only give a field, all of that
    /// name: `getItems` of `getItems() { return items; }`, and `getValue` of a
    /// `Map.Entry`.
    getters: BTreeSet<&'p str>,
    /// `rows.get(key)` is that of a map or of a list.
    get: bool,
}

impl<'p> Steady<'p> {
    fn of(program: &'p Program, decls: &Decls<'p>) -> Steady<'p> {
        let mut only: BTreeMap<&str, bool> = BTreeMap::new();
        for m in decls.ids().flat_map(|id| &decls[id].methods) {
            let gives_a_field = m.func.is_none_or(|f| {
                let code = super::source::tokens(&f.snippet.source, 1);
                let code = match &code[..] {
                    [code @ .., semicolon, end] if semicolon.is(";") && end.is("}") => code,
                    _ => return false,
                };
                let code = match code {
                    [code @ .., this, dot, _] if this.is("this") && dot.is(".") => code,
                    [code @ .., field] if field.kind == Kind::Word => code,
                    _ => return false,
                };
                let starts = |open: &Token, gives: &Token| open.is("{") && gives.is("return");
                f.params.is_empty() && matches!(code, [.., a, b] if starts(a, b))
            });
            let all = only.entry(m.java).or_insert(true);
            *all &= gives_a_field;
        }
        let get = !only.contains_key("get");
        // `Queue.poll()` where the program has a `poll()` too. An entry gives
        // what it holds, as a method does that only gives a field.
        for member in &program.library_calls {
            if member == "java.util.Map.Entry.getValue()" {
                only.entry("getValue").or_insert(true);
                continue;
            }
            let name = member.strip_suffix("()").and_then(|m| m.rsplit_once('.'));
            name.map(|(_, name)| only.remove(name));
        }
        Steady {
            get,
            getters: only.into_iter().filter(|m| m.1).map(|m| m.0).collect(),
        }
    }

    /// Whether `tokens` are the same object where they are written twice.
    fn is_same(&self, tokens: &[Token]) -> bool {
        let changes = |t: &[Token]| t[0].text == t[1].text && (t[0].is("+") || t[0].is("-"));
        if tokens.windows(2).any(changes) || tokens.iter().any(|t| t.is("=")) {
            return false;
        }
        let is_plain = |t: &Token| t.is(".") || t.kind != Kind::Mark;
        let mut calls = tokens.iter().enumerate().filter(|(_, t)| t.is("("));
        calls.all(|(at, _)| {
            let args = &tokens[at + 1..];
            let args = &args[..closing(args)];
            let name = at.checked_sub(1).map_or("", |name| tokens[name].text);
            match args.is_empty() {
                true => self.getters.contains(name),
                false => self.get && name == "get" && args.iter().all(is_plain),
            }
        })
    }
}

/// The lines where `list.toArray(there)` fills an array that is there: Java
/// gives that one back when it is long enough, and the runtime a new one. The
/// array is new and no longer than the collection in `new T[0]`, `new T[] {}`
/// and `list.toArray(new T[list.size()])`, also where one of the two has a
/// `this.` before it. `fields` are those of the type that `tokens` are of.
/// Nothing says which array `list::toArray` gets.
fn filled_arrays<'p>(
    tokens: &[Token<'p>],
    fields: &BTreeSet<&'p str>,
    steady: &Steady,
) -> Vec<u32> {
    let mut found = Vec::new();
    let hidden = OnceCell::new();
    let is_field = |name: &str| {
        !hidden
            .get_or_init(|| hidden_fields(tokens, fields))
            .contains(name)
    };
    for (at, name) in tokens.iter().enumerate().filter(|(_, t)| t.is("toArray")) {
        let Some(dot) = before_type_args(&tokens[..at]) else {
            continue;
        };
        if tokens[dot].is("::") {
            found.push(name.line);
            continue;
        }
        if !(tokens[dot].is(".") && tokens.get(at + 1).is_some_and(|t| t.is("("))) {
            continue;
        }
        let of = &tokens[..dot];
        let args = &tokens[at + 2..];
        let end = closing(args);
        let args = &args[..end];
        let makes = args.iter().any(|t| t.is("::") || t.is("->"));
        if args.is_empty() || makes || is_small(args, of, &is_field, steady) {
            continue;
        }
        found.push(name.line);
    }
    found
}

/// Where the `.` or `::` is that `before`, the tokens before the name of a
/// method, end with: also in `list.<String>toArray(..)`.
fn before_type_args(before: &[Token]) -> Option<usize> {
    let mut depth = 0;
    before.iter().rposition(|t| {
        match t.text {
            ">" => depth += 1,
            "<" => depth -= 1,
            _ => return depth == 0,
        }
        false
    })
}

/// The names that are not always the field of that name: a variable of a
/// method or a parameter has them too. So are `fields` without a place that
/// declares them.
fn hidden_fields<'p>(tokens: &[Token<'p>], fields: &BTreeSet<&'p str>) -> BTreeSet<&'p str> {
    let declared = declarations(tokens);
    let names = |of_type: bool| {
        let there = declared.iter().filter(move |v| (v.depth == 1) == of_type);
        there.map(|v| v.name).collect::<BTreeSet<_>>()
    };
    let mut hidden = names(false);
    hidden.extend(fields.difference(&names(true)));
    // `x -> ..` and `(x, y) -> ..`.
    for (i, _) in tokens.iter().enumerate().filter(|(_, t)| t.is("->")) {
        let before = tokens[..i].iter().rev().enumerate();
        let of_it =
            before.take_while(|(i, t)| t.kind == Kind::Word || t.is(",") || *i == 0 && t.is(")"));
        hidden.extend(of_it.map(|(_, t)| t.text));
    }
    hidden
}

/// How many of `tokens` are before the `)` that ends them.
fn closing(tokens: &[Token]) -> usize {
    let mut depth = 0;
    let end = tokens.iter().position(|t| {
        match t.text {
            "(" | "[" | "{" => depth += 1,
            ")" | "]" | "}" => depth -= 1,
            _ => {}
        }
        depth < 0
    });
    end.unwrap_or(tokens.len())
}

/// Whether `array` is `new T[..]` with no more places than what `before` ends
/// with, a collection, has elements. `is_field` says that a name is that field
/// without a `this.` too. What a call gives can be another one the next time,
/// unless it is `steady` or a view of a map.
fn is_small<'t, 'p>(
    array: &'t [Token<'p>],
    before: &'t [Token<'p>],
    is_field: &impl Fn(&str) -> bool,
    steady: &Steady,
) -> bool {
    let is = |tokens: &[Token], texts: &[&str]| {
        tokens.len() == texts.len() && tokens.iter().zip(texts).all(|(t, text)| t.is(text))
    };
    let made = array.split_first().filter(|(new, _)| new.is("new"));
    let places = made.and_then(|(_, of)| Some(&of[type_name(of)?.1..]));
    let places = places.and_then(<[Token]>::split_first);
    let Some((_, inside)) = places.filter(|(open, _)| open.is("[")) else {
        return false;
    };
    let (length, rest) = inside.split_at(closing(inside));
    let rest = rest.get(1..).unwrap_or_default();
    let after = &rest[2 * array_marks(rest)..];
    if length.is_empty() {
        return is(after, &["{", "}"]);
    }
    if !after.is_empty() {
        return false;
    }
    if is(length, &["0"]) {
        return true;
    }
    let Some(of) = length.len().checked_sub(4) else {
        return false;
    };
    let (of, size) = length.split_at(of);
    let view_of = |tokens: &'t [Token<'p>]| {
        let (map, view) = tokens.split_at(tokens.len().checked_sub(4)?);
        let mut views = ["keySet", "values", "entrySet"].into_iter();
        views.any(|v| is(view, &[".", v, "(", ")"])).then_some(map)
    };
    if !steady.is_same(view_of(of).unwrap_or(of)) {
        return false;
    }
    // `map.keySet().toArray(new T[map.size()])` too.
    let view = view_of(before);
    let (of, of_this) = match of {
        [this, dot, of @ ..] if this.is("this") && dot.is(".") => (of, true),
        _ => (of, false),
    };
    let ends_with = |tokens: &[Token]| {
        let Some(at) = tokens.len().checked_sub(of.len()) else {
            return false;
        };
        let texts: Vec<&str> = of.iter().map(|t| t.text).collect();
        let (before, there) = tokens.split_at(at);
        let this = match before {
            // `Outer.this.items` is that of another object.
            [.., dot, this, _] if dot.is(".") && this.is("this") => return false,
            [.., this, dot] if this.is("this") && dot.is(".") => true,
            [.., dot] if dot.is(".") => return false,
            _ => false,
        };
        is(there, &texts) && (this == of_this || of.first().is_some_and(|of| is_field(of.text)))
    };
    is(size, &[".", "size", "(", ")"]) && (ends_with(before) || view.is_some_and(ends_with))
}

/// What the prompt says about methods of the JDK in `source` that have more
/// than one name in the runtime. `above` is the class of the JDK that the
/// class of the function extends.
pub(super) fn facts(program: &Program, source: &str, above: Option<&str>) -> Vec<String> {
    let tokens = super::source::tokens(source, 1);
    let calls = |words: &[&str]| {
        let mut all = tokens.windows(words.len());
        all.any(|w| w.iter().zip(words).all(|(t, word)| t.is(word)))
    };
    let mut facts = Vec::new();
    let by_place = |m: &String| m.starts_with("java.util.") && m.ends_with("List.remove(int)");
    if calls(&[".", "remove", "("]) && program.library_calls.iter().any(by_place) {
        facts.push(
            "`remove` of a list with an `int` takes a place: `remove_at(i)`. With an object, an `Integer` too, it is `remove(&x)`.".into(),
        );
    }
    if calls(&[".", "orElse", "(", "null", ")"]) {
        facts.push("`orElse(null)` is `into_option()`.".into());
    }
    facts.extend(super::files::facts(program, &tokens, above));
    facts
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_array_of_objects_is_told_from_one_of_numbers() {
        for (member, gives) in [
            ("java.util.List.toArray()", true),
            ("java.util.stream.Stream.toArray()", true),
            ("java.util.stream.IntStream.toArray()", false),
            ("java.util.List.toArray(Object[])", false),
        ] {
            assert_eq!(gives_objects(member), gives, "{member}");
        }
    }

    #[test]
    fn a_member_that_gives_an_array_of_numbers_says_which() {
        for (member, gives) in [
            ("java.lang.String.toCharArray()", Some("char")),
            ("java.lang.String.getBytes(Charset)", Some("byte")),
            ("java.util.stream.IntStream.toArray()", Some("int")),
            ("java.util.stream.LongStream.toArray()", Some("long")),
            ("java.util.stream.DoubleStream.toArray()", Some("double")),
            ("java.util.stream.Stream.toArray()", None),
            ("java.util.List.toArray()", None),
            ("java.util.List.size()", None),
        ] {
            let found = numbers_of(&[member.to_string()]);
            assert_eq!(Vec::from_iter(found), Vec::from_iter(gives), "{member}");
        }
    }
}
