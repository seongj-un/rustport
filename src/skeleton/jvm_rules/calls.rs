//! The members of the JDK that the program uses and the runtime does not
//! have, with their first place in the sources.

use crate::ir::{ClassField, Program, Type, Unsupported};

use super::decls::{Decls, Id};
use super::library;
use super::source::{Kind, Token, arguments, text_of};

pub(super) fn outside(program: &Program, decls: &Decls) -> Vec<Unsupported> {
    let mut found = Vec::new();
    let words: Vec<(Id, &[Token])> = decls.ids().map(|id| (id, &decls[id].tokens[..])).collect();
    for member in &program.library_calls {
        if library::has(member) {
            continue;
        }
        let (java, name) = library::split(member).unwrap_or(("", member));
        let plain = name.split('(').next().unwrap_or(name);
        let class = java.rsplit('.').next().unwrap_or(java);
        // The first place that names the member: `new ArrayList(..)` for a
        // constructor.
        let word = if plain == "new" { class } else { plain };
        // `Files.exists(..)`, `x.exists()`, then the word anywhere.
        let named = |tokens: &[Token], i: usize, closeness: usize| {
            let before = |n: usize| i.checked_sub(n).map_or("", |at| tokens[at].text);
            let member = before(1) == "." || before(1) == "::";
            let made = plain == "new" && before(1) == "new";
            match closeness {
                0 => made || member && before(2) == class,
                1 => member && plain != "new",
                _ => plain != "new" || made,
            }
        };
        let place = (0..3).find_map(|closeness| {
            words.iter().find_map(|(id, tokens)| {
                let is = |i: &usize| tokens[*i].kind == Kind::Word && tokens[*i].is(word);
                let at = (0..tokens.len())
                    .filter(is)
                    .find(|i| named(tokens, *i, closeness))?;
                Some((*id, tokens[at]))
            })
        });
        let reason = format!("the JVM runtime has no {member}");
        found.push(match place {
            Some((id, token)) => at(decls, id, token.line, reason),
            // Nothing in the text names it: `for (x : list)` calls
            // `iterator()`.
            None => match decls.ids().next() {
                Some(id) => at(decls, id, decls[id].line(), reason),
                None => continue,
            },
        });
    }
    for (id, tokens) in &words {
        found.extend(splits(program, decls, *id, tokens));
        found.extend(asked(program, decls, &words, *id, tokens));
    }
    found
}

fn at(decls: &Decls, id: Id, line: u32, construct: String) -> Unsupported {
    let from = decls[id].line();
    let excerpt = decls[id]
        .snippet()
        .source
        .lines()
        .nth(line.saturating_sub(from) as usize);
    Unsupported {
        file: decls[id].file.to_string(),
        line,
        column: 1,
        construct,
        excerpt: excerpt.unwrap_or_default().trim().to_string(),
    }
}

/// `o instanceof ArrayList`, `(LinkedList<String>) o` and `case Runnable r`,
/// where the runtime cannot tell what the object is. It knows the one Rust
/// type of an object. That is not the class that Java looks at for a list, a
/// set or a map, which are a `List`, a `Set` or a `Map` whatever made them,
/// and it says nothing of the interfaces of the JDK and of the arrays that
/// the object also is.
fn asked(
    program: &Program,
    decls: &Decls,
    words: &[(Id, &[Token])],
    id: Id,
    tokens: &[Token],
) -> Vec<Unsupported> {
    let mut found = Vec::new();
    for (i, t) in tokens.iter().enumerate() {
        let (word, from) = match t.text {
            "instanceof" => match tokens.get(i + 1) {
                Some(n) if n.is("final") => ("instanceof", i + 2),
                _ => ("instanceof", i + 1),
            },
            "case" => ("a case of", i + 1),
            "(" => ("a cast to", i + 1),
            _ => continue,
        };
        let Some((name, end)) = type_name(&tokens[from..]) else {
            continue;
        };
        let after = &tokens[from + end..];
        let arrays = array_marks(after);
        let reason = if word == "a cast to" {
            let is_type = after.get(2 * arrays).is_some_and(|t| t.is(")"));
            let value = after.get(2 * arrays + 1..).filter(|_| is_type);
            value.and_then(|value| match arrays {
                0 => wrong_cast(program, decls, id, &name, value),
                _ if is_array(words, value) => None,
                _ => untold_array(&name, arrays),
            })
        } else {
            let binds = |n: &Token| n.kind == Kind::Word && !n.is("when");
            let is_type = arrays > 0 || after.first().is_some_and(binds);
            match arrays {
                _ if word != "instanceof" && !is_type => None,
                0 => untold(program, decls, id, &name),
                _ => untold_array(&name, arrays),
            }
        };
        if let Some(reason) = reason {
            found.push(at(decls, id, t.line, format!("{word} {reason}")));
        }
    }
    found
}

