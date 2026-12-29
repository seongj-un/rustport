//! Rust names for TypeScript names: `snake_case` for functions, fields and
//! modules, `PascalCase` for types and variants, `SCREAMING_CASE` for
//! constants, with Rust keywords escaped.

use std::collections::{BTreeMap, BTreeSet};

/// Rust keywords, strict and reserved (2021 edition).
const KEYWORDS: &[&str] = &[
    "as", "break", "const", "continue", "crate", "else", "enum", "extern", "false", "fn", "for",
    "if", "impl", "in", "let", "loop", "match", "mod", "move", "mut", "pub", "ref", "return",
    "self", "Self", "static", "struct", "super", "trait", "true", "type", "unsafe", "use", "where",
    "while", "async", "await", "dyn", "abstract", "become", "box", "do", "final", "macro",
    "override", "priv", "typeof", "unsized", "virtual", "yield", "try", "gen", "union",
];

/// Keywords that cannot be raw identifiers; they get a `_` suffix instead.
const NOT_RAW: &[&str] = &["self", "Self", "super", "crate"];

/// Names the checks of model code and of the crate refuse wherever they
/// stand, a raw `r#unsafe` too: they read them as the keyword or the macro
/// (`include!`), and the name of a field cannot tell them otherwise.
pub const REFUSED_NAMES: &[&str] = &[
    "unsafe",
    "extern",
    "macro",
    "macro_rules",
    "include",
    "include_str",
    "include_bytes",
];

/// Splits a TypeScript name into lowercase words: `parseArgs` and
/// `parse_args` give `parse`, `args`; `HTTPServer` gives `http`, `server`.
fn words(name: &str) -> Vec<String> {
    let chars: Vec<char> = name.chars().collect();
    let mut words = Vec::new();
    let mut current = String::new();
    for (i, &c) in chars.iter().enumerate() {
        if !c.is_alphanumeric() {
            if !current.is_empty() {
                words.push(std::mem::take(&mut current));
            }
            continue;
        }
        let prev = i.checked_sub(1).map(|j| chars[j]);
        let next = chars.get(i + 1).copied();
        let boundary = c.is_uppercase()
            && !current.is_empty()
            && (prev.is_some_and(|p| p.is_lowercase() || p.is_ascii_digit())
                || (prev.is_some_and(char::is_uppercase) && next.is_some_and(char::is_lowercase)));
        if boundary {
            words.push(std::mem::take(&mut current));
        }
        current.extend(c.to_lowercase());
    }
    if !current.is_empty() {
        words.push(current);
    }
    words
}

/// Escapes a keyword: `r#type`, `self_`.
pub fn escape(ident: String) -> String {
    if NOT_RAW.contains(&ident.as_str()) {
        format!("{ident}_")
    } else if KEYWORDS.contains(&ident.as_str()) {
        format!("r#{ident}")
    } else {
        ident
    }
}

/// A function, constant, import, parameter or field name: `process`
/// gives `process_` (a field keeps its JSON name with a serde rename). The
/// checks read a bare `process` inside a macro call (`println!("{}",
/// process(x))`) as the module `std::process` passed to a macro and refuse
/// the function (`docs/sandbox.md`); `r#process` is read as `process` too.
/// `fs` gives `fs_`: model code may not name a module `fs` in a path
/// (`std::fs`), so a project item of that name would be refused. A name
/// starting with `rt_` gets `_` too: the runtimes' functions that change
/// files have such names, and the checks refuse them by name. So do
/// [`REFUSED_NAMES`]: `include` is `include_`, `unsafe` is `unsafe_`.
pub fn value(name: String) -> String {
    let plain = bare(&name);
    if plain == "process"
        || plain == "fs"
        || plain.starts_with("rt_")
        || REFUSED_NAMES.contains(&plain)
    {
        format!("{plain}_")
    } else {
        name
    }
}

/// `name` in ASCII, for a field of a partial conversion's core: the plan
/// and the bind crate made from it take ASCII names only. A letter outside
/// it is `u` and its code point, a word of its own: `이름` gives
/// `uc774_ub984`, `café` gives `caf_ue9`.
pub fn ascii(name: String) -> String {
    if name.is_ascii() {
        return name;
    }
    let mut words = vec![String::new()];
    for c in name.chars() {
        if c.is_ascii() && c != '_' {
            words.last_mut().expect("never empty").push(c);
        } else {
            if c != '_' {
                words.push(format!("u{:x}", c as u32));
            }
            words.push(String::new());
        }
    }
    words.retain(|word| !word.is_empty());
    words.join("_")
}

