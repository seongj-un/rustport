//! Which module constants the program changes in place (`docs/convert.md`).
//! Such a constant lives in a thread-local: read through a function that
//! builds it, every change would be lost at the next read.
//!
//! The sources are read as text, with what the frontend worked out about
//! functions: which methods change `this` (`mutates_this`) and which
//! parameters a function changes (`mutated`). A constant counts as changed
//! when some code
//! - calls a changing method on it or on anything reached from it
//!   (`seen.add(x)`, `registry.track(x)` with `track` changing `this`,
//!   `state.items.push(x)`, `totals.get(k)!.push(x)`),
//! - assigns to a property or element reached from it (`stats.n += 1`,
//!   `rooms[i].booked = true`, `++stats.n`, `delete cache[k]`), or
//! - passes it, or something reached from it, where a function, method or
//!   constructor changes its parameter (`addTo(seen, x)`,
//!   `Object.assign(config, extra)`).
//!
//! Changes through another name (`const r = rooms[0]; r.booked = true`)
//! are not seen. A local variable with the constant's name counts too;
//! keeping such a constant shared is harmless.

use std::collections::{BTreeMap, BTreeSet};

use crate::ir::{Item, Param, Program};

/// Methods of the runtime's collections that change the receiver.
const MUTATORS: &[&str] = &[
    "add",
    "set",
    "delete",
    "clear",
    "push",
    "pop",
    "shift",
    "unshift",
    "splice",
    "sort",
    "reverse",
    "fill",
    "copyWithin",
];

/// Runtime functions that change an argument: name and position.
const CHANGES_ARGUMENT: &[(&str, usize)] = &[("assign", 0)];

pub(super) struct Mutation<'p> {
    /// Method names that change their receiver: [`MUTATORS`] and every
    /// project method marked `mutates_this`.
    mutators: BTreeSet<&'p str>,
    /// Function, method and class (constructor) names with the argument
    /// positions they change; `true` marks a rest parameter, which covers
    /// every later position too.
    changes_argument: BTreeMap<&'p str, Vec<(usize, bool)>>,
    /// Every function, class and constant declaration and every top-level
    /// statement of every module.
    sources: Vec<&'p str>,
}

impl<'p> Mutation<'p> {
    pub(super) fn of(program: &'p Program) -> Self {
        let mut mutators: BTreeSet<&str> = MUTATORS.iter().copied().collect();
        let mut changes_argument: BTreeMap<&str, Vec<(usize, bool)>> = BTreeMap::new();
        for (name, position) in CHANGES_ARGUMENT {
            changes_argument
                .entry(*name)
                .or_default()
                .push((*position, false));
        }
        let mut add = |name: &'p str, params: &'p [Param]| {
            for (i, param) in params.iter().enumerate() {
                if param.mutated {
                    changes_argument
                        .entry(name)
                        .or_default()
                        .push((i, param.rest));
                }
            }
        };
        let mut sources = Vec::new();
        for module in &program.modules {
            for item in &module.items {
                match item {
                    Item::Function(f) => {
                        add(&f.name, &f.params);
                        sources.push(f.snippet.source.as_str());
                    }
                    Item::Class(c) => {
                        for method in &c.methods {
                            if method.mutates_this {
                                mutators.insert(&method.function.name);
                            }
                            add(&method.function.name, &method.function.params);
                        }
                        if let Some(constructor) = &c.constructor {
                            add(&c.name, &constructor.params);
                        }
                        sources.push(c.snippet.source.as_str());
                    }
                    Item::Const(c) => sources.push(c.snippet.source.as_str()),
                    _ => {}
                }
            }
            sources.extend(module.statements.iter().map(|s| s.source.as_str()));
        }
        Mutation {
            mutators,
            changes_argument,
            sources,
        }
    }

    /// Whether some code changes the module constant `name` in place.
    pub(super) fn changes(&self, name: &str) -> bool {
        self.sources.iter().any(|source| {
            changed_through(source, name, &self.mutators)
                || passed_to_change(source, name, &self.changes_argument)
        })
    }
}

fn word(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '$'
}