const COLLECTIONS: &str = "the JVM runtime tells List, Set and Map only";
const OTHERS: &str = "the JVM runtime cannot tell whether an object is one";

fn is_told(java: &str) -> bool {
    matches!(java, "java.util.List" | "java.util.Set" | "java.util.Map")
}

/// Why `(name) value` cannot be written.
fn wrong_cast(
    program: &Program,
    decls: &Decls,
    id: Id,
    name: &str,
    value: &[Token],
) -> Option<String> {
    let first = value.first()?;
    if !first.is("(") && !matches!(first.kind, Kind::Word | Kind::Text) {
        return None;
    }
    let java = library::java_type(name).filter(|j| !shadowed(program, decls, id, name, j))?;
    let reason = match library::is_function(java) {
        // `(Comparator<String>) (a, b) -> 0` says what a lambda is.
        true if is_lambda(value) => return None,
        true => OTHERS,
        false if library::has_parameters(java) && !is_told(java) => COLLECTIONS,
        false => return None,
    };
    Some(format!("{java}: {reason}"))
}

/// Why nothing can say whether an object is a `name`.
fn untold(program: &Program, decls: &Decls, id: Id, name: &str) -> Option<String> {
    let Some(java) = library::java_type(name) else {
        let first = name.split('.').next();
        let own = decls.ids().any(|i| decls[i].simple() == first);
        let error = name.ends_with("Exception") || name.ends_with("Error");
        let known = own || error || is_primitive(name);
        return (!known).then(|| format!("{name}: {OTHERS}"));
    };
    if shadowed(program, decls, id, name, java) || is_told(java) || library::is_exact(java) {
        return None;
    }
    let collection = library::has_parameters(java) && !library::is_function(java);
    let reason = if collection { COLLECTIONS } else { OTHERS };
    Some(format!("{java}: {reason}"))
}

/// The same for an array. `int[]` is no other array, and `Object[]` is every
/// array of objects.
fn untold_array(name: &str, marks: usize) -> Option<String> {
    let exact = is_primitive(name) && marks == 1;
    (!exact).then(|| format!("{name}{}: {OTHERS}", "[]".repeat(marks)))
}

/// How many `[]` `tokens` starts with.
fn array_marks(tokens: &[Token]) -> usize {
    let pairs = tokens.chunks_exact(2);
    pairs.take_while(|p| p[0].is("[") && p[1].is("]")).count()
}

/// Whether the value that `tokens` starts with has the type of an array in
/// Java too, so that a cast of it asks no object what it is: `new Node[n]`,
/// `items.clone()`, `list.toArray(..)`, `null`. A name is one when every
/// variable of the program with that name is.
fn is_array(words: &[(Id, &[Token])], tokens: &[Token]) -> bool {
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
    let mut all = words
        .iter()
        .flat_map(|(_, tokens)| declared(name, tokens))
        .peekable();
    all.peek().is_some() && all.all(|marks| marks > indexes)
}