/// Makes an identifier start with a letter or `_`.
fn leading(ident: String, prefix: &str) -> String {
    match ident.chars().next() {
        None => prefix.to_string(),
        Some(c) if c.is_numeric() => format!("{prefix}{ident}"),
        Some(_) => ident,
    }
}

/// `parseArgs` gives `parse_args`.
pub fn snake(name: &str) -> String {
    escape(leading(words(name).join("_"), "n"))
}

/// `snake` without keyword escaping, for building longer names.
pub fn snake_plain(name: &str) -> String {
    leading(words(name).join("_"), "n")
}

/// The module of a source file, from its path without the extension (`a/b`
/// gives `a_b`). rustc loads no file for a `mod` whose name is not ASCII
/// (E0754, issue #213), so any other letter parts the words as `_` does:
/// `naïve` gives `na_ve`, `2024년/결산_v2` gives `n2024_v2`, and a path
/// without an ASCII letter or digit `module`.
/// Two files can give one name; the callers number them ([`unique`]).
pub fn module(path: &str) -> String {
    let ascii: String = path
        .chars()
        .map(|c| if c.is_ascii() { c } else { '_' })
        .collect();
    if path.is_ascii() || ascii.contains(|c: char| c.is_ascii_alphanumeric()) {
        snake_plain(&ascii)
    } else {
        "module".to_string()
    }
}

/// `parse_result` and `parseResult` give `ParseResult`.
pub fn pascal(name: &str) -> String {
    let joined: String = words(name)
        .iter()
        .map(|word| {
            let mut chars = word.chars();
            match chars.next() {
                Some(first) => first.to_uppercase().chain(chars).collect::<String>(),
                None => String::new(),
            }
        })
        .collect();
    escape(leading(joined, "V"))
}

/// `maxAmount` and `MAX_AMOUNT` give `MAX_AMOUNT`.
pub fn screaming(name: &str) -> String {
    escape(leading(words(name).join("_").to_uppercase(), "N"))
}

/// Whether `name` is usable as a Rust identifier as it is.
pub fn is_plain_ident(name: &str) -> bool {
    let mut chars = name.chars();
    chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
        && !KEYWORDS.contains(&name)
}

/// Whether `name` is one word as Rust's identifiers are, letters outside
/// ASCII (`종류`) included, a keyword too. `_` alone names nothing.
pub fn is_word(name: &str) -> bool {
    !name.starts_with(|c: char| c.is_numeric())
        && !matches!(name, "" | "_")
        && name.chars().all(|c| c.is_alphanumeric() || c == '_')
}

/// The name without a `r#` prefix or `_` keyword suffix, for display.
pub fn bare(ident: &str) -> &str {
    ident.strip_prefix("r#").unwrap_or(ident)
}

/// Gives `name`, or `name2`, `name3` ... until `taken` says it is free. A
/// numbered name is no keyword: `r#type` gives `type2`, which a later
/// `type2` is compared with (`r#type2` is the same name to Rust only).
pub fn unique(name: String, taken: impl Fn(&str) -> bool) -> String {
    if !taken(&name) {
        return name;
    }
    let plain = bare(&name);
    (2..)
        .map(|n| format!("{plain}{n}"))
        .find(|candidate| !taken(candidate))
        .expect("an unused name")
}

/// Gives the names [`unique`] gives, but a name that many ask for is not
/// counted up from 2 for each of them: 8,192 of one name took 5 s (issue
/// #274). `S` tells apart the scopes names are asked for in: one that is
/// taken in a scope has to stay taken there.
pub struct Numbers<S> {
    /// The number after the last one given to a name in a scope.
    next: BTreeMap<(S, String), usize>,
}

impl<S> Default for Numbers<S> {
    fn default() -> Self {
        Numbers {
            next: BTreeMap::new(),
        }
    }
}