/// Whether `t` starts with an assignment (`=`, `+=`, `++`, ...), not a
/// comparison or an arrow.
fn assigns(t: &str) -> bool {
    (t.starts_with('=') && !t.starts_with("==") && !t.starts_with("=>"))
        || [
            "+=", "-=", "*=", "/=", "%=", "**=", "<<=", ">>=", "&=", "|=", "^=", "++", "--", "||=",
            "&&=", "??=",
        ]
        .iter()
        .any(|op| t.starts_with(op))
}

/// Where `name` stands as a whole word in `source`. With `members`, also
/// after a `.` (`a.name`); without, such member names are left out.
fn occurrences<'s>(
    source: &'s str,
    name: &'s str,
    members: bool,
) -> impl Iterator<Item = usize> + 's {
    let mut from = 0;
    std::iter::from_fn(move || {
        while let Some(i) = source[from..].find(name).map(|i| i + from) {
            from = i + name.len();
            let before = source[..i].chars().next_back();
            if before.is_some_and(|c| word(c) || (!members && c == '.'))
                || source[from..].starts_with(word)
            {
                continue;
            }
            return Some(i);
        }
        None
    })
}

/// The length of the bracketed group that opens at the start of `s`
/// (`(...)`, `[...]`), skipping string literals; `None` when it does not
/// close.
fn group_len(s: &str) -> Option<usize> {
    let mut depth = 0usize;
    let mut quote: Option<char> = None;
    let mut escaped = false;
    for (i, c) in s.char_indices() {
        if let Some(q) = quote {
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == q {
                quote = None;
            }
            continue;
        }
        match c {
            '"' | '\'' | '`' => quote = Some(c),
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    return Some(i + 1);
                }
            }
            _ => {}
        }
    }
    None
}

/// The top-level arguments of the call whose `(` starts `s`.
fn arguments(s: &str) -> Option<Vec<&str>> {
    let len = group_len(s)?;
    let inner = &s[1..len - 1];
    let mut out = Vec::new();
    let mut start = 0;
    let mut rest = inner;
    let mut offset = 0;
    while let Some((i, c)) = rest
        .char_indices()
        .find(|(_, c)| matches!(c, ',' | '(' | '[' | '{' | '"' | '\'' | '`'))
    {
        if c == ',' {
            out.push(&inner[start..offset + i]);
            start = offset + i + 1;
            offset += i + 1;
            rest = &inner[offset..];
            continue;
        }
        // Skip the whole group or string.
        let skip = if matches!(c, '"' | '\'' | '`') {
            let body = &rest[i + 1..];
            let mut escaped = false;
            body.char_indices()
                .find(|&(_, d)| {
                    let close = !escaped && d == c;
                    escaped = !escaped && d == '\\';
                    close
                })
                .map(|(j, _)| i + 1 + j + 1)
        } else {
            group_len(&rest[i..]).map(|n| i + n)
        };
        let Some(skip) = skip else { break };
        offset += skip;
        rest = &inner[offset..];
    }
    out.push(&inner[start..]);
    Some(out)
}

/// A changing method call on `name` or on something reached from it, or an
/// assignment to a property or element reached from it.
fn changed_through(source: &str, name: &str, mutators: &BTreeSet<&str>) -> bool {
    for i in occurrences(source, name, false) {
        let before = source[..i].trim_end();
        let prefixed = before.ends_with("++")
            || before.ends_with("--")
            || (before.ends_with("delete") && !before[..before.len() - 6].ends_with(word));
        let mut rest = &source[i + name.len()..];
        let mut steps = 0;
        loop {
            let mut t = rest.trim_start();
            // A non-null assertion: `totals.get(k)!.push(x)`.
            if t.starts_with('!') && !t.starts_with("!=") {
                t = t[1..].trim_start();
            }
            if let Some(member) = t.strip_prefix("?.").or_else(|| t.strip_prefix('.')) {
                let member = member.trim_start();
                if member.starts_with('[') || member.starts_with('(') {
                    // `a?.[k]`, `a?.(x)`
                    rest = member;
                    continue;
                }
                let end = member.find(|c: char| !word(c)).unwrap_or(member.len());
                if end == 0 {
                    break;
                }
                let tail = member[end..].trim_start();
                if (tail.starts_with('(') && mutators.contains(&member[..end])) || assigns(tail) {
                    return true;
                }
                steps += 1;
                rest = &member[end..];
            } else if t.starts_with('[') {
                let Some(len) = group_len(t) else { break };
                if assigns(t[len..].trim_start()) {
                    return true;
                }
                steps += 1;
                rest = &t[len..];
            } else if t.starts_with('(') && steps > 0 {
                // A call's result: `registry.items().push(x)`.
                let Some(len) = group_len(t) else { break };
                rest = &t[len..];
            } else {
                break;
            }
        }
        if prefixed && steps > 0 {
            return true;
        }
    }
    false
}

