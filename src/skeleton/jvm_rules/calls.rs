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
    // A lambda or a class of the program becomes one without any call of the
    // JDK.
    if !library::makes_comparators() {
        let first = words.iter().find_map(|(id, tokens)| {
            let token = tokens.iter().find(|t| t.is("Comparator"))?;
            Some((*id, token.line))
        });
        found.extend(first.map(|(id, line)| {
            let reason = "the JVM runtime has no java.util.Comparator of a lambda or a class";
            at(decls, id, line, reason.into())
        }));
    }
    for (id, tokens) in &words {
        found.extend(splits(program, decls, *id, tokens));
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