impl<S: Ord> Numbers<S> {
    /// [`unique`] in `scope`.
    pub fn unique(&mut self, name: String, scope: S, taken: impl Fn(&str) -> bool) -> String {
        if !taken(&name) {
            return name;
        }
        let plain = bare(&name);
        let next = self.next.entry((scope, plain.to_string())).or_insert(2);
        let (number, given) = (*next..)
            .map(|n| (n, format!("{plain}{n}")))
            .find(|(_, candidate)| !taken(candidate))
            .expect("an unused name");
        *next = number + 1;
        given
    }
}

/// The names of one scope, given out one after another. Each is what
/// [`unique`] gives.
#[derive(Default)]
pub struct Given {
    names: BTreeSet<String>,
    numbers: Numbers<()>,
}

impl Given {
    /// Gives `name`, or `name2`, `name3` ..., the first one that is not
    /// given out and for which what `with` names beside it is not either;
    /// those are given out too.
    pub fn give(&mut self, name: String, with: impl Fn(&str) -> Vec<String>) -> String {
        let taken =
            |n: &str| self.names.contains(n) || with(n).iter().any(|w| self.names.contains(w));
        let name = self.numbers.unique(name, (), taken);
        self.names.extend(with(&name));
        self.names.insert(name.clone());
        name
    }