/// `name`, or something reached from it, passed where a function, method or
/// constructor changes its parameter.
fn passed_to_change(
    source: &str,
    name: &str,
    changes: &BTreeMap<&str, Vec<(usize, bool)>>,
) -> bool {
    let refers = |argument: &str| {
        let argument = argument.trim();
        argument
            .strip_prefix(name)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with(['.', '[', '!']))
    };
    for (callee, positions) in changes {
        for i in occurrences(source, callee, true) {
            let after = source[i + callee.len()..].trim_start();
            if !after.starts_with('(') {
                continue;
            }
            let Some(arguments) = arguments(after) else {
                continue;
            };
            for (k, argument) in arguments.iter().enumerate() {
                let changed = positions.iter().any(|&(p, rest)| k == p || (rest && k > p));
                if changed && refers(argument) {
                    return true;
                }
            }
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn changes(
        code: &str,
        name: &str,
        extra_mutators: &[&str],
        changers: &[(&str, usize)],
    ) -> bool {
        let mut mutators: BTreeSet<&str> = MUTATORS.iter().copied().collect();
        mutators.extend(extra_mutators);
        let mut changes: BTreeMap<&str, Vec<(usize, bool)>> = BTreeMap::new();
        for (callee, position) in changers.iter().chain(CHANGES_ARGUMENT) {
            changes.entry(*callee).or_default().push((*position, false));
        }
        changed_through(code, name, &mutators) || passed_to_change(code, name, &changes)
    }

    #[test]
    fn finds_changes_through_methods_members_elements_and_parameters() {
        for (code, name) in [
            ("seen.add(word);", "seen"),
            ("registry.track(word);", "registry"),
            ("state.items.push(x);", "state"),
            ("rooms[i].booked = true;", "rooms"),
            ("rooms[i] .booked\n  = true;", "rooms"),
            ("totals.get(k)!.push(1);", "totals"),
            ("cache?.items.push(1);", "cache"),
            ("stats.count += 1;", "stats"),
            ("++stats.count;", "stats"),
            ("delete cache[key];", "cache"),
            ("addTo(seen, word);", "seen"),
            ("addTo(\"a,(\", seen.inner);", "seen"),
            ("helper.fill(1, seen);", "seen"),
            ("Object.assign(config, { a: 1 });", "config"),
            ("const r = new Box(state);", "state"),
        ] {
            assert!(
                changes(
                    code,
                    name,
                    &["track"],
                    &[("addTo", 0), ("addTo", 1), ("fill", 1), ("Box", 0)]
                ),
                "{code}"
            );
        }
    }

    #[test]
    fn leaves_reads_and_other_names_alone() {
        for (code, name) in [
            ("if (seen.has(word)) return;", "seen"),
            ("const n = limits.max + 1;", "limits"),
            ("const a = state.items.length === 0;", "state"),
            ("other.seen.add(x);", "seen"),
            ("seenAll.add(x);", "seen"),
            ("registry.count();", "registry"),
            ("addTo(other, seen);", "seen"),
            ("log(seen);", "seen"),
            ("const x = rooms[i].booked == true;", "rooms"),
            ("const f = (r) => rooms[r];", "rooms"),
        ] {
            assert!(!changes(code, name, &["track"], &[("addTo", 0)]), "{code}");
        }
    }

    #[test]
    fn splits_arguments_at_top_level_commas() {
        assert_eq!(
            arguments("(a, f(b, c), \"x,y\", [1, 2]) + 1").unwrap(),
            vec!["a", " f(b, c)", " \"x,y\"", " [1, 2]"]
        );
        assert_eq!(arguments("()").unwrap(), vec![""]);
        assert!(arguments("(a, b").is_none());
    }
}