/// How many `[]` the type has at each place that declares a variable `name`.
fn declared(name: &str, tokens: &[Token]) -> Vec<usize> {
    const BEFORE_A_VALUE: &str = " return new else case throw assert yield instanceof do ";
    let mut found = Vec::new();
    for (i, t) in tokens.iter().enumerate() {
        let after = &tokens[i + 1..];
        if !t.is(name) || after.first().is_some_and(|t| t.is("(")) {
            continue;
        }
        let mut before = &tokens[..i];
        let mut marks = array_marks(after);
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
            t.is(">") || t.kind == Kind::Word && !BEFORE_A_VALUE.contains(&format!(" {} ", t.text))
        });
        if is_type {
            found.push(marks);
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

fn is_primitive(name: &str) -> bool {
    let names = "boolean byte short char int long float double";
    names.split(' ').any(|n| n == name)
}

/// Whether `name` in the code of `id` is a type of the program and not the
/// JDK's `java`.
fn shadowed(program: &Program, decls: &Decls, id: Id, name: &str, java: &str) -> bool {
    let first = name.split('.').next().unwrap_or(name);
    let module = program.modules.iter().find(|m| m.file == decls[id].file);
    let imported = module.is_some_and(|m| m.imports.iter().any(|i| i.from == java));
    name != java && !imported && decls.ids().any(|i| decls[i].simple() == Some(first))
}

/// What the prompt says about methods of the JDK in `source` that have more
/// than one name in the runtime.
pub(super) fn facts(program: &Program, source: &str) -> Vec<String> {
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
    facts
}

/// `split` with a pattern that is no fixed text, or that the rules cannot
/// read: the runtime has no regular expressions.
fn splits(program: &Program, decls: &Decls, id: Id, tokens: &[Token]) -> Vec<Unsupported> {
    let uses = program
        .library_calls
        .iter()
        .any(|m| m.starts_with("java.lang.String.split("));
    if !uses {
        return Vec::new();
    }
    let mut found = Vec::new();
    for (i, t) in tokens.iter().enumerate() {
        let call = i > 0
            && t.is("split")
            && (tokens[i - 1].is(".") && tokens.get(i + 1).is_some_and(|n| n.is("("))
                || tokens[i - 1].is("::"));
        if !call {
            continue;
        }
        let pattern = arguments(&tokens[i + 1..]).and_then(|args| match args.first()? {
            [one] if one.kind == Kind::Text => text_of(one.text),
            [one] if one.kind == Kind::Word => constant(decls, id, one.text),
            [class, dot, name] if dot.is(".") => {
                let of = decls
                    .ids()
                    .find(|i| decls[*i].simple() == Some(class.text))?;
                constant(decls, of, name.text)
            }
            _ => None,
        });
        let reason = match pattern {
            Some(text) if library::is_fixed_text(&text) => continue,
            Some(text) => format!("the JVM runtime has no String.split with the pattern {text:?}"),
            None => "String.split with a pattern that is no literal".to_string(),
        };
        found.push(at(decls, id, t.line, reason));
    }
    found
}

/// The value of the string constant `name` that code of `id` can name alone:
/// its own, or of a class around it or above it.
fn constant(decls: &Decls, id: Id, name: &str) -> Option<String> {
    let mut ids = vec![id];
    ids.extend(decls.above(id));
    let mut around = decls[id].jvm.outer.as_ref();
    while let Some(outer) = around.and_then(|o| decls.find(&o.file, &o.name)) {
        ids.push(outer);
        ids.extend(decls.above(outer));
        around = decls[outer].jvm.outer.as_ref();
    }
    // A variable of the method may hide it.
    let hidden = decls[id]
        .tokens
        .windows(2)
        .any(|w| w[0].is("String") && w[1].is(name));
    let is = |f: &&ClassField| f.name == name && f.ty == Type::String && f.readonly;
    let field = ids
        .into_iter()
        .find_map(|i| decls[i].statics().into_iter().find(is).map(|f| (i, f)));
    let (of, field) = field?;
    if hidden && of != id {
        return None;
    }
    let declared = decls[id]
        .tokens
        .windows(2)
        .filter(|w| w[0].is("String") && w[1].is(name))
        .count();
    if declared > 1 {
        return None;
    }
    field.literal.as_ref()?.as_str().map(str::to_string)
}