    /// Keeps `name` from being given.
    pub fn reserve(&mut self, name: String) {
        self.names.insert(name);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_between_cases() {
        assert_eq!(snake("parseArgs"), "parse_args");
        assert_eq!(snake("lastDate"), "last_date");
        assert_eq!(snake("HTTPServer"), "http_server");
        assert_eq!(snake("utf8Decode"), "utf8_decode");
        assert_eq!(snake("ACCOUNT_ORDER"), "account_order");
        assert_eq!(snake("type"), "r#type");
        assert_eq!(snake("self"), "self_");
        assert_eq!(pascal("parse_result"), "ParseResult");
        assert_eq!(pascal("registerEntry"), "RegisterEntry");
        assert_eq!(pascal("deposit"), "Deposit");
        assert_eq!(pascal("2nd"), "V2nd");
        assert_eq!(pascal("_\u{6f0}a"), "V\u{6f0}a");
        assert_eq!(snake("_\u{6f0}a"), "n\u{6f0}a");
        assert_eq!(pascal("Self"), "Self_");
        assert_eq!(screaming("maxAmount"), "MAX_AMOUNT");
        assert_eq!(screaming("HELP"), "HELP");
        assert_eq!(snake("입금"), "입금");
        for (path, want) in [
            ("a/parseArgs", "a_parse_args"),
            ("_", "n"),
            ("도구/계산", "module"),
            ("도구/_", "module"),
            ("도구/main", "main"),
            ("2024년/결산_v2", "n2024_v2"),
            ("naïve/Übung", "na_ve_bung"),
        ] {
            assert_eq!(module(path), want, "{path}");
        }
        assert!(is_plain_ident("abc_1"));
        assert!(!is_plain_ident("1abc"));
        assert!(!is_plain_ident("type"));
        for name in ["T", "_T1", "종류", "caf\u{e9}", "type", "Self"] {
            assert!(is_word(name), "{name}");
        }
        for name in ["", "_", "1T", "*Ts", "a.T", "'T'", "T\n", "$T"] {
            assert!(!is_word(name), "{name}");
        }
        assert_eq!(unique("a".into(), |n| n == "a" || n == "a2"), "a3");
        assert_eq!(value(snake("process")), "process_");
        assert_eq!(value(snake("processLine")), "process_line");
        assert_eq!(value(snake("type")), "r#type");
    }

    /// Issue #169: the checks refuse `include` and `unsafe` as they stand,
    /// `r#unsafe` included; a name that only holds one is no such name.
    #[test]
    fn names_the_checks_refuse_get_an_underscore() {
        for (name, rust) in [
            ("include", "include_"),
            ("includeStr", "include_str_"),
            ("includeBytes", "include_bytes_"),
            ("macroRules", "macro_rules_"),
            ("unsafe", "unsafe_"),
            ("Unsafe", "unsafe_"),
            ("extern", "extern_"),
            ("macro", "macro_"),
            ("includes", "includes"),
            ("unsafeHtml", "unsafe_html"),
            ("excludeInclude", "exclude_include"),
            ("struct", "r#struct"),
        ] {
            assert_eq!(value(snake(name)), rust, "{name}");
        }
    }

    /// `type`, `Type` and `type2` in one struct gave `r#type`, `r#type2`
    /// and `type2`: the last two are one name to Rust (E0124).
    #[test]
    fn a_numbered_name_is_written_without_the_raw_prefix() {
        let mut out: Vec<String> = Vec::new();
        for name in ["type", "Type", "type2", "TYPE"] {
            let rust = unique(value(snake(name)), |n| out.iter().any(|o| o == n));
            out.push(rust);
        }
        assert_eq!(out, ["r#type", "type2", "type22", "type3"]);
    }

    /// Issue #274: the names are the ones `unique` counts up to, also when
    /// a number was given before its turn or belongs to another name.
    #[test]
    fn names_given_one_after_another_are_the_unique_ones() {
        let mut given = Given::default();
        let mut out: Vec<String> = Vec::new();
        for name in [
            "a", "a3", "a", "a", "a", "r#type", "type2", "type", "r#type", "a2", "a2", "a",
        ] {
            let want = unique(name.into(), |n| out.iter().any(|o| o == n));
            assert_eq!(given.give(name.into(), |_| vec![]), want);
            out.push(want);
        }
        assert_eq!(out[..5], ["a", "a3", "a2", "a4", "a5"]);
    }

    /// Issue #205: the type names are the ones `unique` counts up to, and
    /// each of 8,192 of one name is looked for twice, not from 2 on.
    #[test]
    fn a_name_counted_on_is_the_unique_one() {
        let mut numbers = Numbers::default();
        let mut out: Vec<String> = Vec::new();
        for name in ["A", "A3", "A", "A", "A", "r#type", "type", "r#type", "A2"] {
            let want = unique(name.into(), |n| out.iter().any(|o| o == n));
            let got = numbers.unique(name.into(), (), |n| out.iter().any(|o| o == n));
            assert_eq!(got, want);
            out.push(want);
        }
        assert_eq!(out[..5], ["A", "A3", "A2", "A4", "A5"]);

        let asked = std::cell::Cell::new(0);
        let mut given = BTreeSet::new();
        let mut numbers = Numbers::default();
        for _ in 0..8192 {
            let name = numbers.unique("A".into(), (), |n| {
                asked.set(asked.get() + 1);
                given.contains(n)
            });
            given.insert(name);
        }
        assert_eq!(asked.get(), 1 + 2 * 8191);
        assert!(given.contains("A8192") && !given.contains("A8193"));
    }

    /// Each scope counts by itself, from the number after its last one.
    #[test]
    fn numbers_go_on_in_each_scope() {
        let mut numbers = Numbers::default();
        let mut taken = BTreeSet::from([(1, "a3".to_string())]);
        for (scope, want) in [
            (1, "a"),
            (1, "a2"),
            (1, "a4"),
            (2, "a"),
            (2, "a2"),
            (1, "a5"),
        ] {
            let is_taken = |n: &str| taken.contains(&(scope, n.to_string()));
            let given = numbers.unique("a".into(), scope, is_taken);
            assert_eq!(given, want);
            taken.insert((scope, given));
        }
    }

    /// What goes beside a name is given with it, and a name whose own is
    /// not free gets a number.
    #[test]
    fn a_name_is_given_with_the_ones_beside_it() {
        let beside = |n: &str| vec![format!("first_{n}")];
        let mut given = Given::default();
        given.reserve("first_b".into());
        assert_eq!(given.give("a".into(), beside), "a");
        assert_eq!(given.give("first_a".into(), |_| vec![]), "first_a2");
        assert_eq!(given.give("b".into(), beside), "b2");
        assert_eq!(given.give("b".into(), |_| vec![]), "b");
    }

    #[test]
    fn names_outside_ascii_are_spelled_by_their_code_points() {
        for (name, plain) in [
            ("count", "count"),
            ("r#type", "r#type"),
            ("__a", "__a"),
            ("이름", "uc774_ub984"),
            ("caf\u{e9}", "caf_ue9"),
            ("na\u{ef}ve_id", "na_uef_ve_id"),
            ("\u{20000}", "u20000"),
            ("_\u{e9}", "ue9"),
        ] {
            assert_eq!(ascii(name.into()), plain, "{name}");
        }
    }
}
